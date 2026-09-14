# marinade-utils

Marinade's common-common crate: basis-point arithmetic (`bps`, `apply_bps`);
behind the `json` feature, reading and writing JSON files (`json_file`) — the
write replaces rather than truncates, it stages a sibling and renames, so a
failed write leaves the previous file whole; and behind the `redact` feature,
scrubbing secrets out of error text (`redact`) — every URL, `key=value` secret,
JSON secret field, `Authorization:` header and bearer token becomes a marker,
and `RedactedError` is a `String` that does so when serialized.

With no feature enabled it has zero dependencies and names no Solana type, so any
repository can take it whatever it is pinned to. The `json` feature adds `serde`,
`serde_json` and `thiserror`; the `redact` feature adds `regex` and `serde`.

```toml
[dependencies]
marinade-utils = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["json"] }
```

```rust
use marinade_utils::{apply_bps, bps};

assert_eq!(bps(250, 1_000), 2_500);       // 250 is 25% of 1000
assert_eq!(apply_bps(1_000, 2_500), 250); // 25% of 1000 is 250
```
