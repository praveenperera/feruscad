#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# keep the native release profile intact, including its overflow checks
export CARGO_PROFILE_RELEASE_OPT_LEVEL=3 CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_DEBUG=false
cargo build --locked --target wasm32-unknown-unknown --release -p feruscad-wasm
file=site/convert/feruscad_wasm.wasm
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/feruscad_wasm.wasm" "$file"
# the raw module exceeds the Cloudflare Workers limit for one static asset
gzip -9nc "$file" > "$file.gz"
printf '%s bytes raw, %s bytes gzip -9\n' "$(wc -c < "$file")" "$(wc -c < "$file.gz")"
