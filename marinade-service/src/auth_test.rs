use crate::auth::{AuthError, Capability, JwtAuth, Read, Write};

/// ~2096, so `exp` never passes mid-run.
const FUTURE: u64 = 4_000_000_000;

#[test]
fn round_trip_authorizes_matching_scope() {
    let auth = JwtAuth::new(b"test-secret").unwrap();
    let token = auth.mint("ondra", Write::CAP, FUTURE, 3_600).unwrap();

    let claims = auth.authorize(&token, Write::CAP).unwrap();

    assert_eq!(claims.sub, "ondra");
    assert_eq!(claims.scope, Write::CAP);
    assert_eq!(claims.iat, FUTURE);
    assert_eq!(claims.exp, FUTURE + 3_600);
}

#[test]
fn rejects_wrong_scope() {
    let auth = JwtAuth::new(b"test-secret").unwrap();
    let token = auth.mint("ondra", "other", FUTURE, 3_600).unwrap();

    assert_eq!(
        auth.authorize(&token, Write::CAP),
        Err(AuthError::Forbidden)
    );
}

#[test]
fn rejects_wrong_secret() {
    let token = JwtAuth::new(b"secret-a")
        .unwrap()
        .mint("ondra", Write::CAP, FUTURE, 3_600)
        .unwrap();
    let other = JwtAuth::new(b"secret-b").unwrap();

    assert_eq!(other.authorize(&token, Write::CAP), Err(AuthError::Invalid));
}

#[test]
fn rejects_expired_token() {
    let auth = JwtAuth::new(b"test-secret").unwrap();
    // `iat` at the epoch with a one-second ttl: long expired.
    let token = auth.mint("ondra", Write::CAP, 1, 1).unwrap();

    assert_eq!(auth.authorize(&token, Write::CAP), Err(AuthError::Invalid));
}

#[test]
fn write_token_satisfies_read_requirement() {
    let auth = JwtAuth::new(b"test-secret").unwrap();
    let token = auth.mint("ondra", Write::CAP, FUTURE, 3_600).unwrap();

    assert!(auth.authorize(&token, Read::CAP).is_ok());
}

#[test]
fn read_token_does_not_satisfy_write_requirement() {
    let auth = JwtAuth::new(b"test-secret").unwrap();
    let token = auth.mint("ondra", Read::CAP, FUTURE, 3_600).unwrap();

    assert_eq!(
        auth.authorize(&token, Write::CAP),
        Err(AuthError::Forbidden)
    );
}

#[test]
fn rejects_an_empty_secret() {
    assert!(JwtAuth::new(b"").is_err());
}
