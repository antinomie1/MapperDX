//! `mapperdx-player`：通用多功能、多场景、跨平台、极致性能 maimaiDX 谱面播放器。
//!
//! 全部盘面与音符均基于真实皮肤 PNG 图集渲染（支持 DX / SD 与任意外部皮肤目录），零代码硬画假音符。

pub mod config;
pub mod cpu_renderer;
pub mod effects;
pub mod scene;
pub mod skin;
pub mod timing;
pub mod wgpu_renderer;

pub use config::{CenterDisplayMode, JudgeLineStyle, PlayerConfig, SkinPreset};
pub use cpu_renderer::CpuChartRenderer;
pub use scene::{
    ActiveSubtitle, FrameScene, GameplayState, HudSnapshot, PostEffectState, PreparedChart,
    SpriteDraw, evaluate_scene,
};
pub use skin::{
    BackgroundImage, SkinAtlas, SkinPackInfo, SpriteId, default_skin_root, discover_skin_packs,
    load_rgba_image,
};
pub use wgpu_renderer::{OffscreenGpuTarget, WgpuChartRenderer};
