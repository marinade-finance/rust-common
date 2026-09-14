# marinade-bigquery

The BigQuery read seam for Marinade services. `query_all` runs a query to
*genuine* completion: it follows every page, waits out a job that answers before
its rows are ready (bounded), threads the mandatory `location` back into each
follow-up read, and checks the rows loaded against the count BigQuery reports. A
short read is an error, never a silently truncated `Vec`.

`gcp-bigquery-client`'s `jobs.query` returns one page and stops, and a query that
outruns its request timeout reports `job_complete: false` with no page token —
either trap makes a direct reader under-return rows silently. This crate owns the
protocol so a consumer writes only its SQL and a row parser.

```toml
[dependencies]
marinade-bigquery = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
anyhow = "1"
```

```rust,no_run
use marinade_bigquery::{Client, PollConfig, QueryRequest, ResultSet, query_all};

fn parse_row(rs: &ResultSet) -> anyhow::Result<i64> {
    rs.get_i64_by_name("epoch")?.ok_or_else(|| anyhow::anyhow!("missing epoch"))
}

async fn epochs() -> anyhow::Result<Vec<i64>> {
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

`gcp_bigquery_client` is re-exported at the crate root, so its version is the one
band every consumer aligns to — reach the client and models through
`marinade_bigquery` rather than pinning a second copy.
