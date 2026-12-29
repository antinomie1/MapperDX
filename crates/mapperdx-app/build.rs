//! 构建期将 `ui/App.tsx` 打包并预编译为 QuickJS 字节码，嵌入最终二进制实现极速启动。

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
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ui_dir = manifest_dir.join("ui");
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
        ui_sets: ui_sets.clone(),
        ..Default::default()
    })
    .unwrap_or_else(|e| panic!("TSX 打包失败:\n{}", e.plain));

    let bytecode = nsh_js::compile_bytecode_with(&bundled.code, true, &ui_sets)
        .unwrap_or_else(|e| panic!("QuickJS 字节码编译失败: {e}"));

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out_dir.join("app.qjs"), &bytecode)
        .unwrap_or_else(|e| panic!("写出 app.qjs 失败: {e}"));
}
