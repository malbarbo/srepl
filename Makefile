TARGET_DIR = $(or $(CARGO_TARGET_DIR),target)
WASM_TARGET = wasm32-wasip1
# The builds for this machine have both of its runtimes. scripts/coverage.sh uses
# the same.
export CARGO_FLAGS = --workspace --features toy/wasmtime
# The configuration is also that of toy/web, where Deno does not find it.
DENO_FLAGS = --config web/deno.json --frozen
DENO_DIRS = web toy/web

.PHONY: check test test-musl test-web test-web-release measure coverage

# The formatters, the lints, and the builds with other features: swasm alone,
# wasmtime alone, which is the build for Windows and macOS, and what a browser
# runs, which has neither.
check:
	cargo fmt --all -- --check
	cargo clippy $(CARGO_FLAGS) --all-targets -- -D warnings
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy $(CARGO_FLAGS) --no-default-features --all-targets -- -D warnings
	cargo clippy --workspace --no-default-features --features toy/page --target $(WASM_TARGET) \
	--examples --bins --lib -- -D warnings
	nixfmt --check flake.nix
	deno fmt --config web/deno.json --check $(DENO_DIRS)
	deno lint --config web/deno.json $(DENO_DIRS)
	deno check $(DENO_FLAGS) $(DENO_DIRS)

test:
	cargo test $(CARGO_FLAGS)

# swasm in the static programs of Linux, those of aarch64 under qemu.
test-musl:
	cargo test --workspace \
	--target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl

# The host, and the toy on it, in Deno. The tests that a browser may answer in
# another way run also in a page, if CHROMIUM names a browser.
test-web:
	cargo build -p toy --no-default-features --features page --target $(WASM_TARGET) \
	--bins --examples
	cargo run -q -p toy --no-default-features --example lists > $(TARGET_DIR)/lists.json
	TOY_WASM=$(TARGET_DIR)/$(WASM_TARGET)/debug/toy.wasm \
	TOY_EXAMPLES=$(TARGET_DIR)/$(WASM_TARGET)/debug/examples \
	TOY_LISTS=$(TARGET_DIR)/lists.json \
	deno test $(DENO_FLAGS) -A $(DENO_DIRS)

# The functions of a language and their guard in a release build, which the
# optimizers could take away.
test-web-release:
	cargo build --release -p toy --no-default-features --features page --target $(WASM_TARGET) \
	--example cells
	mkdir -p $(TARGET_DIR)/release-web
	wasm-opt -Oz $(TARGET_DIR)/$(WASM_TARGET)/release/examples/cells.wasm \
	-o $(TARGET_DIR)/release-web/cells.wasm
	TOY_RELEASE=1 TOY_EXAMPLES=$(TARGET_DIR)/release-web \
	deno test $(DENO_FLAGS) -A toy/web/cells_test.ts

# The time and the memory of a session, on wasmtime, on swasm, in Deno and, if
# CHROMIUM names a browser, in a page.
measure:
	cargo build -q --release -p toy --no-default-features --target $(WASM_TARGET)
	cargo build -q --release -p toy --features wasmtime --example measure
	cargo run -q --release -p toy --features wasmtime --example measure -- drc
	cargo run -q --release -p toy --features wasmtime --example measure -- copying
	cargo run -q --release -p toy --features wasmtime --example measure -- swasm
	TOY_WASM=$(TARGET_DIR)/$(WASM_TARGET)/release/toy.wasm \
	deno run $(DENO_FLAGS) -A toy/web/measure.ts

coverage:
	scripts/coverage.sh
