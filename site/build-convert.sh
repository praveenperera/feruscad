#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# keep the native release profile intact, including its overflow checks
export CARGO_PROFILE_RELEASE_OPT_LEVEL=z CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_DEBUG=false

# the page loads each module at its first use, so the standard one has no code for the other formats
build() {
  local file=site/convert/feruscad_$1.wasm
  shift
  cargo build --locked --target wasm32-unknown-unknown --release -p feruscad-wasm "$@"
  cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/feruscad_wasm.wasm" "$file"
  printf '%s: %s bytes raw, %s bytes gzip -9\n' "$file" "$(wc -c < "$file")" "$(gzip -9nc "$file" | wc -c)"
}
build parasolid --features experimental-parasolid
build wasm
