use anyhow::Context;
use gcp_bigquery_client::Client;
use gcp_bigquery_client::model::get_query_results_parameters::GetQueryResultsParameters;
use gcp_bigquery_client::model::query_request::QueryRequest;
use gcp_bigquery_client::model::query_response::{QueryResponse, ResultSet};

/// How long to wait, and how many times, for a job that answers before its rows
/// are ready.
///
/// The two knobs are independent: `completion_poll_timeout_ms` is how long each
/// re-ask lets BigQuery block server-side before replying, and
/// `max_completion_polls` bounds how many such re-asks a single query may need
/// before [`query_all`] gives up rather than looping forever on a job that never
/// finishes. Page-token pagination is *not* bounded by this — only the
/// token-less completion wait is.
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
/// This is the whole reason the crate exists: `jobs.query` returns one page and
/// stops, and a job that outruns its request timeout reports `job_complete:
/// false` with no page token. A direct reader that takes the first `ResultSet`
/// at face value therefore drops rows *silently*. This loop instead follows
/// every page token, waits out an unfinished job (bounded by `config`), threads
/// the job's `location` back into each follow-up read, and finally checks the
/// rows it loaded against the count BigQuery reports — so a short read is an
/// error, never a truncated `Vec`.
///
/// `parse_row` turns one row of the current `ResultSet` into a `T`; it runs once
/// per row and its error fails the whole read. Fail the fetch, never skip a row:
/// a dropped row is indistinguishable from real absence downstream. It is
/// `FnMut`, so a parser may carry state across rows (a running index, a dedup
/// set) — a plain `fn` or stateless closure still satisfies the bound.
pub async fn query_all<T>(
    client: &Client,
    project_id: &str,
    request: QueryRequest,
    config: PollConfig,
    mut parse_row: impl FnMut(&ResultSet) -> anyhow::Result<T>,
) -> anyhow::Result<Vec<T>> {
    let mut response = client.job().query(project_id, request).await?;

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
        let Some((job_id, parameters)) = next_page(&response, config.completion_poll_timeout_ms)?
        else {
            break;
        };
        if parameters.page_token.is_none() {
            polls += 1;
            anyhow::ensure!(
                polls <= config.max_completion_polls,
                "BigQuery job {job_id} has not completed after {} polls",
                config.max_completion_polls
            );
        }
        let results = client
            .job()
            .get_query_results(project_id, &job_id, parameters)
            .await?;
        response = results.into();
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
/// Done is `job_complete && no page token`, and nothing else. The subtle case is
/// a query that outruns its request timeout: it answers `job_complete: false`
/// with no page token, and its rows are then reachable only by re-asking for the
/// job itself — so a missing token must not be read as "finished". The completion
/// flag is taken as `false` when absent, never as done.
pub(crate) fn next_page(
    response: &QueryResponse,
    completion_poll_timeout_ms: i32,
) -> anyhow::Result<Option<(String, GetQueryResultsParameters)>> {
    let page_token = response.page_token.clone();
    if response.job_complete.unwrap_or(false) && page_token.is_none() {
        return Ok(None);
    }
    let job = response
        .job_reference
        .clone()
        .ok_or_else(|| anyhow::anyhow!("BigQuery has more results to give but named no job"))?;
    let job_id = job
        .job_id
        .ok_or_else(|| anyhow::anyhow!("BigQuery job reference carries no job id"))?;
    Ok(Some((
        job_id,
        GetQueryResultsParameters {
            page_token,
            // Mandatory outside the US and EU multi-regions; it is carried back from
            // the job reference because BigQuery names it only on the first answer.
            location: job.location,
            timeout_ms: Some(completion_poll_timeout_ms),
            ..Default::default()
        },
    )))
}

/// The final guard: the job finished and we read every row it reported.
///
/// `jobs.query` will answer with one page and call it a day, so the paging loop
/// alone cannot prove completeness — `total_rows` can. A count mismatch is the
/// difference between an empty result that is real and one that is a silently
/// truncated read.
pub(crate) fn ensure_all_rows_loaded(
    response: &QueryResponse,
    loaded: usize,
) -> anyhow::Result<()> {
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
