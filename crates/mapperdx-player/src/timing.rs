//! 120 FPS 精确音符下落与坐标数学模块。
//!
//! 逻辑坐标系约定：
//! - 逻辑画布：`540.0 × 540.0`，中心 `(270.0, 270.0)`，Y 轴向下
//! - 判定环半径：`LOGICAL_DISTANCE_EDGE = 240.0`（对应 1080 画布的 `480.0px`）
//! - 音符生成半径：`LOGICAL_DISTANCE_TAP = 61.25`（对应 1080 画布的 `122.5px`）
//! - 流速统一刻度：`T = 1 + 240 / |v|`（120 FPS 帧数）

use std::f32::consts::PI;

/// 逻辑画布尺寸（540.0 × 540.0）。
pub const LOGICAL_CANVAS_SIZE: f32 = 540.0;
pub const LOGICAL_CANVAS_CENTER: f32 = 270.0;
/// 音符初始生成半径（122.5 / 1080 * 540 = 61.25）。
pub const LOGICAL_DISTANCE_TAP: f32 = LOGICAL_CANVAS_SIZE * 122.5 / 1080.0;
/// 判定圈半径（480.0 / 1080 * 540 = 240.0）。
pub const LOGICAL_DISTANCE_EDGE: f32 = LOGICAL_CANVAS_SIZE * 480.0 / 1080.0;

/// 皮肤缩放常数（540 逻辑画布下 1080 素材的缩放倍率 0.5）。
pub const SKIN_ASSET_SCALE: f32 = 0.5;
pub const SLIDE_TRACK_SCALE: f32 = 0.5;
pub const TOUCH_ASSET_SCALE: f32 = 0.5;
pub const STAR_ASSET_SCALE: f32 = 90.0 / 126.0;
pub const SLIDE_SPAWN_STAR_RELATIVE_SCALE: f32 = 1.08;

/// Hold 宽度与帽切片常数。
pub const HOLD_TARGET_WIDTH: f32 = (122.0 * 0.5) * (60.0 / 61.0) + 0.5;
pub const HOLD_CAP_RATIO_NUM: f32 = 71.0;
pub const HOLD_CAP_RATIO_DEN: f32 = 200.0;

/// NoteGuide 源半径（540×540 缩放后的源像素半径）。
pub const NOTE_GUIDE_SOURCE_RADIUS: f32 = 240.75;
pub const EACH_LINE_SOURCE_RADII: [f32; 4] = [240.02, 239.89, 239.65, 239.92];

/// Touch 传感器环半径（540 逻辑画布）。
pub const TOUCH_PAD_DIST_A: f32 = LOGICAL_CANVAS_SIZE * 400.0 / 1080.0; // 200.0
pub const TOUCH_PAD_DIST_B: f32 = TOUCH_PAD_DIST_A * 2.2 / 4.0;         // 110.0
pub const TOUCH_PAD_DIST_D: f32 = TOUCH_PAD_DIST_A * 4.1 / 4.0;         // 205.0
pub const TOUCH_PAD_DIST_E: f32 = TOUCH_PAD_DIST_A * 3.1 / 4.0;         // 155.0

/// Alpha 模式 Touch 传感器环半径（A=4.1, B=2.3, D=4.1, E=3.0）。
pub const ALPHA_TOUCH_PAD_DIST_A: f32 = LOGICAL_DISTANCE_EDGE * 4.1 / 4.8; // 205.0
pub const ALPHA_TOUCH_PAD_DIST_B: f32 = LOGICAL_DISTANCE_EDGE * 2.3 / 4.8; // 115.0
pub const ALPHA_TOUCH_PAD_DIST_D: f32 = LOGICAL_DISTANCE_EDGE * 4.1 / 4.8; // 205.0
pub const ALPHA_TOUCH_PAD_DIST_E: f32 = LOGICAL_DISTANCE_EDGE * 3.0 / 4.8; // 150.0

/// Slide 箭头擦除收缩动画时长（秒）。
pub const SLIDE_SHRINK_DURATION_SEC: f64 = 0.15;

/// Touch 闭合偏移（540 逻辑画布）。
pub const TOUCH_PREFAB_START_END_RATIO: f32 = 0.626 / 0.226;
pub const TOUCH_CLOSED_OFFSET: f32 = 12.0;
pub const TOUCH_START_OFFSET: f32 = TOUCH_CLOSED_OFFSET * TOUCH_PREFAB_START_END_RATIO;
pub const TOUCH_HOLD_CLOSED_OFFSET: f32 = 8.0;
pub const TOUCH_HOLD_START_OFFSET: f32 = TOUCH_HOLD_CLOSED_OFFSET * TOUCH_PREFAB_START_END_RATIO;

/// 180 TPS 判定时间基准。
pub const JUDGE_TPS: f64 = 180.0;
/// 120 FPS 下落时间基准。
pub const TIMING_FPS: f64 = 120.0;

/// 单键 / Hold / Slide Head 下落时间参数。
#[derive(Debug, Clone, Copy)]
pub struct TapTiming {
    pub spawn_sec: f64,
    pub fly_sec: f64,
    pub lifecycle_sec: f64,
    pub units_per_sec: f64,
    pub direction_sign: f64,
}

/// Slide / Wifi 轨道显影时间参数。
#[derive(Debug, Clone, Copy)]
pub struct SlideTrackTiming {
    pub appear_lead_in_sec: f64,
    pub full_bright_lead_in_sec: f64,
}

/// Touch / TouchHold 闭合时间参数。
#[derive(Debug, Clone, Copy)]
pub struct TouchTiming {
    pub duration_sec: f64,
    pub show_sec: f64,
    pub close_sec: f64,
}

/// 采样到的音符位置（逻辑半径 `0..240` 与缩放 `0..1`）。
#[derive(Debug, Clone, Copy)]
pub struct TapApproachSample {
    pub distance: f32,
    pub scale: f32,
}

/// 统一 `TapTiming`：`T = 1 + 240 / |v|`（120 FPS 帧数）。
#[inline]
pub fn tap_timing(effective_flow_speed: f64) -> TapTiming {
    let safe_speed = effective_flow_speed.abs().max(0.0001);
    let t_frames = 1.0 + 240.0 / safe_speed;
    let spawn_sec = t_frames / TIMING_FPS;
    let fly_sec = spawn_sec;
    let lifecycle_sec = spawn_sec * 2.0;
    let units_per_sec =
        ((LOGICAL_DISTANCE_EDGE - LOGICAL_DISTANCE_TAP) as f64) / fly_sec.max(0.0001);
    TapTiming {
        spawn_sec,
        fly_sec,
        lifecycle_sec,
        units_per_sec,
        direction_sign: if effective_flow_speed < 0.0 { -1.0 } else { 1.0 },
    }
}

/// `SlideTrackTiming`：`appear = (T + 2)/120`，`fullBright = 6/120 = 0.05s`。
#[inline]
pub fn slide_track_timing(effective_flow_speed: f64) -> SlideTrackTiming {
    let safe_speed = effective_flow_speed.abs().max(0.0001);
    let t_frames = 1.0 + 240.0 / safe_speed;
    SlideTrackTiming {
        appear_lead_in_sec: (t_frames + 2.0) / TIMING_FPS,
        full_bright_lead_in_sec: 6.0 / TIMING_FPS,
    }
}

/// `TouchTiming`：`duration = lifecycle_sec`，前 1/5 淡入，后 4/5 指数闭合。
#[inline]
pub fn touch_timing(effective_flow_speed: f64) -> TouchTiming {
    let tap = tap_timing(effective_flow_speed.abs());
    let duration_sec = tap.lifecycle_sec;
    let show_sec = duration_sec / 5.0;
    TouchTiming {
        duration_sec,
        show_sec,
        close_sec: duration_sec - show_sec,
    }
}

/// 两阶段音符下落采样。
///
/// - Phase 1 (`-lifecycle < delta < -fly`)：静止于 `LOGICAL_DISTANCE_TAP (61.25)`，缩放 `0 -> 1`
/// - Phase 2 (`-fly <= delta < 0`)：保持 `scale = 1.0`，匀速从 `61.25` 飞向 `240.0`
/// - 负流速支持反向从外侧飞向判定环
#[inline]
pub fn sample_tap_approach(delta_sec: f64, timing: TapTiming) -> TapApproachSample {
    let reverse = timing.direction_sign < 0.0;
    let outer_spawn = 2.0 * LOGICAL_DISTANCE_EDGE - LOGICAL_DISTANCE_TAP;
    let spawn_dist = if reverse {
        outer_spawn
    } else {
        LOGICAL_DISTANCE_TAP
    };

    if timing.lifecycle_sec <= 0.0 || delta_sec <= -timing.lifecycle_sec {
        return TapApproachSample {
            distance: spawn_dist,
            scale: 0.0,
        };
    }

    if delta_sec < -timing.fly_sec {
        let scale = ((delta_sec + timing.lifecycle_sec) / timing.spawn_sec.max(0.001))
            .clamp(0.0, 1.0) as f32;
        return TapApproachSample {
            distance: spawn_dist,
            scale,
        };
    }

    if delta_sec < 0.0 {
        let dist = if reverse {
            (LOGICAL_DISTANCE_EDGE as f64 - delta_sec * timing.units_per_sec)
                .clamp(LOGICAL_DISTANCE_EDGE as f64, outer_spawn as f64) as f32
        } else {
            (LOGICAL_DISTANCE_TAP as f64 + (delta_sec + timing.fly_sec) * timing.units_per_sec)
                .clamp(LOGICAL_DISTANCE_TAP as f64, LOGICAL_DISTANCE_EDGE as f64) as f32
        };
        return TapApproachSample {
            distance: dist,
            scale: 1.0,
        };
    }

    TapApproachSample {
        distance: LOGICAL_DISTANCE_EDGE,
        scale: 1.0,
    }
}

/// Hold 尾部引导线采样（支持负流速外侧反向飞入）。
#[inline]
pub fn sample_hold_tail_guide_approach(delta_end_sec: f64, timing: TapTiming) -> TapApproachSample {
    let reverse = timing.direction_sign < 0.0;
    let outer_spawn = 2.0 * LOGICAL_DISTANCE_EDGE - LOGICAL_DISTANCE_TAP;
    let spawn_dist = if reverse {
        outer_spawn
    } else {
        LOGICAL_DISTANCE_TAP
    };
    if timing.fly_sec <= 0.0 || delta_end_sec < -timing.fly_sec {
        return TapApproachSample {
            distance: spawn_dist,
            scale: 0.0,
        };
    }
    if delta_end_sec < 0.0 {
        let dist = if reverse {
            (LOGICAL_DISTANCE_EDGE as f64 - delta_end_sec * timing.units_per_sec)
                .clamp(LOGICAL_DISTANCE_EDGE as f64, outer_spawn as f64) as f32
        } else {
            (LOGICAL_DISTANCE_TAP as f64
                + (delta_end_sec + timing.fly_sec) * timing.units_per_sec)
                .clamp(LOGICAL_DISTANCE_TAP as f64, LOGICAL_DISTANCE_EDGE as f64) as f32
        };
        return TapApproachSample {
            distance: dist,
            scale: 1.0,
        };
    }
    TapApproachSample {
        distance: LOGICAL_DISTANCE_EDGE,
        scale: 1.0,
    }
}

/// Slide 轨道进入透明度采样。
#[inline]
pub fn sample_slide_track_pre_trace_opacity(
    marker_sec: f64,
    playhead_sec: f64,
    timing: SlideTrackTiming,
) -> f32 {
    let start_sec = marker_sec - timing.appear_lead_in_sec;
    if playhead_sec < start_sec {
        return -1.0;
    }
    let bright_start = marker_sec - timing.full_bright_lead_in_sec;
    if playhead_sec >= bright_start {
        return 1.0;
    }
    ((playhead_sec - start_sec) / (bright_start - start_sec).max(1e-5)).clamp(0.0, 1.0) as f32
}

/// Touch 命中前淡入（`touchPreHitAlpha`）。
#[inline]
pub fn touch_pre_hit_alpha(delta_sec: f64, timing: TouchTiming) -> f32 {
    if delta_sec >= 0.0 {
        return 1.0;
    }
    let elapsed = (delta_sec + timing.duration_sec).clamp(0.0, timing.duration_sec);
    (elapsed / timing.show_sec.max(0.001)).clamp(0.0, 1.0) as f32
}

/// Touch / TouchHold 指数闭合逻辑偏移（`touchLogicalOffsetForDelta`）。
#[inline]
pub fn touch_logical_offset(
    delta_sec: f64,
    start_offset: f32,
    end_offset: f32,
    timing: TouchTiming,
) -> f32 {
    if delta_sec >= 0.0 {
        return end_offset;
    }
    let elapsed = (delta_sec + timing.duration_sec).clamp(0.0, timing.duration_sec);
    if elapsed <= timing.show_sec {
        return start_offset;
    }
    let progress = ((elapsed - timing.show_sec) / timing.close_sec.max(0.001)).clamp(0.0, 1.0);
    let max_close = 0.626 - 0.226; // 0.400
    let residual = (0.42 - (3.2 * progress - 4.05).exp()).clamp(0.0, max_close);
    let close_frac = (1.0 - residual / max_close) as f32;
    start_offset - (start_offset - end_offset).max(0.0) * close_frac
}

/// 判定/Break 闪光正弦波。
#[inline]
pub fn animated_sprite_wave(playhead_sec: f64) -> f32 {
    // kMaterialAnimationPhaseScale = ((1/20) / 0.0008) * 0.2 = 12.5
    (playhead_sec * 12.5).sin() as f32
}

/// Slide Head 星星旋转角速度（度/秒）。
#[inline]
pub fn slide_head_rotate_speed_deg_per_sec(native_track_len: f64, total_duration_sec: f64) -> f64 {
    let slide_img_count = native_track_len - 1.0;
    if slide_img_count <= 0.0 || total_duration_sec <= 0.0 {
        return -180.0 / total_duration_sec.max(0.15);
    }
    let frames_at_ref = 5.20 + 194.36 / slide_img_count;
    let speed = (72.0 * TIMING_FPS * 0.5 / (frames_at_ref * total_duration_sec)).min(1080.0);
    -speed
}

/// 键位 1..=8 的顺时针旋转角度（度）。
/// lane 1 => +22.5°, lane 2 => +67.5°, ..., lane 8 => +337.5° (-22.5°)。
#[inline]
pub fn lane_rotation_degrees(lane: u8) -> f32 {
    let idx = wrapped_lane(lane as i32) as f32;
    -22.5 + idx * 45.0
}

/// 含 Alpha D 区偏移（`-22.5°`）的键位顺时针旋转角度（度）。
#[inline]
pub fn lane_rotation_degrees_ex(lane: u8, d_zone: bool) -> f32 {
    lane_rotation_degrees(lane) - if d_zone { 22.5 } else { 0.0 }
}

#[inline]
pub fn lane_rotation_degrees_for_index(lane_index: f32) -> f32 {
    -22.5 + lane_index * 45.0
}

/// 键位 1..=8 的屏幕单位向量（屏幕 Y 向下，lane 1 在 -67.5°）。
#[inline]
pub fn lane_unit_vector(lane: u8) -> (f32, f32) {
    lane_unit_vector_ex(lane, false)
}

/// 含 Alpha D 区偏移（`-22.5°`，lane 1d 在 12 点钟 `-90°`）的屏幕单位向量。
#[inline]
pub fn lane_unit_vector_ex(lane: u8, d_zone: bool) -> (f32, f32) {
    let base = if d_zone { -90.0 } else { -67.5 };
    let deg = base + (wrapped_lane(lane as i32) - 1) as f32 * 45.0;
    let rad = deg.to_radians();
    (rad.cos(), rad.sin())
}

/// Touch 显示中心坐标（相对盘面中心 `(0, 0)`，支持 Alpha `~[radius]` 极径覆写）。
#[inline]
pub fn display_touch_offset(
    ring: char,
    index: u8,
    touch_radius: Option<f64>,
    alpha_layout: bool,
) -> (f32, f32) {
    let (lx, ly) = touch_pad_logical_point_for_mode(ring, index, alpha_layout);
    let ox = lx - LOGICAL_CANVAS_CENTER;
    let oy = ly - LOGICAL_CANVAS_CENTER;
    if let Some(r) = touch_radius {
        let len = ox.hypot(oy);
        if len > 1e-4 {
            let target = (r as f32) * 50.0;
            return (ox * (target / len), oy * (target / len));
        }
    }
    (ox, oy)
}

/// 规范化键位到 `1..=8`。
#[inline]
pub fn wrapped_lane(lane: i32) -> u8 {
    (((lane - 1).rem_euclid(8)) + 1) as u8
}

/// Touch 传感器逻辑坐标（相对画布左上角 `[0, 540]`，Y 向下）。
#[inline]
pub fn touch_pad_logical_point(ring: char, index: u8) -> (f32, f32) {
    touch_pad_logical_point_for_mode(ring, index, false)
}

/// Touch 传感器逻辑坐标，支持切换标准布局与 Alpha 布局。
#[inline]
pub fn touch_pad_logical_point_for_mode(ring: char, index: u8, alpha_layout: bool) -> (f32, f32) {
    let r = ring.to_ascii_uppercase();
    if r == 'C' {
        return (LOGICAL_CANVAS_CENTER, LOGICAL_CANVAS_CENTER);
    }
    let lane = wrapped_lane(index as i32);
    let (da, db, dd, de) = if alpha_layout {
        (
            ALPHA_TOUCH_PAD_DIST_A,
            ALPHA_TOUCH_PAD_DIST_B,
            ALPHA_TOUCH_PAD_DIST_D,
            ALPHA_TOUCH_PAD_DIST_E,
        )
    } else {
        (
            TOUCH_PAD_DIST_A,
            TOUCH_PAD_DIST_B,
            TOUCH_PAD_DIST_D,
            TOUCH_PAD_DIST_E,
        )
    };
    let (dist, deg) = match r {
        'A' => (da, -67.5 + (lane - 1) as f32 * 45.0),
        'B' => (db, -67.5 + (lane - 1) as f32 * 45.0),
        'D' => (dd, -90.0 + (lane - 1) as f32 * 45.0),
        'E' => (de, -90.0 + (lane - 1) as f32 * 45.0),
        _ => return (LOGICAL_CANVAS_CENTER, LOGICAL_CANVAS_CENTER),
    };
    let rad = deg.to_radians();
    (
        LOGICAL_CANVAS_CENTER + rad.cos() * dist,
        LOGICAL_CANVAS_CENTER + rad.sin() * dist,
    )
}

/// 绕原点顺时针旋转二维向量（屏幕 Y 向下，`deg` 为顺时针角度）。
#[inline]
pub fn rotate_vec_deg(x: f32, y: f32, deg: f32) -> (f32, f32) {
    let rad = deg * (PI / 180.0);
    let (s, c) = rad.sin_cos();
    (x * c - y * s, x * s + y * c)
}
