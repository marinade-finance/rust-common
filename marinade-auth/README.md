# marinade-auth

Checks the access JWTs of the Marinade auth service (`siws-auth-api`). Call
`Verifier::spawn` one time at startup. Then the `Subject` extractor gives each
handler the wallet address of the caller.

## Use

```toml
[dependencies]
marinade-auth = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["axum"] }
```

```rust,no_run
use std::time::Duration;

use anyhow::Result;
use axum::Router;
use axum::extract::FromRef;
use axum::routing::get;
use marinade_auth::Subject;
use marinade_auth::Verifier;
use marinade_auth::VerifierConfig;
use marinade_auth::VerifierTimings;

#[derive(Clone)]
struct AppState {
    verifier: Verifier,
}

impl FromRef<AppState> for Verifier {
    fn from_ref(state: &AppState) -> Self {
        state.verifier.clone()
    }
}

async fn whoami(Subject(wallet): Subject) -> String {
    wallet
}

fn router() -> Result<Router> {
    let (verifier, _refresh) = Verifier::spawn(
        VerifierConfig {
            jwks_url: "https://auth.marinade.finance/.well-known/jwks.json",
            issuer: "https://auth.marinade.finance",
            audience: "urn:marinade:address-book",
            refresh_interval: Duration::from_secs(300),
            timings: VerifierTimings::default(),
        },
        || { /* the keys are present: mark the service ready */ },
    )?;
    Ok(Router::new()
        .route("/whoami", get(whoami))
        .with_state(AppState { verifier }))
}
```

Call `Verifier::spawn` inside a Tokio runtime.

## What you get

- A valid token is an EdDSA JWT from `issuer`, for `audience`, that is not
  expired. A request without one gets 401.
- `Verifier::spawn` starts a background task that keeps the keys of the issuer
  current. You do not spawn or poll anything.
- The second argument runs at the first background fetch that passes. Use it
  to mark the service ready.
- A fetch skips a key that it cannot use. A JWK set with no key left is a
  failed fetch: the last keys stay, and the service does not become ready.
- If the background task stops, every token fails.
- `jwks_url` must be `https`. `http` works only for `localhost` or a loopback IP.
- `VerifierTimings::default()` allows 60 s of clock skew on `exp`, fetches
  again at most once a minute for an unknown `kid`, stops a fetch after 10 s,
  and retries a failed fetch after 5 s. `retry` must not be more than
  `refresh_interval`.

Without the `axum` feature, call `verifier.verify(token)`. It gives the wallet
address, or `None`.
