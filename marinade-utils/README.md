# marinade-utils

Marinade's common-common crate: basis-point arithmetic (`bps`, `apply_bps`),
JSON file IO behind the `json` feature, secret redaction behind the `redact`
feature, and chrono-compatible timestamp formatting behind the `timefmt`
feature.

With nothing turned on it has zero dependencies and names no Solana type, on
purpose: any repo can take it whatever Solana major, or none, it's pinned to.
Solana domain knowledge lives in `marinade-solana-utils` instead, even where a
plain integer would compile here just as well.

`json` adds `serde`, `serde_json` and `thiserror`, and gives you
`read_from_json_file` and `write_to_json_file`. The write stages the bytes in
a sibling file, syncs it to disk, then renames it onto the destination, so a
crash or an out-of-space write mid-flight leaves the previous file whole
instead of half-written.

`redact` adds `regex` and `serde`, and gives you `redact` and `RedactedError`.
`redact` replaces every URL, `key=value` secret, JSON secret field,
`Authorization:` header and bearer token in a string with a marker.
`RedactedError` wraps a `String` and redacts it only when serialized — its
`Debug` and its inner string are still the raw text, so logging one still logs
the secret.

`timefmt` adds `jiff` 0.2 and `serde`, and gives you `serialize_utc`,
`serialize_opt_utc` and `format_utc_offset`. They write a `jiff::Timestamp`
with 0, 3, 6 or 9 fraction digits, as chrono wrote a `DateTime<Utc>`, where
jiff alone trims the trailing zeros. The match holds for years 0000 to 9999. A service moving off chrono keeps its wire
bytes with `#[serde(serialize_with = "marinade_utils::timefmt::serialize_utc")]`.

```toml
[dependencies]
marinade-utils = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["json"] }
```

```rust
use marinade_utils::{apply_bps, bps};

assert_eq!(bps(250, 1_000), 2_500);       // 250 is 25% of 1000
assert_eq!(apply_bps(1_000, 2_500), 250); // 25% of 1000 is 250
```
