//! 通用谱面播放器配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// 内置皮肤预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinPreset {
    Dx,
    Sd,
}

/// 判定圈样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JudgeLineStyle {
    Default,
    SensorArea,
    Magical,
    Hidden,
}

/// 烟花样式（Standard = 官机标准烟花；Modern = 现代彩球烟花）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FireworkStyle {
    Standard,
    Modern,
}

fn default_firework_style() -> FireworkStyle {
    FireworkStyle::Standard
}

/// 中央 HUD 数据展示模式。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CenterDisplayMode {
    #[default]
    Off,
    Combo,
    Achievement,
    DxScore,
}

fn default_true() -> bool {
    true
}

fn default_layout_scale() -> f32 {
    0.95
}

fn default_bg_brightness_inner() -> f32 {
    0.20
}

fn default_bg_brightness_outer() -> f32 {
    0.50
}

/// 播放器渲染与外观参数（可直接持久化进设置文件，字段向后兼容旧配置）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerConfig {
    /// 外圈音符流速（1.0 ..= 10.0，默认 7.5）
    pub note_speed: f64,
    /// Touch 触控音符流速（1.0 ..= 10.0，默认 7.5）
    pub touch_speed: f64,
    /// 音符整体缩放（0.6 ..= 1.5，默认 1.0）
    pub note_scale: f32,
    /// 盘面正方形占短边比例（0.5 ..= 1.0，默认 0.95）
    #[serde(default = "default_layout_scale")]
    pub layout_square_scale: f32,
    /// 背景暗度（保留旧字段兼容；无媒体时内圈固定纯黑）
    pub background_dim: f32,
    /// 有封面/PV 时圆盘内圈亮度（0.0..=1.0，默认 0.20）
    #[serde(default = "default_bg_brightness_inner")]
    pub background_brightness_inner: f32,
    /// 有封面/PV 时圆盘外圈亮度（0.0..=1.0，默认 0.50）
    #[serde(default = "default_bg_brightness_outer")]
    pub background_brightness_outer: f32,
    /// 内置皮肤预设（DX / SD）
    pub skin_preset: SkinPreset,
    /// 可选外部皮肤目录（兼容 `tap.png`/`hold.png`/`star.png` 目录结构）
    pub custom_skin_dir: Option<PathBuf>,
    /// 判定圈样式
    pub judge_line_style: JudgeLineStyle,
    /// 是否显示 NoteGuide 同心引导弧与 Each 连线
    pub show_guide_arcs: bool,
    /// 是否显示 33 触控区参考网格
    pub show_touch_grid: bool,
    /// 是否叠加无理分析触控区高亮（默认关闭）
    #[serde(default)]
    pub show_muri_overlay: bool,
    /// 是否显示单键判定字（CRITICAL PERFECT / BREAK，默认开启）
    #[serde(default = "default_true")]
    pub show_judge_text: bool,
    /// 是否显示 Slide / Wifi JUST 形状判定贴图（默认开启）
    #[serde(default = "default_true")]
    pub show_slide_judge: bool,
    /// 中央 HUD 显示模式（位于花火与外圈之下，默认关闭）
    #[serde(default)]
    pub center_display: CenterDisplayMode,
    /// Hanabi 烟花样式（官机标准 / Modern）
    #[serde(default = "default_firework_style")]
    pub firework_style: FireworkStyle,
    /// 是否按旧版星星层级（后出现者在上，默认关闭即先出现者在上）
    pub legacy_star_order: bool,
    /// 是否启用 150ms Slide 箭头擦除收缩动画（默认关闭）
    #[serde(default)]
    pub slide_shrink_animation: bool,
    /// 是否渲染 Alpha 扩展视觉特效与滤镜
    pub enable_alpha_effects: bool,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            note_speed: 7.5,
            touch_speed: 7.5,
            note_scale: 1.0,
            layout_square_scale: default_layout_scale(),
            background_dim: 0.80,
            background_brightness_inner: default_bg_brightness_inner(),
            background_brightness_outer: default_bg_brightness_outer(),
            skin_preset: SkinPreset::Dx,
            custom_skin_dir: None,
            judge_line_style: JudgeLineStyle::Default,
            show_guide_arcs: true,
            show_touch_grid: false,
            show_muri_overlay: false,
            show_judge_text: true,
            show_slide_judge: true,
            center_display: CenterDisplayMode::Off,
            firework_style: default_firework_style(),
            legacy_star_order: false,
            slide_shrink_animation: false,
            enable_alpha_effects: true,
        }
    }
}

impl PlayerConfig {
    /// 根据 120 FPS 统一流速公式换算外圈音符从出现到抵达判定线的总时长（秒）。
    #[inline]
    pub fn ring_approach_sec(&self) -> f64 {
        crate::timing::tap_timing(self.note_speed).lifecycle_sec
    }

    /// Touch 音符出现提前量（秒）。
    #[inline]
    pub fn touch_approach_sec(&self) -> f64 {
        crate::timing::touch_timing(self.touch_speed).duration_sec
    }
}
