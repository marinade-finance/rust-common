//! The two calls that talk to Google, over a real socket: `jobs.query` and
//! `jobs.getQueryResults` against a fake BigQuery on loopback.
//!
//! `src/query_test.rs` drives the loop between them without a client. What only
//! a wire can show is the wiring itself: the project id and the job id each in
//! their own place in the URL, the caller's SQL in the body, the page token of
//! one answer and the job's location carried into the next request, and the
//! rows arriving in the order the pages served them.
//!
//! Nothing leaves the machine. `with_v2_base_url` points the client at the port
//! the fake server bound, and the authenticator is a stub, so there is no
//! service-account key and no token endpoint.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::Uri;
use axum::routing::{get, post};
use gcp_bigquery_client::auth::Authenticator;
use gcp_bigquery_client::client_builder::ClientBuilder;
use gcp_bigquery_client::error::BQError;
use marinade_bigquery::{Client, PollConfig, QueryRequest, ResultSet, query_all};
use serde_json::{Value, json};

const PROJECT: &str = "marinade";
const JOB_ID: &str = "job_abc";
const LOCATION: &str = "europe-central2";
const SQL: &str = "select epoch from `dataset.table`";
const EPOCHS: [i64; 4] = [816, 817, 818, 819];

/// The client asks for a token before every call, and the fake BigQuery never
/// reads it. This is what keeps the test off the network, since every
/// authenticator the crate ships reaches a Google token endpoint instead.
#[derive(Clone)]
struct StubToken;

#[async_trait]
impl Authenticator for StubToken {
    async fn access_token(&self) -> Result<String, BQError> {
        Ok("stub".to_string())
    }
}

/// One request the client made, reduced to what the wiring has to get right.
#[derive(Debug)]
struct Seen {
    path: String,
    parameters: BTreeMap<String, String>,
    body: Value,
}

/// The pages the fake BigQuery hands back, in the order it was scripted with,
/// and the record of every request it was asked to answer.
#[derive(Clone, Default)]
struct FakeBigQuery {
    pages: Arc<Mutex<VecDeque<Value>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl FakeBigQuery {
    fn answer(&self, seen: Seen) -> Json<Value> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(seen);
        Json(
            self.pages
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pop_front()
                .expect("a scripted page for every request"),
        )
    }

    fn requests(&self) -> Vec<Seen> {
        std::mem::take(
            &mut *self
                .seen
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }
}

async fn run_query(State(bq): State<FakeBigQuery>, uri: Uri, body: String) -> Json<Value> {
    bq.answer(Seen {
        path: uri.path().to_string(),
        parameters: BTreeMap::new(),
        body: serde_json::from_str(&body).expect("a JSON query request"),
    })
}

async fn get_query_results(
    State(bq): State<FakeBigQuery>,
    uri: Uri,
    Query(parameters): Query<BTreeMap<String, String>>,
) -> Json<Value> {
    bq.answer(Seen {
        path: uri.path().to_string(),
        parameters,
        body: Value::Null,
    })
}

/// Serves `pages` in order on a loopback port, and hands back a client pointed
/// at it alongside the record of what it is asked.
async fn fake_bigquery(pages: Vec<Value>) -> (Client, FakeBigQuery) {
    let bq = FakeBigQuery {
        pages: Arc::new(Mutex::new(pages.into())),
        seen: Arc::default(),
    };
    let app = Router::new()
        .route("/projects/{project_id}/queries", post(run_query))
        .route(
            "/projects/{project_id}/queries/{job_id}",
            get(get_query_results),
        )
        .with_state(bq.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let base_url = format!("http://{}", listener.local_addr().expect("the bound port"));
    tokio::spawn(async move {
        axum::serve(listener, app)
            .await
            .expect("the fake BigQuery serves")
    });

    let client = ClientBuilder::new()
        .with_v2_base_url(base_url)
        .build_from_authenticator(Arc::new(StubToken))
        .await
        .expect("a client pointed at the fake BigQuery");
    (client, bq)
}

/// One page in BigQuery's own wire shape: `f`/`v` cells under a schema, the job
/// reference that names the job and the location a follow-up read needs, and the
/// count of the whole result set, which every page repeats.
fn page(epochs: &[i64], page_token: Option<&str>) -> Value {
    json!({
        "jobComplete": true,
        "jobReference": { "jobId": JOB_ID, "location": LOCATION, "projectId": PROJECT },
        "schema": { "fields": [{ "name": "epoch", "type": "INTEGER" }] },
        "rows": epochs
            .iter()
            .map(|epoch| json!({ "f": [{ "v": epoch.to_string() }] }))
            .collect::<Vec<_>>(),
        "pageToken": page_token,
        "totalRows": EPOCHS.len().to_string(),
    })
}

/// What a follow-up read is supposed to ask for: the token the last answer
/// carried, the location the job reference named, and the poll timeout the
/// caller configured.
fn parameters(page_token: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("pageToken".to_string(), page_token.to_string()),
        ("location".to_string(), LOCATION.to_string()),
        (
            "timeoutMs".to_string(),
            PollConfig::default().completion_poll_timeout_ms.to_string(),
        ),
    ])
}

fn parse_epoch(rs: &ResultSet) -> anyhow::Result<i64> {
    rs.get_i64_by_name("epoch")?
        .ok_or_else(|| anyhow::anyhow!("missing epoch"))
}

/// Reads one result set split over three pages, and hands back both what the
/// caller got and what the client asked for to get it.
async fn read_three_pages() -> (Vec<i64>, Vec<Seen>) {
    let (client, bq) = fake_bigquery(vec![
        page(&EPOCHS[..2], Some("token_2")),
        page(&EPOCHS[2..3], Some("token_3")),
        page(&EPOCHS[3..], None),
    ])
    .await;

    let epochs = read_epochs(client)
        .await
        .expect("three pages of a finished job");

    (epochs, bq.requests())
}

/// The read the way a consumer's worker or axum handler owns it, so that
/// `tokio::spawn`, which takes only a `Send` future, can run it.
async fn read_epochs(client: Client) -> anyhow::Result<Vec<i64>> {
    query_all(
        &client,
        PROJECT,
        QueryRequest::new(SQL),
        PollConfig::default(),
        parse_epoch,
    )
    .await
}

#[tokio::test]
async fn every_page_of_rows_arrives_in_the_order_it_was_served() {
    let (epochs, _) = read_three_pages().await;
    assert_eq!(epochs, EPOCHS);
}

#[tokio::test]
async fn the_query_is_posted_to_the_callers_project_with_the_callers_sql() {
    let (_, requests) = read_three_pages().await;
    let [query, ..] = requests.as_slice() else {
        panic!("no request reached the fake BigQuery")
    };

    assert_eq!(query.path, format!("/projects/{PROJECT}/queries"));
    assert_eq!(query.body["query"], json!(SQL));
}

#[tokio::test]
async fn each_page_is_read_off_the_job_the_first_answer_named() {
    let (_, requests) = read_three_pages().await;
    let [_, second, third] = requests.as_slice() else {
        panic!("one query and two page reads, got {requests:?}")
    };

    assert_eq!(second.path, format!("/projects/{PROJECT}/queries/{JOB_ID}"));
    assert_eq!(second.parameters, parameters("token_2"));
    assert_eq!(third.path, second.path);
    assert_eq!(third.parameters, parameters("token_3"));
}

/// The test is that this compiles: a `query_all` future that is not `Send`
/// cannot be handed to `tokio::spawn`.
#[tokio::test]
async fn the_read_runs_on_a_spawned_task() {
    let (client, _) = fake_bigquery(vec![page(&EPOCHS, None)]).await;

    let epochs = tokio::spawn(read_epochs(client))
        .await
        .expect("the task finishes")
        .expect("one page of a finished job");

    assert_eq!(epochs, EPOCHS);
}
