#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST="$ROOT/examples/web-editor/dist"

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "缺少 wasm-bindgen CLI，请先安装：cargo install --locked wasm-bindgen-cli" >&2
  exit 1
fi

HOST_SYSROOT="$(rustc --print sysroot)"
EXTRA_FLAGS='--cfg getrandom_backend="custom"'
if [ ! -d "$HOST_SYSROOT/lib/rustlib/wasm32-unknown-unknown" ] \
  && [ -d "$HOME/.local/share/rust-wasm-sysroot/lib/rustlib/wasm32-unknown-unknown" ]; then
  EXTRA_FLAGS="$EXTRA_FLAGS --sysroot=$HOME/.local/share/rust-wasm-sysroot"
fi

export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS:-} $EXTRA_FLAGS"

# 根 Cargo.toml 保持 strip = true 剥离所有原生 release 符号；
# wasm32 编译期临时保留 target_features 供 wasm-bindgen / wasm-opt 读取，
# 调试信息仍被剥离，name / producers 段由下方 wasm-bindgen 与 wasm-opt 彻底清零。
cargo build \
  --manifest-path "$ROOT/Cargo.toml" \
  -p mapperdx-web-editor \
  --target wasm32-unknown-unknown \
  --release \
  --config 'profile.release.opt-level="z"' \
  --config 'profile.release.strip="debuginfo"'

rm -rf "$DIST"
mkdir -p "$DIST"

wasm-bindgen \
  --target web \
  --no-typescript \
  --remove-name-section \
  --remove-producers-section \
  --out-dir "$DIST" \
  "$ROOT/target/wasm32-unknown-unknown/release/mapperdx_web_editor.wasm"

if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --strip-debug --strip-producers \
    "$DIST/mapperdx_web_editor_bg.wasm" -o "$DIST/mapperdx_web_editor_bg.wasm"
fi

# 按 nsh-platform-web 约定适配 wasm-bindgen glue（导出 __nsh_imports / __nsh_finalize，剥离外部模块 bare import）
python3 - "$DIST/mapperdx_web_editor.js" <<'PY'
import re, sys, pathlib
p = pathlib.Path(sys.argv[1])
src = p.read_text(encoding="utf-8")
lines = []
for line in src.splitlines():
    m = re.match(r'^import\s+\*\s+as\s+(\w+)\s+from\s+[\'"]([^./][^\'"]*)[\'"];?$', line.strip())
    if m:
        lines.append(f"const {m.group(1)} = {{}};")
    else:
        lines.append(line)
lines.append("export { __wbg_get_imports as __nsh_imports, __wbg_finalize_init as __nsh_finalize };")
p.write_text("\n".join(lines) + "\n", encoding="utf-8")
PY

# 提取 nsh-platform-web 的 browser 运行时 JS（nsh.js 与 browser/*.js）
NSH_WEB_CRATE="$(find "$HOME/.cargo/registry/cache" -name 'nsh-platform-web-0.11.1.crate' | head -n 1)"
if [ -z "$NSH_WEB_CRATE" ]; then
  echo "未在 ~/.cargo/registry/cache 找到 nsh-platform-web-0.11.1.crate" >&2
  exit 1
fi

TMP_NSH="$(mktemp -d)"
trap 'rm -rf "$TMP_NSH"' EXIT
tar -xzf "$NSH_WEB_CRATE" -C "$TMP_NSH" "nsh-platform-web-0.11.1/web/nsh.js" "nsh-platform-web-0.11.1/web/browser"
cp "$TMP_NSH/nsh-platform-web-0.11.1/web/nsh.js" "$DIST/nsh.js"
cp -r "$TMP_NSH/nsh-platform-web-0.11.1/web/browser" "$DIST/browser"
find "$DIST/browser" -name '*.test.mjs' -o -name '*.py' -o -name 'package-size.mjs' | xargs -r rm -f

ls -lh "$DIST"
echo "完整 Web 编辑器构建完成：$DIST"
echo "在仓库根目录运行：python3 -m http.server 8080"
echo "浏览器访问：http://localhost:8080/examples/web-editor/"
