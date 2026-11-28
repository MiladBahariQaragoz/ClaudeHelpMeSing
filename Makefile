# Local checks to run before every commit (no CI by decision).
.PHONY: check fmt clippy test

check: fmt clippy test

fmt:
	cargo fmt --all --check

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace
