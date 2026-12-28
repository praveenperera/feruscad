#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# keep the native release profile intact, including its overflow checks
export CARGO_PROFILE_RELEASE_OPT_LEVEL=3 CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_DEBUG=false

build_module() {
  local file="site/convert/$1.wasm"
  shift
  cargo build --locked --target wasm32-unknown-unknown --release -p feruscad-wasm --no-default-features "$@"
  cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/feruscad_wasm.wasm" "$file"
  gzip -9nc "$file" > "$file.gz"
  printf '%s: %s bytes raw, %s bytes gzip -9\n' "$file" "$(wc -c < "$file")" "$(wc -c < "$file.gz")"
}

# Keep the core browser module compact with fat LTO; the on-demand cadmpeg module stays on thin LTO
CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 build_module feruscad_wasm
build_module feruscad_wasm_cadmpeg --features cadmpeg

# Cloudflare limits each deployed asset to 25 MiB
oversized=$(find site -type f ! -path '*/.*' ! -name '*.wasm' ! -name '*.sh' ! -name README.md -size +26214399c)
if [[ -n "$oversized" ]]; then
  printf 'Static assets must be smaller than 25 MiB:\n%s\n' "$oversized" >&2
  exit 1
fi
