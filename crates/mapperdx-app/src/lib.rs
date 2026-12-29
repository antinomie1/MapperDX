//! MapperDX 跨平台原生应用（Rust 后端服务 + 预编译 QuickJS TSX 界面 + 实时 GPU 谱面播放器）。

pub mod backend;
pub mod cli;
pub mod gpu_player;
pub mod highlighter;
pub mod settings;

use std::sync::Arc;

use nsh_core::element::Registry;
use nsh_gpu::GpuRegistry;
use parking_lot::Mutex;

use crate::gpu_player::{MapperDxGpuRenderer, PlayerRenderShared};
use crate::highlighter::register_simai_language;

/// 构建期由 `nsh-bundler` + `nsh-js` 编译生成的 TSX 界面 QuickJS 字节码。
pub const APP_BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app.qjs"));

/// 构造最小化 `nsh` UI 组件集合（仅注册实际使用的 4 个 `nsh/base` 分片 + `mapperdx/player` GPU 渲染器）。
pub fn build_ui_sets(render_shared: Arc<Mutex<PlayerRenderShared>>) -> Vec<Registry> {
    let base = nsh_base::registry_of([
        nsh_base::parts::core as nsh_base::parts::Part,
        nsh_base::parts::menu,
        nsh_base::parts::editor,
        nsh_base::parts::resizable,
    ]);

    let mut app = Registry::ui_set("mapperdx");
    app.setup(register_simai_language);
    app.gpu_renderer("mapperdx/player", move || {
        MapperDxGpuRenderer::new(Arc::clone(&render_shared))
    });

    vec![base, app]
}
