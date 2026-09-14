//! HS256 bearer tokens for an operator surface: a CLI mints them, a service
//! verifies them, and a handler gates on a capability.
//!
//! A token carries one `scope`, `read` or `write`, and `write` satisfies a
//! `read` gate. [`JwtAuth`] holds the secret and does both the mint and the
//! verify, and names no framework, so the CLI that mints and the API that
//! verifies share one type. Behind the `axum` feature, `Auth<C>` is the
//! extractor that turns a capability into a handler argument, and
//! `ProvideJwtAuth` is how the router state hands it the verifier.

use anyhow::Result;
use jsonwebtoken::DecodingKey;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use jsonwebtoken::Validation;
use jsonwebtoken::decode;
use jsonwebtoken::encode;
use serde::Deserialize;
use serde::Serialize;

/// A gate a token can be minted for; `CAP` is the `scope` the token carries.
pub trait Capability {
    const CAP: &'static str;
}

/// Read-only access, granted by a `read` or a `write` token.
pub struct Read;

impl Capability for Read {
    const CAP: &'static str = "read";
}

/// Read and write access, granted by a `write` token only.
pub struct Write;

impl Capability for Write {
    const CAP: &'static str = "write";
}

/// Operator token claims: `sub` for audit, `scope` the capability, `iat`/`exp`
/// UNIX seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub scope: String,
    pub iat: u64,
    pub exp: u64,
}

impl Claims {
    /// `scope` is granted directly, or implied by a broader one: `write`
    /// satisfies `read`.
    pub fn allows(&self, scope: &str) -> bool {
        self.scope == scope || (self.scope == Write::CAP && scope == Read::CAP)
    }
}

/// Why a token was rejected — coarse by design, so a response carries no hint
/// about which check failed: `Invalid` is a 401, `Forbidden` a 403.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// Failed signature, expiry, or shape checks.
    Invalid,
    /// A valid token that lacks the required scope.
    Forbidden,
}

/// An HS256 secret that both mints and verifies tokens.
#[derive(Clone)]
pub struct JwtAuth {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

impl JwtAuth {
    pub fn new(secret: &[u8]) -> Self {
        // HS256 with expiry checking, and no audience to validate.
        let validation = Validation {
            validate_aud: false,
            ..Validation::default()
        };
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
            validation,
        }
    }

    /// Mint a signed token for `sub` with `scope`, valid for `ttl_secs` from
    /// `now_secs` (both UNIX seconds).
    pub fn mint(&self, sub: &str, scope: &str, now_secs: u64, ttl_secs: u64) -> Result<String> {
        let claims = Claims {
            sub: sub.to_string(),
            scope: scope.to_string(),
            iat: now_secs,
            exp: now_secs.saturating_add(ttl_secs),
        };
        Ok(encode(&Header::default(), &claims, &self.encoding)?)
    }

    /// Verify signature and expiry, then require `scope`. Returns the claims.
    pub fn authorize(&self, token: &str, scope: &str) -> Result<Claims, AuthError> {
        let claims = decode::<Claims>(token, &self.decoding, &self.validation)
            .map_err(|_| AuthError::Invalid)?
            .claims;
        if !claims.allows(scope) {
            return Err(AuthError::Forbidden);
        }
        Ok(claims)
    }
}
