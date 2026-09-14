//! The BigQuery read seam: one call that runs a query to *genuine* completion.
//!
//! `jobs.query` is a trap for the direct reader. It answers with one page and
//! stops, it can report `job_complete: false` with no page token while its rows
//! are still forming, and outside the US and EU multi-regions the follow-up read
//! needs a `location` it only names once. Miss any of these and the read returns
//! *fewer rows, silently* — which for settlement data reads as "this validator
//! owes nothing". [`query_all`] owns all three so a caller writes only its SQL and
//! a row parser.
//!
//! ```no_run
//! use marinade_bigquery::{Client, PollConfig, QueryRequest, ResultSet, query_all};
//!
//! # #[derive(Debug)] struct Row { epoch: i64 }
//! fn parse_row(rs: &ResultSet) -> anyhow::Result<Row> {
//!     Ok(Row {
//!         epoch: rs.get_i64_by_name("epoch")?.ok_or_else(|| anyhow::anyhow!("missing epoch"))?,
//!     })
//! }
//!
//! # async fn run() -> anyhow::Result<()> {
//! let client = Client::from_service_account_key_file("sa.json").await?;
//! let rows = query_all(
//!     &client,
//!     "my-project",
//!     QueryRequest::new("select epoch from `dataset.table`"),
//!     PollConfig::default(),
//!     parse_row,
//! )
//! .await?;
//! # let _ = rows;
//! # Ok(())
//! # }
//! ```

pub mod query;

pub use crate::query::{PollConfig, query_all};

// Re-exported so the whole client lives behind one pinned version: the types a
// caller names — building the `Client`, writing a `QueryRequest`, reading a
// `ResultSet` in its parser — all come from here rather than a second direct
// dependency that can drift out of band.
pub use gcp_bigquery_client;
pub use gcp_bigquery_client::Client;
pub use gcp_bigquery_client::model::query_request::QueryRequest;
pub use gcp_bigquery_client::model::query_response::ResultSet;

#[cfg(test)]
mod query_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
