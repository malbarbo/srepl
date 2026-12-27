TARGET_DIR = $(or $(CARGO_TARGET_DIR),target)
WASM_TARGET = wasm32-wasip1
# Says where the flake put simplecode, whose name TypeScript imports.
IMPORT_MAP = $(TARGET_DIR)/import_map.json
# The builds for this machine have both of its runtimes. scripts/coverage.sh uses
# the same.
export CARGO_FLAGS = --workspace --features toy/wamr
DENO_FLAGS = --config toy/web/deno.json --import-map $(IMPORT_MAP)

.PHONY: check test test-musl test-web measure coverage import-map

# The formatters, the lints, and the builds with other features: WAMR alone, and
# what a browser runs, which has neither WAMR nor wasmtime.
check: import-map
	cargo fmt --all -- --check
	cargo clippy $(CARGO_FLAGS) --all-targets -- -D warnings
	cargo clippy $(CARGO_FLAGS) --no-default-features --all-targets -- -D warnings
	cargo clippy --workspace --no-default-features --target $(WASM_TARGET) -- -D warnings
	nixfmt --check flake.nix
	deno fmt --check toy/web
	deno lint toy/web
	deno check $(DENO_FLAGS) toy/web

test:
	cargo test $(CARGO_FLAGS)

# WAMR in the static programs of Linux, those of aarch64 under qemu.
MUSL_TARGETS = x86_64-unknown-linux-musl aarch64-unknown-linux-musl
test-musl: $(MUSL_TARGETS:%=test-%)

test-%-unknown-linux-musl:
	cargo test --workspace --no-default-features --features toy/wamr --target $*-unknown-linux-musl

# The toy in Deno, on the host of simplecode.
test-web: import-map
	cargo build -p toy --no-default-features --target $(WASM_TARGET)
	cargo run -q -p toy --no-default-features --example lists > $(TARGET_DIR)/lists.json
	TOY_WASM=$(TARGET_DIR)/$(WASM_TARGET)/debug/toy.wasm \
	TOY_LISTS=$(TARGET_DIR)/lists.json \
	deno test $(DENO_FLAGS) --allow-read --allow-env toy/web

# The time and the memory of a session, on wasmtime, on WAMR, in Deno and, if CHROMIUM
# names a browser, in a page.
measure: import-map
	cargo build -q --release -p toy --no-default-features --target $(WASM_TARGET)
	cargo build -q --release -p toy --features wamr --example measure
	cargo run -q --release -p toy --features wamr --example measure -- drc
	cargo run -q --release -p toy --features wamr --example measure -- copying
	cargo run -q --release -p toy --features wamr --example measure -- wamr
	TOY_WASM=$(TARGET_DIR)/$(WASM_TARGET)/release/toy.wasm IMPORT_MAP=$(IMPORT_MAP) \
	deno run $(DENO_FLAGS) -A toy/web/measure.ts

import-map:
	@test -n "$(SIMPLECODE)" || { echo "SIMPLECODE is not set: run in nix develop" >&2; exit 1; }
	@mkdir -p $(TARGET_DIR)
	@echo '{"imports": {"simplecode/": "file://$(SIMPLECODE)/src/"}}' > $(IMPORT_MAP)

coverage:
	scripts/coverage.sh
