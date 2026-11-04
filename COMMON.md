# marinade-test design note

The crate's own doc comments are the source of truth for the exact signature and
for the podman port-resolution workaround that is the reason the crate exists.
What this file records is the scope decision behind it.

The Postgres half of the original design was cut at the 2026-08-05 minimality
review, because only one consumer wanted it: `staking-rewards` and its
worktrees. rust-template's migration tests reopened it as `start_postgres_tls`
behind the `postgres` feature: TLS only, because `marinade-db` refuses plaintext,
so a plaintext fixture would test nothing a consumer can run.
