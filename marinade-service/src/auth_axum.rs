//! The axum face of `auth`. `Auth<C>` gates a handler on a capability.
//!
//! Add [`Auth<Read>`](Auth) or [`Auth<Write>`](Auth) as a handler argument and
//! the route is gated. The router state supplies the verifier through
//! [`ProvideJwtAuth`], and a state that has none, meaning no secret was
//! configured, answers `503`. So an operator surface without a secret is
//! unreachable rather than open. A rejection is a bare status: `401` for a
//! missing or invalid token and `403` for a valid one that lacks the scope, so a
//! probe learns nothing from it.
//!
//! ```rust
//! use axum::Router;
//! use axum::routing::get;
//! use marinade_service::auth::JwtAuth;
//! use marinade_service::auth::Read;
//! use marinade_service::auth_axum::Auth;
//! use marinade_service::auth_axum::ProvideJwtAuth;
//!
//! #[derive(Clone)]
//! struct AppState {
//!     auth: Option<JwtAuth>,
//! }
//!
//! impl ProvideJwtAuth for AppState {
//!     fn jwt_auth(&self) -> Option<&JwtAuth> {
//!         self.auth.as_ref()
//!     }
//! }
//!
//! async fn whoami(auth: Auth<Read>) -> String {
//!     auth.0.sub
//! }
//!
//! # fn main() -> anyhow::Result<()> {
//! let secret = std::env::var("ADMIN_JWT_SECRET").ok();
//! let state = AppState {
//!     auth: secret
//!         .map(|secret| JwtAuth::new(secret.as_bytes()))
//!         .transpose()?,
//! };
//! let app: Router = Router::new().route("/whoami", get(whoami)).with_state(state);
//! # Ok(())
//! # }
//! ```

use std::marker::PhantomData;

use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::response::IntoResponse;
use axum::response::Response;

use crate::auth::AuthError;
use crate::auth::Capability;
use crate::auth::Claims;
use crate::auth::JwtAuth;

/// Router state that can supply the verifier. `None` means no secret is
/// configured, and every gated route then answers `503`.
pub trait ProvideJwtAuth {
    fn jwt_auth(&self) -> Option<&JwtAuth>;
}

/// A failed authorization, rendered as a bare status so no detail leaks.
pub struct AuthRejection(StatusCode);

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}

/// Extractor that authorizes the request against `C`'s capability. The claims
/// it carries are the verified token's.
pub struct Auth<C: Capability>(pub Claims, PhantomData<C>);

impl<C, S> FromRequestParts<S> for Auth<C>
where
    C: Capability,
    S: ProvideJwtAuth + Send + Sync,
{
    type Rejection = AuthRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = state
            .jwt_auth()
            .ok_or(AuthRejection(StatusCode::SERVICE_UNAVAILABLE))?;
        let token = bearer_token(parts).ok_or(AuthRejection(StatusCode::UNAUTHORIZED))?;
        let claims = auth
            .authorize(token, C::CAP)
            .map_err(|err| AuthRejection(status_for(err)))?;
        Ok(Auth(claims, PhantomData))
    }
}

fn bearer_token(parts: &Parts) -> Option<&str> {
    parts
        .headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

fn status_for(err: AuthError) -> StatusCode {
    match err {
        AuthError::Invalid => StatusCode::UNAUTHORIZED,
        AuthError::Forbidden => StatusCode::FORBIDDEN,
    }
}
