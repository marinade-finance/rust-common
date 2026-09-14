//! Process lifecycle: how a service starts observing, how it ends, behind the
//! `health` feature whether it says it is healthy, and behind `auth` who may
//! call its operator surface.
//!
//! Everything here is installed once at startup and torn down at exit. Tracing
//! lives here for that reason and not in a crate of its own: [`TracingGuard`] is
//! precisely a teardown obligation, the same shape of thing as the panic hook
//! and [`shutdown_signal`].
//!
//! | feature | adds | unlocks |
//! |---|---|---|
//! | (default) | tokio, log, the opentelemetry stack | [`setup_apm_tracing`], [`install_panic_exit_hook`], [`shutdown_signal`], [`try_join_spawned!`] |
//! | `health` | `dashmap`, `serde` | `health` |
//! | `auth` | `jsonwebtoken`, `serde` | `auth` |
//! | `axum` | `axum`, and `auth` | `auth_axum` |
//!
//! Serve the registry at `/health/live` and `/health/ready` — the org
//! convention.

pub mod apm;
#[cfg(feature = "auth")]
pub mod auth;
#[cfg(feature = "axum")]
pub mod auth_axum;
#[cfg(feature = "health")]
pub mod health;
pub mod panic_hook;
pub mod shutdown;
pub mod tasks;

pub use crate::apm::{TracingGuard, setup_apm_tracing};
pub use crate::panic_hook::install_panic_exit_hook;
pub use crate::shutdown::shutdown_signal;

// Re-exported so `try_join_spawned!` can name `tokio` and `anyhow` through
// `$crate`, making the macro work in a consumer that has neither in scope.
#[doc(hidden)]
pub use anyhow as __anyhow;
#[doc(hidden)]
pub use tokio as __tokio;

#[cfg(test)]
mod apm_test;
#[cfg(all(test, feature = "axum"))]
mod auth_axum_test;
#[cfg(all(test, feature = "auth"))]
mod auth_test;
#[cfg(all(test, feature = "health"))]
mod health_test;
#[cfg(test)]
mod panic_hook_test;
#[cfg(test)]
mod shutdown_test;
#[cfg(test)]
mod tasks_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
