//! `mapperdx-player`：通用多功能、多场景、跨平台、极致性能 maimaiDX 谱面播放器。
//!
//! 分层设计（零重复实现）：
//! 1. `PreparedChart` + `evaluate_scene()`：纯逻辑帧求值（微秒级），输出后端无关的 `FrameScene`
//!    - 支持自动播放预览模式与外部实时判定状态（`GameplayState`，便于类 AstroDX 游戏直接嵌入）
//! 2. `WgpuChartRenderer`：单次实例化解析 SDF `wgpu` 渲染器 + Alpha 画面滤镜后处理，可直接嵌入
//!    `nsh-gpu::GpuRenderer`、任意 `wgpu` 窗口或无头离屏纹理
//! 3. `CpuChartRenderer`：消费完全相同 `FrameScene` 的纯 Rust 软件光栅器，供无 GPU 环境回退使用
//! 4. `SkinPalette` / `SkinPackInfo`：内置 DX/SD 原创高辨识度配色，并兼容外部皮肤目录探测

pub mod config;
pub mod cpu_renderer;
pub mod scene;
pub mod skin;
pub mod wgpu_renderer;

pub use config::{CenterDisplayMode, JudgeLineStyle, PlayerConfig, SkinPreset};
pub use cpu_renderer::CpuChartRenderer;
pub use scene::{
    ActiveSubtitle, DrawPrimitive, FrameScene, GameplayState, HudSnapshot, PostEffectState,
    PreparedChart, PrimKind, evaluate_scene,
};
pub use skin::{SkinPackInfo, SkinPalette, discover_skin_packs};
pub use wgpu_renderer::{OffscreenGpuTarget, WgpuChartRenderer};
