#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/examples/web-player/pkg"

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "缺少 wasm-bindgen CLI，请先安装：cargo install wasm-bindgen-cli" >&2
  exit 1
fi

HOST_SYSROOT="$(rustc --print sysroot)"
if [ ! -d "$HOST_SYSROOT/lib/rustlib/wasm32-unknown-unknown" ] \
  && [ -d "$HOME/.local/share/rust-wasm-sysroot/lib/rustlib/wasm32-unknown-unknown" ]; then
  export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS:-} --sysroot=$HOME/.local/share/rust-wasm-sysroot"
fi

cargo build \
  --manifest-path "$ROOT/Cargo.toml" \
  -p mapperdx-web \
  --target wasm32-unknown-unknown \
  --release \
  --config 'profile.release.strip="debuginfo"'

mkdir -p "$OUT"
wasm-bindgen \
  --target web \
  --no-typescript \
  --out-dir "$OUT" \
  "$ROOT/target/wasm32-unknown-unknown/release/mapperdx_web.wasm"

if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Os "$OUT/mapperdx_web_bg.wasm" -o "$OUT/mapperdx_web_bg.wasm"
fi

ls -lh "$OUT"
echo "构建完成：$OUT"
echo "请在仓库根目录启动静态服务：python3 -m http.server 8080"
echo "然后访问：http://localhost:8080/examples/web-player/"
