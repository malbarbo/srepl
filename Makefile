.PHONY: check test test-web coverage

# The formatters, the lints, and the build that a browser runs, which has no
# wasmtime.
check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy --workspace --no-default-features --target wasm32-wasip1 -- -D warnings
	nixfmt --check flake.nix

test:
	cargo test --workspace

coverage:
	scripts/coverage.sh
