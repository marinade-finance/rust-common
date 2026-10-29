use std::path::PathBuf;

use serde::de::value::{Error as ValueError, StrDeserializer};
use solana_keypair::{Keypair, Signer, write_keypair};

use crate::keypair::{deserialize, parse};

const NOT_JSON: &str = "not a keypair as solana-keygen's JSON byte array";
const NO_KEYPAIR_IN_FILE: &str =
    "the keypair file holds no keypair as solana-keygen's JSON byte array";
const BASE58_UNSUPPORTED: &str = "a base58 keypair is not supported, only solana-keygen's JSON byte array or the path of its file";

fn json(keypair: &Keypair) -> String {
    write_keypair(keypair, &mut Vec::new()).unwrap()
}

fn temp_path(name: &str, keypair: &Keypair) -> PathBuf {
    std::env::temp_dir().join(format!("marinade-keypair-{name}-{}.json", keypair.pubkey()))
}

fn temp_file(name: &str, keypair: &Keypair, content: &str) -> PathBuf {
    let path = temp_path(name, keypair);
    std::fs::write(&path, content).unwrap();
    path
}

fn read_error(text: &str) -> String {
    format!(
        "reading the keypair file: {}",
        std::fs::read_to_string(text).unwrap_err()
    )
}

#[test]
fn json_text_parses() {
    let keypair = Keypair::new();
    assert_eq!(parse(&json(&keypair)).unwrap().pubkey(), keypair.pubkey());
    let padded = format!("\n  {}  \n", json(&keypair));
    assert_eq!(parse(&padded).unwrap().pubkey(), keypair.pubkey());
}

#[test]
fn a_file_path_parses_with_surrounding_whitespace() {
    let keypair = Keypair::new();
    let path = temp_file("path", &keypair, &json(&keypair));
    let text = format!("  {}\n", path.display());
    assert_eq!(parse(&text).unwrap().pubkey(), keypair.pubkey());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_missing_file_reports_the_io_error_without_the_path() {
    let path = temp_path("missing", &Keypair::new());
    let text = path.to_str().unwrap();
    let error = parse(text).unwrap_err();
    assert_eq!(error, read_error(text));
    assert!(!error.contains(text), "{error}");
}

#[test]
fn a_file_without_a_keypair_is_a_fixed_message() {
    let path = temp_file("empty", &Keypair::new(), "[1, 2, 3]");
    let text = path.to_str().unwrap();
    let error = parse(text).unwrap_err();
    assert_eq!(error, NO_KEYPAIR_IN_FILE);
    assert!(!error.contains(text), "{error}");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn malformed_json_is_a_fixed_message() {
    assert_eq!(parse("[1, 2").unwrap_err(), NOT_JSON);
}

#[test]
fn a_mistyped_secret_is_never_echoed() {
    let secret = Keypair::new().to_base58_string();
    let error = parse(&secret).unwrap_err();
    assert_eq!(error, BASE58_UNSUPPORTED);
    assert!(!error.contains(&secret[..secret.len() / 2]), "{error}");
}

#[test]
fn an_error_never_echoes_the_key() {
    let keypair = Keypair::new();
    let full = json(&keypair);
    let truncated = format!("{}]", &full[..full.rfind(',').unwrap()]);
    let secret = &truncated[1..truncated.len() / 2];

    let inline = parse(&truncated).unwrap_err();
    assert_eq!(inline, NOT_JSON);
    assert!(!inline.contains(secret), "{inline}");

    let path = temp_file("truncated", &keypair, &truncated);
    let text = path.to_str().unwrap();
    let from_file = parse(text).unwrap_err();
    assert_eq!(from_file, NO_KEYPAIR_IN_FILE);
    assert!(!from_file.contains(secret), "{from_file}");
    assert!(!from_file.contains(text), "{from_file}");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn deserialize_wraps_parse() {
    let keypair = Keypair::new();
    let text = json(&keypair);
    let loaded = deserialize(StrDeserializer::<ValueError>::new(&text)).unwrap();
    assert_eq!(loaded.pubkey(), keypair.pubkey());
    let error = deserialize(StrDeserializer::<ValueError>::new("[1, 2"))
        .err()
        .unwrap();
    assert_eq!(error.to_string(), NOT_JSON);
}
