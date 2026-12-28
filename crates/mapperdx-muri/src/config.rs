//! 无理分析核心参数配置（180 TPS 判定精度，默认阈值对标 MaiMuriDX / MiaCode）。

use serde::{Deserialize, Serialize};

/// 判定逻辑基础时钟：180 TPS（每 60fps 帧 3 ticks）。
pub const JUDGE_TPS: f64 = 180.0;

/// 可配置的无理分析选项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuriConfig {
    /// 静态撞尾无理最大容差（毫秒，默认 200ms）
    pub static_tap_on_slide_ms: f64,
    /// 撞尾无理严重/警告分界线（毫秒，默认 150ms）
    pub tap_on_slide_warning_ms: f64,
    /// 外键无理（滑星启动与外键冲突）提前判定窗口（毫秒，默认 150ms）
    pub slide_head_tap_ms: f64,
    /// 叠键无理最大时间间隔（毫秒，默认 33.3ms ≈ 2 帧）
    pub overlap_threshold_ms: f64,
    /// 单手触点半径（基于 1080px 参考画布，默认 30px，范围 0..=60px）
    pub hand_radius_px: f64,
    /// 单手可同时覆盖的多点最大半径（1080px 参考画布，默认 180px）
    pub hand_cluster_max_px: f64,
    /// Wifi 滑星手部扇形半径（1080px 参考画布，默认 100px）
    pub hand_radius_wifi_px: f64,
    /// 音符结束后的松手延迟（秒，默认 1 帧 = 1/60s）
    pub release_delay_sec: f64,
    /// 星星入判提前量（秒，默认 5 帧 = 5/60s）
    pub slide_leading_sec: f64,
    /// Slide 正常判定前移与临界窗口（秒，默认 14 帧 ≈ 233ms）
    pub slide_critical_sec: f64,
    /// Wifi 滑星是否强制要求经过 C 区抬手判
    pub wifi_need_c: bool,
    /// 是否执行 180 TPS 动态内屏/多押检测
    pub enable_dynamic: bool,
}

impl Default for MuriConfig {
    fn default() -> Self {
        Self {
            static_tap_on_slide_ms: 200.0,
            tap_on_slide_warning_ms: 150.0,
            slide_head_tap_ms: 150.0,
            overlap_threshold_ms: 2.0 / 60.0 * 1000.0,
            hand_radius_px: 30.0,
            hand_cluster_max_px: 180.0,
            hand_radius_wifi_px: 100.0,
            release_delay_sec: 3.0 / JUDGE_TPS,
            slide_leading_sec: 15.0 / JUDGE_TPS,
            slide_critical_sec: 42.0 / JUDGE_TPS,
            wifi_need_c: false,
            enable_dynamic: true,
        }
    }
}

impl MuriConfig {
    /// 将 1080px 参考画布像素折算到归一化判定圈半径（R=1.0 对应 480px）尺度。
    #[inline]
    pub fn px_to_norm(px: f64) -> f64 {
        px / 480.0
    }

    pub fn hand_radius_norm(&self) -> f64 {
        Self::px_to_norm(self.hand_radius_px.clamp(0.0, 60.0))
    }

    pub fn hand_cluster_max_norm(&self) -> f64 {
        Self::px_to_norm(self.hand_cluster_max_px.max(60.0))
    }

    pub fn wifi_radius_norm(&self) -> f64 {
        Self::px_to_norm(self.hand_radius_wifi_px)
    }
}
