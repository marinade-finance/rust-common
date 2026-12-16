use axum::Router;
use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::header::WWW_AUTHENTICATE;
use axum::response::Response;
use axum::routing::get;
use tower::ServiceExt;

use crate::extract::Subject;
use crate::test_tokens::WALLET;
use crate::test_tokens::ready_verifier;
use crate::test_tokens::valid_token;

async fn whoami(Subject(wallet): Subject) -> String {
    wallet
}

/// `GET /whoami` with `authorization` as the `Authorization` header, if any.
async fn call(app: &Router, authorization: Option<&str>) -> Response {
    let mut request = Request::get("/whoami");
    if let Some(value) = authorization {
        request = request.header(AUTHORIZATION, value);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

/// A valid `Bearer` token, with the scheme in any case and one or more spaces -> the
/// handler gets `sub`.
#[tokio::test]
async fn gives_the_handler_the_subject() {
    let (verifier, _refresh) = ready_verifier().await;
    let app = Router::new()
        .route("/whoami", get(whoami))
        .with_state(verifier);

    for scheme in ["Bearer ", "bearer ", "BeArEr ", "Bearer   "] {
        let response = call(&app, Some(&format!("{scheme}{}", valid_token()))).await;

        assert_eq!(response.status(), StatusCode::OK, "{scheme}");
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body, WALLET, "{scheme}");
    }
}

/// No header, another scheme, or a bad token -> 401 with `WWW-Authenticate: Bearer`.
#[tokio::test]
async fn refuses_a_request_without_a_valid_token() {
    let (verifier, _refresh) = ready_verifier().await;
    let app = Router::new()
        .route("/whoami", get(whoami))
        .with_state(verifier);
    let basic = format!("Basic {}", valid_token());
    let cases = [
        ("no header", None),
        ("another scheme", Some(basic.as_str())),
        ("a bad token", Some("Bearer not.a.jwt")),
    ];

    for (case, authorization) in cases {
        let response = call(&app, authorization).await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{case}");
        assert_eq!(response.headers()[WWW_AUTHENTICATE], "Bearer", "{case}");
    }
}
