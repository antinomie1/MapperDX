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

/// 中央 HUD 数据展示模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CenterDisplayMode {
    Off,
    Combo,
    Achievement,
    DxScore,
}

/// 播放器渲染与外观参数（可直接持久化进设置文件）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerConfig {
    /// 外圈音符流速（1.0 ..= 11.0，默认 6.5）
    pub note_speed: f64,
    /// Touch 触控音符流速（1.0 ..= 11.0，默认 6.5）
    pub touch_speed: f64,
    /// 音符整体缩放（0.6 ..= 1.5，默认 1.0）
    pub note_scale: f32,
    /// 背景暗度（0.0 = 透明，1.0 = 纯黑，默认 0.72）
    pub background_dim: f32,
    /// 内置皮肤预设（DX / SD）
    pub skin_preset: SkinPreset,
    /// 可选外部皮肤目录（兼容 `tap.png`/`hold.png`/`star.png` 目录结构）
    pub custom_skin_dir: Option<PathBuf>,
    /// 判定圈样式
    pub judge_line_style: JudgeLineStyle,
    /// 是否显示 Each 同步引导弧
    pub show_guide_arcs: bool,
    /// 是否显示 33 触控区参考网格
    pub show_touch_grid: bool,
    /// 是否叠加无理分析触控区高亮
    pub show_muri_overlay: bool,
    /// 是否显示中央 HUD（连击/达成率）
    pub center_display: CenterDisplayMode,
    /// 是否按旧版星星层级（后出现者在上，默认关闭即先出现者在上）
    pub legacy_star_order: bool,
    /// 是否渲染 Alpha 扩展视觉特效与滤镜
    pub enable_alpha_effects: bool,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            note_speed: 6.5,
            touch_speed: 6.5,
            note_scale: 1.0,
            background_dim: 0.72,
            skin_preset: SkinPreset::Dx,
            custom_skin_dir: None,
            judge_line_style: JudgeLineStyle::Default,
            show_guide_arcs: true,
            show_touch_grid: false,
            show_muri_overlay: false,
            center_display: CenterDisplayMode::Combo,
            legacy_star_order: false,
            enable_alpha_effects: true,
        }
    }
}

impl PlayerConfig {
    /// 根据 maimai 流速换算外圈音符从出现到抵达判定线的提前时间（秒）。
    #[inline]
    pub fn ring_approach_sec(&self) -> f64 {
        let spd = self.note_speed.clamp(1.0, 12.0);
        // 经验对齐 maimaiDX：6.0 速约 0.60s，7.5 速约 0.46s，9.0 速约 0.37s
        (3.6 / spd).clamp(0.18, 2.4)
    }

    /// Touch 音符出现提前量（秒）。
    #[inline]
    pub fn touch_approach_sec(&self) -> f64 {
        let spd = self.touch_speed.clamp(1.0, 12.0);
        (3.8 / spd).clamp(0.20, 2.5)
    }
}
