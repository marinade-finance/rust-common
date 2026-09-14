//! The paging and completion quirks, without a live client: every branch of
//! `next_page` and `ensure_all_rows_loaded` off hand-built `QueryResponse`s.

use gcp_bigquery_client::model::{
    job_reference::JobReference, query_response::QueryResponse,
    table_field_schema::TableFieldSchema, table_schema::TableSchema,
};

use crate::query::{PollConfig, ensure_all_rows_loaded, next_page};

const POLL_TIMEOUT_MS: i32 = 30_000;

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
        location: Some("europe-central2".to_string()),
        project_id: Some("marinade".to_string()),
    }
}

#[test]
fn a_completed_result_without_a_page_token_ends_the_read() {
    assert!(
        next_page(&page(true, None, Some(job())), POLL_TIMEOUT_MS)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_page_token_is_carried_into_the_next_request() {
    let (job_id, parameters) =
        next_page(&page(true, Some("token_2"), Some(job())), POLL_TIMEOUT_MS)
            .unwrap()
            .unwrap();
    assert_eq!(job_id, "job_abc");
    assert_eq!(parameters.page_token.as_deref(), Some("token_2"));
    assert_eq!(parameters.location.as_deref(), Some("europe-central2"));
}

// The regression the paging guard exists for: no rows, no token, job still running.
#[test]
fn an_unfinished_job_is_polled_rather_than_reported_as_read() {
    let (job_id, parameters) = next_page(&page(false, None, Some(job())), POLL_TIMEOUT_MS)
        .unwrap()
        .unwrap();
    assert_eq!(job_id, "job_abc");
    assert_eq!(parameters.page_token, None);
    assert_eq!(parameters.location.as_deref(), Some("europe-central2"));
    assert_eq!(parameters.timeout_ms, Some(POLL_TIMEOUT_MS));
}

#[test]
fn more_results_without_a_job_reference_are_rejected() {
    let err = next_page(&page(false, None, None), POLL_TIMEOUT_MS).unwrap_err();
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
    let err = next_page(&page(true, Some("token_2"), Some(job)), POLL_TIMEOUT_MS).unwrap_err();
    assert_eq!(err.to_string(), "BigQuery job reference carries no job id");
}

#[test]
fn the_default_poll_budget_is_bounded() {
    let config = PollConfig::default();
    assert!(config.max_completion_polls > 0);
    assert_eq!(config.completion_poll_timeout_ms, POLL_TIMEOUT_MS);
}
