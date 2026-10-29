//! A signer from solana-keygen's JSON byte array, given inline or as the path of
//! its file.

use serde::{Deserialize, Deserializer};
use solana_keypair::{Keypair, read_keypair};

const BASE58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Reads `text`, trimmed, as solana-keygen's JSON byte array when it starts with
/// `[`, and as the path of a file holding one otherwise. A base58 secret is
/// rejected before it can be opened as a path.
///
/// An error never repeats `text`: not the key, and not the path either, since a
/// mistyped secret would be printed as one.
pub fn parse(text: &str) -> Result<Keypair, String> {
    let text = text.trim();
    if text.starts_with('[') {
        return read_keypair(&mut text.as_bytes())
            .map_err(|_| "not a keypair as solana-keygen's JSON byte array".to_string());
    }
    if (87..=88).contains(&text.len()) && text.chars().all(|c| BASE58.contains(c)) {
        return Err(
            "a base58 keypair is not supported, only solana-keygen's JSON byte array or the path of its file"
                .to_string(),
        );
    }
    let file = std::fs::read_to_string(text)
        .map_err(|error| format!("reading the keypair file: {error}"))?;
    read_keypair(&mut file.as_bytes()).map_err(|_| {
        "the keypair file holds no keypair as solana-keygen's JSON byte array".to_string()
    })
}

/// [`parse`] as a serde `deserialize_with` function. confique applies it to an
/// `Option<Keypair>` field too.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Keypair, D::Error> {
    let text = String::deserialize(deserializer)?;
    parse(&text).map_err(serde::de::Error::custom)
}
