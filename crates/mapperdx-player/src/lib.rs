//! `mapperdx-player`：通用多功能、多场景、跨平台、极致性能 maimaiDX 谱面播放器。
//!
//! 22 层高精度谱面渲染管线：
//! - 全部盘面、音符、NoteGuide、街机判定光效与烟花均基于真实 PNG 与 GPU Shader
//! - 内置 8 重旋转对称街机精确 Slide/Wifi 几何表 + Alpha 扩展轨迹/SlideCode 解析几何
//! - 完整支持 Alpha 29 滤镜、镜头变换（MOVE/ROTATE/FLIP/ZOOM）、33 区 Voronoi 噪域、借用轨迹载体、自定义贴图与多行字幕
//! - 内置 XiaolaiMono 三层矢量描边阴影中央 HUD（默认关闭，位于花火与外圈之下）

pub mod alpha_filter;
pub mod alpha_glass;
pub mod alpha_noise;
pub mod alpha_visual;
pub mod center_hud;
pub mod config;
pub mod cpu_renderer;
pub mod effects;
pub mod scene;
pub mod skin;
pub mod slide_geom;
pub mod standard_firework;
pub mod timing;
pub mod wgpu_renderer;

pub use alpha_filter::{ActiveCaption, AlphaDisplayState, AlphaFilterFrame, AlphaFilterTimeline};
pub use alpha_noise::{AlphaNoiseFrame, NoiseVertex};
pub use alpha_visual::{AlphaScene, AlphaVisual};
pub use center_hud::register_hud_font_bytes;
pub use config::{CenterDisplayMode, FireworkStyle, JudgeLineStyle, PlayerConfig, SkinPreset};
pub use cpu_renderer::CpuChartRenderer;
pub use scene::{
    FrameScene, GameplayState, HudSnapshot, PreparedChart, SpriteDraw, SpriteEffect, evaluate_scene,
};
pub use skin::{
    BackgroundImage, SkinAtlas, SpriteId, decode_rgba_image, load_rgba_image, save_rgba_png,
};
#[cfg(not(target_arch = "wasm32"))]
pub use wgpu_renderer::OffscreenGpuTarget;
pub use wgpu_renderer::WgpuChartRenderer;
