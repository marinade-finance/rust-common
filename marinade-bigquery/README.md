# marinade-bigquery

The BigQuery read seam for Marinade services. `query_all` runs a query to
*genuine* completion: it follows every page, waits out a job that answers before
its rows are ready (bounded), threads the mandatory `location` back into each
follow-up read, and checks the rows loaded against the count BigQuery reports. A
short read is an error, never a silently truncated `Vec`.

`jobs.query` answers with one page and stops. A query that outruns its request
timeout reports `job_complete: false` with no page token while its rows are
still forming. And outside the US and EU multi-regions, the follow-up read
needs the `location` BigQuery names in its first answer. Miss any of the
three and a direct read returns fewer rows, silently — which for settlement
data reads as "this validator owes nothing." This crate owns all three so a
consumer writes only its SQL and a row parser.

```toml
[dependencies]
marinade-bigquery = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
anyhow = "1"
```

```rust,no_run
use anyhow::Result;
use marinade_bigquery::{Client, PollConfig, QueryRequest, ResultSet, query_all};

fn parse_row(rs: &ResultSet) -> Result<i64> {
    rs.get_i64_by_name("epoch")?.ok_or_else(|| anyhow::anyhow!("missing epoch"))
}

async fn epochs() -> Result<Vec<i64>> {
    let client = Client::from_service_account_key_file("sa.json").await?;
    query_all(
        &client,
        "my-project",
        QueryRequest::new("select epoch from `dataset.table`"),
        PollConfig::default(),
        parse_row,
    )
    .await
}
```

`gcp_bigquery_client` is re-exported at the crate root, so a consumer reaches
the `Client`, `QueryRequest` and `ResultSet` it names through
`marinade_bigquery` instead of a second direct dependency. That re-export pins
every consumer to gcp-bigquery-client 0.28 until this crate moves.
