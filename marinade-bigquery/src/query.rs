use anyhow::{Context, Result};
use gcp_bigquery_client::Client;
use gcp_bigquery_client::model::get_query_results_parameters::GetQueryResultsParameters;
use gcp_bigquery_client::model::query_request::QueryRequest;
use gcp_bigquery_client::model::query_response::{QueryResponse, ResultSet};

/// How long to wait, and how many times, for a job that answers before its rows
/// are ready.
///
/// The two knobs are independent. `completion_poll_timeout_ms` is how long each
/// re-ask lets BigQuery block server-side before replying. `max_completion_polls`
/// bounds how many `job_complete: false` answers one query may collect before
/// [`query_all`] gives up, rather than looping forever on a job that never
/// finishes. That count includes answers that carry a page token, because either
/// way the job has not finished. Paging through a job that has finished is not
/// bounded by it, since those answers are rows rather than waiting.
#[derive(Debug, Clone, Copy)]
pub struct PollConfig {
    pub completion_poll_timeout_ms: i32,
    pub max_completion_polls: u32,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            completion_poll_timeout_ms: 30_000,
            max_completion_polls: 10,
        }
    }
}

/// Run a query and read every row it produces.
///
/// This is the whole reason the crate exists. `jobs.query` returns one page and
/// stops, and a job that outruns its request timeout reports
/// `job_complete: false` with no page token, so a direct reader that takes the
/// first `ResultSet` at face value quietly drops rows. This loop follows every
/// page token, waits out an unfinished job within the budget `config` sets,
/// threads the job's `location` back into each follow-up read, and checks the
/// rows it loaded against the count BigQuery reports. A short read comes back as
/// an error rather than a truncated `Vec`.
///
/// `parse_row` turns one row of the current `ResultSet` into a `T`. It runs once
/// per row, and its error fails the whole read: fail the fetch, never skip a
/// row, because downstream a dropped row looks exactly like real absence. It is
/// `FnMut`, so a parser can carry state across rows such as a running index or a
/// dedup set, and a plain `fn` or a stateless closure still satisfies the
/// bound.
pub async fn query_all<T>(
    client: &Client,
    project_id: &str,
    request: QueryRequest,
    config: PollConfig,
    parse_row: impl FnMut(&ResultSet) -> Result<T>,
) -> Result<Vec<T>> {
    let first_page = client.job().query(project_id, request).await?;

    read_pages(
        first_page,
        config,
        parse_row,
        |job_id: String, parameters| async move {
            let results = client
                .job()
                .get_query_results(project_id, &job_id, parameters)
                .await?;
            Ok(results.into())
        },
    )
    .await
}

/// The loop itself, reading the next page through `fetch_page`.
///
/// The fetch is a parameter so a test can drive the loop without a live
/// `Client`. The budget bounding it is the only thing between a server that
/// never reports completion and a process that never returns.
///
/// An `AsyncFnMut` bound on `fetch_page` would leave the compiler unable to
/// prove the read's future `Send`, and a consumer awaits `query_all` from a
/// spawned task.
async fn read_pages<T, Fut>(
    mut response: QueryResponse,
    config: PollConfig,
    mut parse_row: impl FnMut(&ResultSet) -> Result<T>,
    mut fetch_page: impl FnMut(String, GetQueryResultsParameters) -> Fut,
) -> Result<Vec<T>>
where
    Fut: Future<Output = Result<QueryResponse>>,
{
    // Mandatory on a follow-up read outside the US and EU multi-regions. A job
    // never moves, so it is read once off the first answer, and a later answer
    // that leaves it out changes nothing.
    let location = response
        .job_reference
        .as_ref()
        .and_then(|job| job.location.clone());
    let mut rows = Vec::new();
    let mut polls = 0;
    loop {
        // The rows move into the reader and the rest stays behind as the page's
        // metadata, so neither side holds a second copy of a page of results.
        let page = response.rows.take();
        let mut rs = ResultSet::new_from_query_response(QueryResponse {
            rows: page,
            ..response.clone()
        });
        while rs.next_row() {
            rows.push(parse_row(&rs)?);
        }
        let next = next_page(
            &response,
            location.as_deref(),
            config.completion_poll_timeout_ms,
        )?;
        let Some((job_id, parameters)) = next else {
            break;
        };
        // Every incomplete answer spends budget, page token or not. An
        // incomplete job carrying a token is still a job to wait for, and
        // charging only the token-less answers would let a server that keeps
        // answering incomplete-with-token loop here forever.
        if !response.job_complete.unwrap_or(false) {
            polls += 1;
            anyhow::ensure!(
                polls <= config.max_completion_polls,
                "BigQuery job {job_id} has not completed after {} polls",
                config.max_completion_polls
            );
        }
        response = fetch_page(job_id.clone(), parameters).await?;
        // The only trace a long read leaves. Rows accumulate in memory until the
        // last page, so a query whose result set is larger than the caller
        // expected shows up here as pages that keep coming rather than as a
        // process that has simply stopped.
        tracing::debug!(job_id = %job_id, rows = rows.len(), "BigQuery page read");
    }
    ensure_all_rows_loaded(&response, rows.len())?;

    Ok(rows)
}

/// What to fetch next, or `None` when the read is genuinely done.
///
/// Done means `job_complete` and no page token, and nothing else. The subtle
/// case is a query that outruns its request timeout: it answers
/// `job_complete: false` with no page token, and its rows are then only
/// reachable by re-asking for the job itself. So a missing token must never be
/// read as finished, and an absent completion flag counts as `false`.
fn next_page(
    response: &QueryResponse,
    location: Option<&str>,
    completion_poll_timeout_ms: i32,
) -> Result<Option<(String, GetQueryResultsParameters)>> {
    let page_token = response.page_token.clone();
    if response.job_complete.unwrap_or(false) && page_token.is_none() {
        return Ok(None);
    }
    let job = response
        .job_reference
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("BigQuery has more results to give but named no job"))?;
    let job_id = job
        .job_id
        .clone()
        .ok_or_else(|| anyhow::anyhow!("BigQuery job reference carries no job id"))?;
    Ok(Some((
        job_id,
        GetQueryResultsParameters {
            page_token,
            location: location.map(str::to_string),
            timeout_ms: Some(completion_poll_timeout_ms),
            ..Default::default()
        },
    )))
}

/// The final guard: the job finished, and we read every row it reported.
///
/// `jobs.query` will answer with one page and call it a day, so the paging loop
/// on its own cannot prove completeness. `total_rows` can. A count mismatch is
/// what separates an empty result that is real from one that is a quietly
/// truncated read.
fn ensure_all_rows_loaded(response: &QueryResponse, loaded: usize) -> Result<()> {
    anyhow::ensure!(
        response.job_complete.unwrap_or(false),
        "BigQuery job has not completed, {loaded} rows read so far"
    );
    let reported_rows = response
        .total_rows
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("BigQuery reported no total row count"))?;
    let total_rows: usize = reported_rows.parse().with_context(|| {
        format!("BigQuery reported an unparsable total row count: {reported_rows}")
    })?;
    anyhow::ensure!(
        loaded == total_rows,
        "Read {loaded} of {total_rows} rows BigQuery reports"
    );
    Ok(())
}

#[cfg(test)]
#[path = "query_test.rs"]
mod query_test;
