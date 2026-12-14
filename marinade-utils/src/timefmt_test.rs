use jiff::Timestamp;

use crate::timefmt::{format_utc_offset, serialize_opt_utc, serialize_utc};

const CHRONO_BYTES: [(&str, &str); 14] = [
    ("0000-01-01T00:00:00Z", "0000-01-01T00:00:00Z"),
    (
        "9999-12-30T22:00:00.999999999Z",
        "9999-12-30T22:00:00.999999999Z",
    ),
    ("2026-01-02T03:04:05Z", "2026-01-02T03:04:05Z"),
    (
        "2026-01-02T03:04:05.000000001Z",
        "2026-01-02T03:04:05.000000001Z",
    ),
    ("2026-01-02T03:04:05.1Z", "2026-01-02T03:04:05.100Z"),
    ("2026-01-02T03:04:05.12Z", "2026-01-02T03:04:05.120Z"),
    ("2026-01-02T03:04:05.123Z", "2026-01-02T03:04:05.123Z"),
    ("2026-01-02T03:04:05.1234Z", "2026-01-02T03:04:05.123400Z"),
    ("2026-01-02T03:04:05.123456Z", "2026-01-02T03:04:05.123456Z"),
    (
        "2026-01-02T03:04:05.1234567Z",
        "2026-01-02T03:04:05.123456700Z",
    ),
    (
        "2026-01-02T03:04:05.123456789Z",
        "2026-01-02T03:04:05.123456789Z",
    ),
    (
        "2026-01-02T03:04:05.445340+00:00",
        "2026-01-02T03:04:05.445340Z",
    ),
    ("1969-12-31T23:59:58.5Z", "1969-12-31T23:59:58.500Z"),
    (
        "1969-12-31T23:59:59.999999999Z",
        "1969-12-31T23:59:59.999999999Z",
    ),
];

#[test]
fn serialize_utc_keeps_the_chrono_bytes() {
    for (input, expected) in CHRONO_BYTES {
        let ts: Timestamp = input.parse().unwrap();
        let written = serialize_utc(&ts, serde_json::value::Serializer).unwrap();
        assert_eq!(written, expected, "{input}");
        assert_eq!(expected.parse::<Timestamp>().unwrap(), ts, "{input}");
    }
}

#[test]
fn format_utc_offset_keeps_the_chrono_bytes() {
    for (input, expected) in CHRONO_BYTES {
        let ts: Timestamp = input.parse().unwrap();
        let expected = expected.replace('Z', "+00:00");
        assert_eq!(format_utc_offset(ts), expected, "{input}");
        assert_eq!(expected.parse::<Timestamp>().unwrap(), ts, "{input}");
    }
}

#[test]
fn a_negative_year_keeps_jiff_s_six_digits() {
    let ts: Timestamp = "-000001-06-01T00:00:00.5Z".parse().unwrap();
    assert_eq!(
        serialize_utc(&ts, serde_json::value::Serializer).unwrap(),
        "-000001-06-01T00:00:00.500Z"
    );
    assert_eq!(format_utc_offset(ts), "-000001-06-01T00:00:00.500+00:00");
}

#[test]
fn serialize_opt_utc_writes_some_as_utc_and_none_as_null() {
    let ts: Timestamp = "2026-01-02T03:04:05.1Z".parse().unwrap();
    assert_eq!(
        serialize_opt_utc(&Some(ts), serde_json::value::Serializer).unwrap(),
        "2026-01-02T03:04:05.100Z"
    );
    assert_eq!(
        serialize_opt_utc(&None, serde_json::value::Serializer).unwrap(),
        serde_json::Value::Null
    );
}

#[derive(serde::Serialize)]
struct Written(#[serde(serialize_with = "serialize_opt_utc")] Option<Timestamp>);

#[test]
fn serialize_opt_utc_keeps_the_option_tag_in_a_tagged_format() {
    let ts: Timestamp = "2026-01-02T03:04:05.1Z".parse().unwrap();
    for (value, expected) in [
        (Some(ts), Some("2026-01-02T03:04:05.100Z".to_string())),
        (None, None),
    ] {
        let bytes = bincode::serialize(&Written(value)).unwrap();
        assert_eq!(
            bincode::deserialize::<Option<String>>(&bytes).unwrap(),
            expected
        );
    }
}
