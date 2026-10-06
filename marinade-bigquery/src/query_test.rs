//! The paging and completion quirks, without a live client. Every branch of
//! `next_page` and `ensure_all_rows_loaded`, driven off hand-built
//! `QueryResponse`s.

use gcp_bigquery_client::model::{
    job_reference::JobReference, query_response::QueryResponse,
    table_field_schema::TableFieldSchema, table_schema::TableSchema,
};

use gcp_bigquery_client::model::query_response::ResultSet;

use super::{PollConfig, ensure_all_rows_loaded, next_page, read_pages};

const POLL_TIMEOUT_MS: i32 = 30_000;
const LOCATION: &str = "europe-central2";

fn last_page(job_complete: Option<bool>, total_rows: Option<&str>) -> QueryResponse {
    QueryResponse {
        job_complete,
        total_rows: total_rows.map(str::to_string),
        schema: Some(TableSchema::new(vec![TableFieldSchema::string("epoch")])),
        rows: Some(vec![]),
        ..Default::default()
    }
}

#[test]
fn reading_every_row_bigquery_reports_is_accepted() {
    ensure_all_rows_loaded(&last_page(Some(true), Some("63917")), 63917).unwrap();
}

#[test]
fn an_empty_result_is_accepted() {
    ensure_all_rows_loaded(&last_page(Some(true), Some("0")), 0).unwrap();
}

#[test]
fn a_truncated_read_is_rejected() {
    let err = ensure_all_rows_loaded(&last_page(Some(true), Some("63917")), 50000).unwrap_err();
    assert_eq!(err.to_string(), "Read 50000 of 63917 rows BigQuery reports");
}

#[test]
fn an_unfinished_job_is_rejected() {
    let err = ensure_all_rows_loaded(&last_page(Some(false), None), 0).unwrap_err();
    assert_eq!(
        err.to_string(),
        "BigQuery job has not completed, 0 rows read so far"
    );
}

#[test]
fn a_result_without_a_completion_flag_is_rejected() {
    let err = ensure_all_rows_loaded(&last_page(None, Some("1")), 1).unwrap_err();
    assert_eq!(
        err.to_string(),
        "BigQuery job has not completed, 1 rows read so far"
    );
}

#[test]
fn a_result_without_a_total_row_count_is_rejected() {
    let err = ensure_all_rows_loaded(&last_page(Some(true), None), 10).unwrap_err();
    assert_eq!(err.to_string(), "BigQuery reported no total row count");
}

#[test]
fn a_result_with_an_unparsable_total_row_count_is_rejected() {
    let err = ensure_all_rows_loaded(&last_page(Some(true), Some("many")), 10).unwrap_err();
    assert_eq!(
        err.to_string(),
        "BigQuery reported an unparsable total row count: many"
    );
}

fn page(job_complete: bool, page_token: Option<&str>, job: Option<JobReference>) -> QueryResponse {
    QueryResponse {
        job_complete: Some(job_complete),
        page_token: page_token.map(str::to_string),
        job_reference: job,
        total_rows: Some("0".to_string()),
        schema: Some(TableSchema::new(vec![TableFieldSchema::string("epoch")])),
        rows: Some(vec![]),
        ..Default::default()
    }
}

fn job() -> JobReference {
    JobReference {
        job_id: Some("job_abc".to_string()),
        location: Some(LOCATION.to_string()),
        project_id: Some("marinade".to_string()),
    }
}

#[test]
fn a_completed_result_without_a_page_token_ends_the_read() {
    assert!(
        next_page(
            &page(true, None, Some(job())),
            Some(LOCATION),
            POLL_TIMEOUT_MS
        )
        .unwrap()
        .is_none()
    );
}

#[test]
fn a_page_token_is_carried_into_the_next_request() {
    let (job_id, parameters) = next_page(
        &page(true, Some("token_2"), Some(job())),
        Some(LOCATION),
        POLL_TIMEOUT_MS,
    )
    .unwrap()
    .unwrap();
    assert_eq!(job_id, "job_abc");
    assert_eq!(parameters.page_token.as_deref(), Some("token_2"));
    assert_eq!(parameters.location.as_deref(), Some(LOCATION));
}

// An unfinished job with no rows and no page token must still be polled,
// not mistaken for a completed read with nothing in it.
#[test]
fn an_unfinished_job_is_polled_rather_than_reported_as_read() {
    let (job_id, parameters) = next_page(
        &page(false, None, Some(job())),
        Some(LOCATION),
        POLL_TIMEOUT_MS,
    )
    .unwrap()
    .unwrap();
    assert_eq!(job_id, "job_abc");
    assert_eq!(parameters.page_token, None);
    assert_eq!(parameters.location.as_deref(), Some(LOCATION));
    assert_eq!(parameters.timeout_ms, Some(POLL_TIMEOUT_MS));
}

#[test]
fn more_results_without_a_job_reference_are_rejected() {
    let err = next_page(&page(false, None, None), Some(LOCATION), POLL_TIMEOUT_MS).unwrap_err();
    assert_eq!(
        err.to_string(),
        "BigQuery has more results to give but named no job"
    );
}

#[test]
fn a_job_reference_without_an_id_is_rejected() {
    let job = JobReference {
        job_id: None,
        ..job()
    };
    let err = next_page(
        &page(true, Some("token_2"), Some(job)),
        Some(LOCATION),
        POLL_TIMEOUT_MS,
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "BigQuery job reference carries no job id");
}

/// The budget bounds a job that never finishes, including the answer that
/// carries a page token. That shape would otherwise be re-asked forever, since a
/// token says nothing about whether the job is done.
#[tokio::test]
async fn an_incomplete_job_that_keeps_a_page_token_runs_out_of_budget() {
    let config = PollConfig {
        completion_poll_timeout_ms: POLL_TIMEOUT_MS,
        max_completion_polls: 3,
    };
    // Far more answers than the budget allows, so a loop that does not charge
    // them fails this test on the count rather than hanging on it.
    let mut answers_left = 100;
    let err = read_pages(
        page(false, Some("token_1"), Some(job())),
        config,
        |_: &ResultSet| anyhow::Ok(()),
        |_job_id, _parameters| {
            answers_left -= 1;
            std::future::ready(Ok(page(
                answers_left == 0,
                (answers_left > 0).then_some("token_1"),
                Some(job()),
            )))
        },
    )
    .await
    .unwrap_err();

    assert_eq!(
        err.to_string(),
        "BigQuery job job_abc has not completed after 3 polls"
    );
    assert_eq!(answers_left, 97, "the budget is what stopped the loop");
}

/// Paging a job that has finished means rows arriving rather than waiting, so it
/// is not charged to the completion budget. A result set with more pages than
/// the budget still reads to the end.
#[tokio::test]
async fn pages_of_a_finished_job_are_not_charged_to_the_budget() {
    let config = PollConfig {
        completion_poll_timeout_ms: POLL_TIMEOUT_MS,
        max_completion_polls: 2,
    };
    let mut pages_left = 5;

    let rows = read_pages(
        page(true, Some("token_1"), Some(job())),
        config,
        |_: &ResultSet| anyhow::Ok(()),
        |_job_id, _parameters| {
            pages_left -= 1;
            std::future::ready(Ok(page(
                true,
                (pages_left > 0).then_some("token_next"),
                Some(job()),
            )))
        },
    )
    .await
    .expect("a finished job's pages are not polls");

    assert!(rows.is_empty(), "the stub pages carry no rows");
    assert_eq!(pages_left, 0, "every page was read");
}

#[test]
fn the_default_poll_budget_is_bounded() {
    let config = PollConfig::default();
    assert!(config.max_completion_polls > 0);
    assert_eq!(config.completion_poll_timeout_ms, POLL_TIMEOUT_MS);
}

/// A job never moves, so the location the first answer names goes on every
/// follow-up read, including the ones that come after an answer leaving it out.
#[tokio::test]
async fn the_first_answers_location_goes_on_every_follow_up_read() {
    let without_location = JobReference {
        location: None,
        ..job()
    };
    let mut locations = Vec::new();
    let mut pages_left = 3;

    read_pages(
        page(true, Some("token_1"), Some(job())),
        PollConfig::default(),
        |_: &ResultSet| anyhow::Ok(()),
        |_job_id, parameters| {
            locations.push(parameters.location);
            pages_left -= 1;
            std::future::ready(Ok(page(
                true,
                (pages_left > 0).then_some("token_next"),
                Some(without_location.clone()),
            )))
        },
    )
    .await
    .expect("every page reads");

    assert_eq!(locations, vec![Some(LOCATION.to_string()); 3]);
}
