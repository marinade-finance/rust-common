//! RFC 3339 for a [`jiff::Timestamp`], byte for byte as chrono wrote a
//! `DateTime<Utc>` for years 0000 to 9999, so a service moved off chrono keeps
//! its wire format. A negative year keeps jiff's six digits, not chrono's four.
//!
//! jiff trims trailing fraction zeros (`.1Z`), chrono pads to 3, 6 or 9 digits
//! (`.100Z`). Deserializing needs nothing from here: jiff, with its `serde`
//! feature, parses both.

use jiff::Timestamp;
use jiff::tz::Offset;
use serde::{Serialize, Serializer};

/// Serializes `ts` as chrono's `DateTime<Utc>` serde did: `Z` and 0, 3, 6 or 9
/// fraction digits. Use as `#[serde(serialize_with = "marinade_utils::timefmt::serialize_utc")]`.
pub fn serialize_utc<S: Serializer>(ts: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
    let precision = precision(*ts);
    serializer.collect_str(&format_args!("{ts:.precision$}"))
}

/// [`serialize_utc`] for an `Option<Timestamp>`; `None` serializes as none.
pub fn serialize_opt_utc<S: Serializer>(
    ts: &Option<Timestamp>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match ts {
        Some(ts) => serializer.serialize_some(&Utc(ts)),
        None => serializer.serialize_none(),
    }
}

struct Utc<'a>(&'a Timestamp);

impl Serialize for Utc<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_utc(self.0, serializer)
    }
}

/// Formats `ts` as chrono's `DateTime<Utc>::to_rfc3339()` did: `+00:00` and 0,
/// 3, 6 or 9 fraction digits.
pub fn format_utc_offset(ts: Timestamp) -> String {
    let precision = precision(ts);
    format!("{:.precision$}", ts.display_with_offset(Offset::UTC))
}

// `%`, not `is_multiple_of`: that is 1.87 and this crate's floor is 1.85.
fn precision(ts: Timestamp) -> usize {
    let nanos = ts.subsec_nanosecond().unsigned_abs();
    if nanos == 0 {
        0
    } else if nanos % 1_000_000 == 0 {
        3
    } else if nanos % 1_000 == 0 {
        6
    } else {
        9
    }
}
