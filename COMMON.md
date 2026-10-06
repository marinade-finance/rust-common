# marinade-test design note

The crate's own doc comments are the source of truth for the exact signature and
for the podman port-resolution workaround that is the reason the crate exists.
What this file records is the scope decision behind it.

The Postgres half of the original design was cut at the 2026-08-05 minimality
review, because only one consumer wanted it: `staking-rewards` and its
worktrees. So the crate is `start_redis` and nothing else. A second fixture that
wants the same container plumbing is what would reopen it. Until one turns up, a
second `start_*` would be a guess at a signature.
