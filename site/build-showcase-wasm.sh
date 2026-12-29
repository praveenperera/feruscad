#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# keep the native release profile intact, including overflow checks, while balancing wasm size and rebuild speed
export CARGO_PROFILE_RELEASE_OPT_LEVEL=s
export CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_DEBUG=false
export CARGO_PROFILE_RELEASE_LTO=fat
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1

out_raw="site/demos/feruscad_model.wasm"
out_gz="site/demos/feruscad_model.wasm.gz"

# the geometry engine does nearly all the work of a rebuild, so it alone is built for speed
cargo build --locked --target wasm32-unknown-unknown --release -p feruscad-wasm --no-default-features --features model \
  --config 'profile.release.package.feruscad-kernel.opt-level=3'
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/feruscad_wasm.wasm" "$out_raw"

if command -v wasm-opt >/dev/null 2>&1; then
  tmp_opt="${out_raw}.opt"
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals "$out_raw" -o "$tmp_opt"
  mv "$tmp_opt" "$out_raw"
fi

gzip -9nc "$out_raw" > "$out_gz"
raw_bytes=$(wc -c < "$out_raw")
gz_bytes=$(wc -c < "$out_gz")
printf '%s: %s bytes raw, %s bytes gzip -9\n' "$out_raw" "$raw_bytes" "$gz_bytes"

# Cloudflare Pages / Workers Assets caps each deployed file at 25 MiB (26,214,400 bytes)
if (( gz_bytes >= 26214400 )); then
  printf 'Static asset exceeds 25 MiB Cloudflare limit: %s (%s bytes)\n' "$out_gz" "$gz_bytes" >&2
  exit 1
fi
