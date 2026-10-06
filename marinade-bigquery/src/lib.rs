//! The BigQuery read seam: one call that runs a query to genuine completion.
//!
//! `jobs.query` traps anyone who reads it directly, in three ways. It answers
//! with one page and stops. It can report `job_complete: false` with no page
//! token while its rows are still forming. And outside the US and EU
//! multi-regions, the follow-up read needs the `location` that BigQuery names
//! in its first answer. Miss any of them and the read quietly comes back with
//! fewer rows, which for settlement data reads as "this validator owes
//! nothing". [`query_all`] handles all three, so a caller writes only its SQL
//! and a row parser.
//!
//! ```no_run
//! use anyhow::Result;
//! use marinade_bigquery::{Client, PollConfig, QueryRequest, ResultSet, query_all};
//!
//! # #[derive(Debug)] struct Row { epoch: i64 }
//! fn parse_row(rs: &ResultSet) -> Result<Row> {
//!     Ok(Row {
//!         epoch: rs.get_i64_by_name("epoch")?.ok_or_else(|| anyhow::anyhow!("missing epoch"))?,
//!     })
//! }
//!
//! # async fn run() -> Result<()> {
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

// Re-exported so the whole client sits behind one pinned version. Every type a
// caller names comes from here: the `Client` it builds, the `QueryRequest` it
// writes, the `ResultSet` its parser reads. A second direct dependency could
// drift out of band instead.
pub use gcp_bigquery_client;
pub use gcp_bigquery_client::Client;
pub use gcp_bigquery_client::model::query_request::QueryRequest;
pub use gcp_bigquery_client::model::query_response::ResultSet;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
