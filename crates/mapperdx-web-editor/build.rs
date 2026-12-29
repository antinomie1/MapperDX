//! 构建期将 `crates/mapperdx-app/ui/App.tsx` 打包为浏览器 ES 模块 `app.js`，
//! 并在 `wasm32` 目标上设置 8 MiB WASM 栈空间（对齐 `nsh-platform-web` 规范）。

use std::path::{Path, PathBuf};

use nsh_bundler::{BundleOptions, bundle};
use nsh_core::element::description::SetDescription;

fn emit_rerun_recursive(dir: &Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            emit_rerun_recursive(&path);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-link-arg=-zstack-size=8388608");
    }

    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ui_dir = manifest_dir.join("../mapperdx-app/ui");
    emit_rerun_recursive(&ui_dir);

    let base_registry = nsh_base::registry_of([
        nsh_base::parts::core as nsh_base::parts::Part,
        nsh_base::parts::menu,
        nsh_base::parts::editor,
        nsh_base::parts::resizable,
    ]);
    let ui_sets: Vec<SetDescription> = vec![(&base_registry).into()];

    let bundled = bundle(&BundleOptions {
        entry: ui_dir.join("App.tsx"),
        minify: true,
        split: false,
        ui_sets,
        ..Default::default()
    })
    .unwrap_or_else(|e| panic!("Web 编辑器 TSX 打包失败:\n{}", e.plain));

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out_dir.join("app.js"), bundled.code.as_bytes())
        .unwrap_or_else(|e| panic!("写出 app.js 失败: {e}"));
}
