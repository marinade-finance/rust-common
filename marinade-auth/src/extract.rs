//! The axum face of [`Verifier`]: [`Subject`] gates a handler on a valid access JWT.
//!
//! ```rust
//! use axum::Router;
//! use axum::extract::FromRef;
//! use axum::routing::get;
//! use marinade_auth::Subject;
//! use marinade_auth::Verifier;
//!
//! #[derive(Clone)]
//! struct AppState {
//!     verifier: Verifier,
//! }
//!
//! impl FromRef<AppState> for Verifier {
//!     fn from_ref(state: &AppState) -> Self {
//!         state.verifier.clone()
//!     }
//! }
//!
//! async fn whoami(Subject(wallet): Subject) -> String {
//!     wallet
//! }
//!
//! fn router(verifier: Verifier) -> Router {
//!     Router::new()
//!         .route("/whoami", get(whoami))
//!         .with_state(AppState { verifier })
//! }
//! ```

use axum::extract::FromRef;
use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::header::WWW_AUTHENTICATE;
use axum::http::request::Parts;
use axum::response::IntoResponse;
use axum::response::Response;

use crate::verifier::Verifier;

/// The `sub` of a valid access JWT in `Authorization: Bearer`.
pub struct Subject(pub String);

/// 401 with `WWW-Authenticate: Bearer`, the same for every failed check.
pub struct Unauthorized;

impl IntoResponse for Unauthorized {
    fn into_response(self) -> Response {
        (StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response()
    }
}

impl<S> FromRequestParts<S> for Subject
where
    Verifier: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Unauthorized;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .and_then(|(scheme, token)| {
                scheme
                    .eq_ignore_ascii_case("Bearer")
                    .then_some(token.trim_start())
            })
            .ok_or(Unauthorized)?;
        Verifier::from_ref(state)
            .verify(token)
            .await
            .map(Subject)
            .ok_or(Unauthorized)
    }
}
