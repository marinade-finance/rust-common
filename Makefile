.PHONY: build test test-all lint fmt clean audit

build:
	cargo build --workspace

# Fast unit tests. The container-gated integration tests are #[ignore]d here.
test:
	cargo test --workspace --all-features

# Adds the container-gated tests (marinade-test's Redis fixture); needs docker/podman.
test-all:
	cargo test --workspace --all-features -- --include-ignored

# Both feature states: a crate doc that links a cfg-gated module resolves with
# the feature on and breaks with it off, and neither clippy nor the tests build
# docs, so only this catches it.
lint:
	cargo clippy --workspace --all-targets --all-features
	cargo fmt --all --check
	RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps --all-features
	RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps

fmt:
	cargo fmt --all

# Needs cargo-audit (`cargo install cargo-audit`).
audit:
	cargo audit

clean:
	cargo clean
