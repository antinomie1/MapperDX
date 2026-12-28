//! maimaiDX 官机级精确音符落键时序与非线性动画曲线（严格对齐 120 FPS 官机标定）。

/// 归一化判定圈半径为 `1.0`（对应官机逻辑 `kLogicalDistanceEdge = 240.0`）。
/// 外圈音符出生环半径：`122.5 / 480.0 = 0.25520833`。
pub const SPAWN_RADIUS: f64 = 122.5 / 480.0;

/// Touch 汇聚非线性曲线常量（严格对标官机 / MiaCode `PreviewSceneConstants.h`）。
const TOUCH_PREFAB_START: f64 = 0.626;
const TOUCH_PREFAB_END: f64 = 0.226;
const TOUCH_PREFAB_MAX_CLOSE: f64 = TOUCH_PREFAB_START - TOUCH_PREFAB_END;
const TOUCH_CLOSE_RESIDUAL_BIAS: f64 = 0.42;
const TOUCH_CLOSE_EXPONENT: f64 = 3.2;
const TOUCH_CLOSE_PROGRESS_BIAS: f64 = 4.05;
pub const TOUCH_START_END_RATIO: f64 = TOUCH_PREFAB_START / TOUCH_PREFAB_END;

/// 外圈音符（Tap / Hold / Star）二段式进场时序参数。
#[derive(Debug, Clone, Copy)]
pub struct TapTiming {
    pub spawn_sec: f64,
    pub fly_sec: f64,
    pub lifecycle_sec: f64,
    /// `+1.0` 正常由内向外，`-1.0` 负 HS 由外向内反流
    pub direction_sign: f64,
}

impl TapTiming {
    /// 官机 120 FPS 统一流速标定：`T = (1 + 240 / |v|) / 120`，总生命周期 `2T`。
    pub fn for_effective_speed(effective_speed: f64) -> Self {
        let safe = effective_speed.abs().max(0.25);
        let frames = 1.0 + 240.0 / safe;
        let half = frames / 120.0;
        Self {
            spawn_sec: half,
            fly_sec: half,
            lifecycle_sec: half * 2.0,
            direction_sign: if effective_speed < 0.0 { -1.0 } else { 1.0 },
        }
    }
}

/// 单个外圈音符在 `delta_sec = current_time - hit_time` 时刻的落键位置与缩放。
#[derive(Debug, Clone, Copy)]
pub struct TapApproach {
    /// 距圆心归一化半径（`SPAWN_RADIUS ..= 1.0`）
    pub radius: f64,
    /// 精灵缩放（`0.0 ..= 1.0`；`<= 0.0` 表示尚未进入生命周期）
    pub scale: f32,
}

/// 精确计算外圈音符二段式落键：
/// - Phase 1 (`-2T < delta < -T`): 固定停在 `spawn_r` 处由 `0.0 -> 1.0` 线性放大，不移动；
/// - Phase 2 (`-T <= delta < 0`): 保持满尺寸 `1.0`，匀速沿径向飞往 `dest_r`；
/// - `delta >= 0`: 停在 `dest_r`（供 Hold 头部锁定在判定圈）。
pub fn sample_tap_approach(
    delta_sec: f64,
    timing: TapTiming,
    spawn_r: f64,
    dest_r: f64,
) -> TapApproach {
    let reverse = timing.direction_sign < 0.0;
    let outer_spawn = 2.0 * dest_r - spawn_r;
    let start_r = if reverse { outer_spawn } else { spawn_r };

    if timing.lifecycle_sec <= 1e-6 || delta_sec <= -timing.lifecycle_sec {
        return TapApproach {
            radius: start_r,
            scale: 0.0,
        };
    }

    if delta_sec < -timing.fly_sec {
        let p = ((delta_sec + timing.lifecycle_sec) / timing.spawn_sec.max(1e-4)).clamp(0.0, 1.0);
        return TapApproach {
            radius: start_r,
            scale: p as f32,
        };
    }

    if delta_sec < 0.0 {
        let fly_p = ((delta_sec + timing.fly_sec) / timing.fly_sec.max(1e-4)).clamp(0.0, 1.0);
        let radius = start_r + (dest_r - start_r) * fly_p;
        return TapApproach { radius, scale: 1.0 };
    }

    TapApproach {
        radius: dest_r,
        scale: 1.0,
    }
}

/// 内屏 Touch / TouchHold 进场时序（总时长 `2T`：前 1/5 淡入，后 4/5 指数聚合）。
#[derive(Debug, Clone, Copy)]
pub struct TouchTiming {
    pub duration_sec: f64,
    pub show_sec: f64,
    pub close_sec: f64,
}

impl TouchTiming {
    pub fn for_effective_speed(effective_speed: f64) -> Self {
        let tap = TapTiming::for_effective_speed(effective_speed.abs());
        let dur = tap.lifecycle_sec;
        let show = dur / 5.0;
        Self {
            duration_sec: dur,
            show_sec: show,
            close_sec: dur - show,
        }
    }

    /// 命中前淡入不透明度（`delta = current - hit`）。
    pub fn pre_hit_alpha(self, delta_sec: f64) -> f32 {
        if delta_sec >= 0.0 {
            return 1.0;
        }
        let elapsed = (delta_sec + self.duration_sec).clamp(0.0, self.duration_sec);
        (elapsed / self.show_sec.max(0.001)).clamp(0.0, 1.0) as f32
    }

    /// 命中前四瓣中心偏移量（完全复刻官机指数聚合加速度曲线）。
    pub fn petal_offset(self, delta_sec: f64, closed_offset: f64) -> f32 {
        if delta_sec >= 0.0 {
            return closed_offset as f32;
        }
        let start_offset = closed_offset * TOUCH_START_END_RATIO;
        let range = (start_offset - closed_offset).max(0.0);
        let elapsed = (delta_sec + self.duration_sec).clamp(0.0, self.duration_sec);
        if elapsed <= self.show_sec {
            return start_offset as f32;
        }
        let p = ((elapsed - self.show_sec) / self.close_sec.max(0.001)).clamp(0.0, 1.0);
        let residual = (TOUCH_CLOSE_RESIDUAL_BIAS
            - (TOUCH_CLOSE_EXPONENT * p - TOUCH_CLOSE_PROGRESS_BIAS).exp())
        .clamp(0.0, TOUCH_PREFAB_MAX_CLOSE);
        let closed_amt = range * (1.0 - residual / TOUCH_PREFAB_MAX_CLOSE);
        (start_offset - closed_amt) as f32
    }
}

/// Slide 轨道预显与亮起时序。
#[derive(Debug, Clone, Copy)]
pub struct SlideTrackTiming {
    pub appear_lead_in_sec: f64,
    pub full_bright_lead_in_sec: f64,
}

impl SlideTrackTiming {
    pub fn for_effective_speed(effective_speed: f64) -> Self {
        let safe = effective_speed.abs().max(0.25);
        let frames = 1.0 + 240.0 / safe;
        Self {
            appear_lead_in_sec: (frames + 2.0) / 120.0,
            full_bright_lead_in_sec: 10.0 / 120.0,
        }
    }

    /// 轨道启动前的不透明度渐亮曲线（`< 0` 表示尚未出现）。
    pub fn pre_trace_opacity(self, head_sec: f64, now_sec: f64) -> f32 {
        let start_t = head_sec - self.appear_lead_in_sec;
        if now_sec < start_t {
            return -1.0;
        }
        let full_t = head_sec - self.full_bright_lead_in_sec;
        if now_sec >= full_t {
            return 1.0;
        }
        let span = (full_t - start_t).max(0.02);
        let t = ((now_sec - start_t) / span).clamp(0.0, 1.0) as f32;
        0.15 + 0.85 * t
    }
}

/// 分段线性关键帧插值。
pub fn sample_linear_curve(keys: &[(f32, f32)], t: f32) -> f32 {
    if keys.is_empty() {
        return 0.0;
    }
    if t <= keys[0].0 {
        return keys[0].1;
    }
    for w in keys.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if t <= t1 {
            let span = (t1 - t0).max(1e-5);
            return v0 + (v1 - v0) * ((t - t0) / span);
        }
    }
    keys[keys.len() - 1].1
}
