//! 判定特效、Touch 判定、Modern 花火参数、Slide-OK 形状与单键判定字模块。
//!
//! 包含以下视觉特效层：
//! - 判定特效层（Tap/Break 5 六边形集群 + Hold 5 粒子持续光环）
//! - Touch 判定层（Touch 金色光环 + 内外 2×8 交错星芒）
//! - Modern 花火层（花火曲线 + 32 颗星芒粒子 + 11 束高斯核心光束）
//! - 判定覆层（Slide-OK 形状与单键判定字）

use std::collections::HashMap;

use mapperdx_simai::{Note, NoteKind};

use crate::scene::{SpriteDraw, SpriteEffect};
use crate::skin::SpriteId;
use crate::slide_geom::{BakedSlideSegment, SlideJudgeKind};
use crate::timing::{
    JUDGE_TPS, LOGICAL_CANVAS_CENTER, LOGICAL_CANVAS_SIZE, LOGICAL_DISTANCE_EDGE, SKIN_ASSET_SCALE,
    TOUCH_ASSET_SCALE, display_touch_offset, lane_rotation_degrees_ex, lane_unit_vector,
    lane_unit_vector_ex, rotate_vec_deg, touch_pad_logical_point,
    touch_pad_logical_point_for_mode, wrapped_lane,
};

// ============================================================================
// 1. 曲线采样工具（关键帧表插值）
// ============================================================================

#[derive(Clone, Copy)]
struct Key1(f32, f32);

#[derive(Clone, Copy)]
struct HermiteKey(f32, f32, f32, f32);

#[derive(Clone, Copy)]
struct Key2(f32, f32, f32);

fn sample_key1(keys: &[Key1], t: f32) -> f32 {
    if keys.is_empty() {
        return 0.0;
    }
    if t <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys[keys.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for i in 1..keys.len() {
        let next = keys[i];
        if t > next.0 {
            continue;
        }
        let prev = keys[i - 1];
        let span = next.0 - prev.0;
        if span.abs() < 1e-6 {
            return next.1;
        }
        let u = (t - prev.0) / span;
        return prev.1 + (next.1 - prev.1) * u;
    }
    last.1
}

fn sample_hermite(keys: &[HermiteKey], t: f32) -> f32 {
    if keys.is_empty() {
        return 0.0;
    }
    if t <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys[keys.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for i in 1..keys.len() {
        let next = keys[i];
        if t > next.0 {
            continue;
        }
        let prev = keys[i - 1];
        let span = next.0 - prev.0;
        if span.abs() < 1e-6 {
            return next.1;
        }
        let u = (t - prev.0) / span;
        if !prev.3.is_finite() || !next.2.is_finite() {
            return prev.1 + (next.1 - prev.1) * u;
        }
        let u2 = u * u;
        let u3 = u2 * u;
        let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
        let h10 = u3 - 2.0 * u2 + u;
        let h01 = -2.0 * u3 + 3.0 * u2;
        let h11 = u3 - u2;
        return h00 * prev.1 + h10 * span * prev.3 + h01 * next.1 + h11 * span * next.2;
    }
    last.1
}

fn sample_key2(keys: &[Key2], t: f32) -> (f32, f32) {
    if keys.is_empty() {
        return (0.0, 0.0);
    }
    if t <= keys[0].0 {
        return (keys[0].1, keys[0].2);
    }
    let last = keys[keys.len() - 1];
    if t >= last.0 {
        return (last.1, last.2);
    }
    for i in 1..keys.len() {
        let next = keys[i];
        if t > next.0 {
            continue;
        }
        let prev = keys[i - 1];
        let span = next.0 - prev.0;
        if span.abs() < 1e-6 {
            return (next.1, next.2);
        }
        let u = (t - prev.0) / span;
        return (
            prev.1 + (next.1 - prev.1) * u,
            prev.2 + (next.2 - prev.2) * u,
        );
    }
    (last.1, last.2)
}

// ============================================================================
// 2. Layer 17: Tap / Break 六边形打击爆发 + Hold 5 粒子持续光环
// ============================================================================

pub const JUDGE_EFFECT_DURATION_SEC: f64 = 0.71666664;
const LANE_VISIBLE_START_SEC: f64 = 3.0 / 120.0;
const LANE_VISIBLE_END_SEC: f64 = 48.0 / 120.0;
const HOLD_SUSTAIN_START_OFFSET_SEC: f64 = 9.0 / 120.0;
const HOLD_SUSTAIN_END_OFFSET_SEC: f64 = 3.0 / 120.0;
const HOLD_SUSTAIN_LIFETIME_SEC: f32 = 0.6;
const JUDGE_EFFECT_EDGE_GLOW_SCALE: f32 = 1.012;
const JUDGE_EFFECT_EDGE_GLOW_ALPHA: f32 = 0.14;
const JUDGE_EFFECT_BREAK_ANGLE_OFFSET: f32 = 132.5;

const ROOT_SCALE_KEYS: [Key1; 13] = [
    Key1(0.0, 0.5),
    Key1(0.016666668, 0.50919664),
    Key1(0.033333335, 0.53476083),
    Key1(0.05, 0.57365394),
    Key1(0.06666667, 0.6228372),
    Key1(0.083333336, 0.67927206),
    Key1(0.1, 0.7399199),
    Key1(0.11666667, 0.80174196),
    Key1(0.13333334, 0.8616997),
    Key1(0.15, 0.91675436),
    Key1(0.16666667, 0.96386737),
    Key1(0.18333334, 1.0),
    Key1(0.45, 1.3),
];

const ALPHA_HERMITE_KEYS: [HermiteKey; 4] = [
    HermiteKey(0.0, 1.0, 0.0, 0.0),
    HermiteKey(0.23333333, 0.995328, -0.04485111, -0.044851113),
    HermiteKey(0.41666666, 8.059014e-08, 1.7378422e-06, f32::NEG_INFINITY),
    HermiteKey(0.5833333, 0.0, 0.0, 0.0),
];

const ROTATION_KEYS: [Key1; 3] = [Key1(0.0, 0.0), Key1(0.46666667, 180.0), Key1(0.71666664, 360.0)];

const HEX_POS_KEYS: [[Key2; 4]; 4] = [
    [
        Key2(0.0, 0.552, 0.5),
        Key2(0.25, 0.43683612, 0.39568493),
        Key2(0.56666666, 0.0, 0.0),
        Key2(0.56666666, 0.0, 0.0),
    ],
    [
        Key2(0.0, -0.431, -0.527),
        Key2(0.25, -0.31925926, -0.39037037),
        Key2(0.5, 0.0, 0.0),
        Key2(0.56666666, 0.0, 0.0),
    ],
    [
        Key2(0.0, 0.473, -0.468),
        Key2(0.25, 0.35037035, -0.34666663),
        Key2(0.5, 0.0, 0.0),
        Key2(0.56666666, 0.0, 0.0),
    ],
    [
        Key2(0.0, -0.502, 0.492),
        Key2(0.25, -0.3718518, 0.36444443),
        Key2(0.5, 0.0, 0.0),
        Key2(0.56666666, 0.0, 0.0),
    ],
];

const HEX_SCALE_KEYS: [[Key1; 2]; 4] = [
    [Key1(0.0, 0.4788), Key1(0.26666668, 0.6)],
    [Key1(0.0, 0.4788), Key1(0.26666668, 0.6)],
    [Key1(0.0, 0.4788), Key1(0.26666668, 0.8)],
    [Key1(0.0, 0.4788), Key1(0.26666668, 0.8)],
];

const PARENT_ROT_DIR: [f32; 4] = [1.0, 1.0, -1.0, -1.0];

const HOLD_SUSTAIN_SIZE_KEYS: [Key1; 3] = [
    Key1(0.0, 0.22448978),
    Key1(0.43861136, 0.8877539),
    Key1(0.99853516, 1.0),
];

const HOLD_SUSTAIN_ALPHA_KEYS: [Key1; 7] = [
    Key1(0.0, 0.007843138),
    Key1(0.09459098, 0.5411765),
    Key1(0.14285539, 0.9774867),
    Key1(0.501_930_3, 1.0),
    Key1(0.59652174, 0.30085242),
    Key1(0.666_025_8, 0.30980393),
    Key1(1.0, 0.0),
];

const HOLD_SUSTAIN_PHASES: [f32; 5] = [0.00, 0.18, 0.43, 0.67, 0.86];

fn approx_lane_judge_alpha(norm_t: f32) -> f32 {
    if norm_t <= 0.0 {
        return 1.0;
    }
    if norm_t >= 1.0 {
        return 0.0;
    }
    let delayed = (norm_t - 0.56).max(0.0);
    if delayed <= 0.0 {
        return 1.0;
    }
    (-(delayed / 0.252).powf(2.3)).exp()
}

#[derive(Clone, Copy)]
struct LaneTrigger {
    second: f64,
    cx: f32,
    cy: f32,
    facing_angle: f32,
    use_break: bool,
    visible_start: f64,
    visible_end: f64,
    use_approx_alpha: bool,
}

/// 发射 Layer 17（`judge_effect`）：Hold 5 粒子持续光环 + Tap/Break/HoldEnd/SlideHead 5 六边形集群爆发。
pub fn emit_judge_effects_layer(
    notes: &[Note],
    time_sec: f64,
    note_scale: f32,
    alpha_layout: bool,
    out: &mut Vec<SpriteDraw>,
) {
    let tap_base = 122.0 * SKIN_ASSET_SCALE * note_scale; // 61.0 逻辑像素
    let effect_base = (tap_base * (173.87256 / 122.0)).max(8.0);
    let effect_offset = (tap_base * (100.0 / 122.0)).max(4.0);

    let mut lane_triggers: [Option<LaneTrigger>; 16] = [None; 16];
    let mut free_triggers: Vec<LaneTrigger> = Vec::new();
    let mut hold_sustains: HashMap<(i32, i32), (f32, f32, f64)> = HashMap::new();

    let mut queue_lane = |lane: u8,
                          d_zone: bool,
                          sec: f64,
                          use_break: bool,
                          vis_start_off: f64,
                          vis_end_off: f64,
                          use_approx: bool| {
        if !(1..=8).contains(&lane) {
            return;
        }
        let vis_start = sec + vis_start_off;
        let vis_end = sec + vis_end_off;
        let elapsed = time_sec - sec;
        if time_sec < vis_start
            || time_sec > vis_end
            || elapsed < 0.0
            || elapsed > JUDGE_EFFECT_DURATION_SEC
        {
            return;
        }
        let (ux, uy) = lane_unit_vector_ex(lane, d_zone);
        let facing = lane_rotation_degrees_ex(lane, d_zone) - 90.0;
        let trig = LaneTrigger {
            second: sec,
            cx: ux * LOGICAL_DISTANCE_EDGE,
            cy: uy * LOGICAL_DISTANCE_EDGE,
            facing_angle: facing,
            use_break,
            visible_start: vis_start,
            visible_end: vis_end,
            use_approx_alpha: use_approx,
        };
        let slot_idx = (lane - 1) as usize + if d_zone { 8 } else { 0 };
        let slot = &mut lane_triggers[slot_idx];
        if slot.is_none_or(|prev| sec >= prev.second) {
            *slot = Some(trig);
        }
    };

    let mut queue_sustain = |cx: f32, cy: f32, start_sec: f64, end_sec: f64| {
        let eff_start = start_sec + HOLD_SUSTAIN_START_OFFSET_SEC;
        let eff_end = end_sec - HOLD_SUSTAIN_END_OFFSET_SEC;
        if eff_end <= eff_start || time_sec < eff_start || time_sec >= eff_end {
            return;
        }
        let lx = ((cx + LOGICAL_CANVAS_CENTER) * 1000.0).round() as i32;
        let ly = ((cy + LOGICAL_CANVAS_CENTER) * 1000.0).round() as i32;
        let key = (lx, ly);
        hold_sustains
            .entry(key)
            .and_modify(|e| {
                if eff_start > e.2 {
                    *e = (cx, cy, eff_start);
                }
            })
            .or_insert((cx, cy, eff_start));
    };

    for note in notes {
        if note.is_fake || note.is_mine {
            continue;
        }
        match note.kind {
            NoteKind::Tap => {
                queue_lane(
                    note.lane,
                    note.is_d_lane,
                    note.time_sec,
                    note.is_break,
                    LANE_VISIBLE_START_SEC,
                    LANE_VISIBLE_END_SEC,
                    true,
                );
            }
            NoteKind::Slide => {
                if !note.is_slide_no_head {
                    queue_lane(
                        note.lane,
                        note.is_d_lane,
                        note.time_sec,
                        note.is_break,
                        0.0,
                        JUDGE_EFFECT_DURATION_SEC,
                        false,
                    );
                }
            }
            NoteKind::Hold => {
                let end_sec = note.time_sec + note.hold_sec.max(0.0);
                queue_lane(
                    note.lane,
                    note.is_d_lane,
                    end_sec,
                    note.is_break,
                    LANE_VISIBLE_START_SEC,
                    LANE_VISIBLE_END_SEC,
                    true,
                );
                if note.hold_sec > 0.0 && (1..=8).contains(&note.lane) {
                    let (ux, uy) = lane_unit_vector_ex(note.lane, note.is_d_lane);
                    queue_sustain(
                        ux * LOGICAL_DISTANCE_EDGE,
                        uy * LOGICAL_DISTANCE_EDGE,
                        note.time_sec,
                        end_sec,
                    );
                }
            }
            NoteKind::TouchHold => {
                if let Some(pad) = note.touch_pad {
                    let (lx, ly) = touch_pad_logical_point_for_mode(pad.ring, pad.index, alpha_layout);
                    let cx = lx - LOGICAL_CANVAS_CENTER;
                    let cy = ly - LOGICAL_CANVAS_CENTER;
                    let end_sec = note.time_sec + note.hold_sec.max(0.0);
                    if note.hold_sec > 0.0 {
                        queue_sustain(cx, cy, note.time_sec, end_sec);
                    }
                    let elapsed = time_sec - end_sec;
                    if (0.0..=JUDGE_EFFECT_DURATION_SEC).contains(&elapsed) {
                        let facing = if cx.abs() < 1e-4 && cy.abs() < 1e-4 {
                            0.0
                        } else {
                            cy.atan2(cx).to_degrees()
                        };
                        free_triggers.push(LaneTrigger {
                            second: end_sec,
                            cx,
                            cy,
                            facing_angle: facing,
                            use_break: false,
                            visible_start: end_sec,
                            visible_end: end_sec + JUDGE_EFFECT_DURATION_SEC,
                            use_approx_alpha: false,
                        });
                    }
                }
            }
            NoteKind::Touch | NoteKind::NoiseZone => {}
        }
    }

    // 1. Hold 持续光环（5 粒子脉冲循环，先于六边形绘制）
    let sustain_base = (60.0 * note_scale * (256.0 * 1.2 / 122.0)).max(6.0);
    for (&(kx, ky), &(cx, cy, start_sec)) in &hold_sustains {
        let elapsed = (time_sec - start_sec).max(0.0) as f32;
        let pos_key = ((kx as u32 as u64) << 32) | (ky as u32 as u64);
        for (p_idx, &base_phase) in HOLD_SUSTAIN_PHASES.iter().enumerate() {
            let seed = pos_key ^ (0x9e3779b97f4a7c15u64.wrapping_mul((p_idx + 1) as u64));
            let jitter = (((seed >> 11) & 0xFF) as f32 / 255.0 - 0.5) * 0.06;
            let phase_norm = (base_phase + jitter).rem_euclid(1.0);
            let age = (elapsed + phase_norm * HOLD_SUSTAIN_LIFETIME_SEC)
                .rem_euclid(HOLD_SUSTAIN_LIFETIME_SEC);
            let norm_age = age / HOLD_SUSTAIN_LIFETIME_SEC;
            let scale = sample_key1(&HOLD_SUSTAIN_SIZE_KEYS, norm_age);
            let alpha = sample_key1(&HOLD_SUSTAIN_ALPHA_KEYS, norm_age).clamp(0.0, 1.0);
            if alpha <= 0.001 {
                continue;
            }
            let size = (sustain_base * scale).max(1.0);
            let glow_size = size * JUDGE_EFFECT_EDGE_GLOW_SCALE;
            let glow_alpha = (alpha * JUDGE_EFFECT_EDGE_GLOW_ALPHA).clamp(0.0, 1.0);
            if glow_alpha > 0.001 {
                out.push(SpriteDraw::logical(
                    SpriteId::JudgeEffectHoldSustain,
                    cx,
                    cy,
                    glow_size,
                    glow_size,
                    0.0,
                    glow_alpha,
                ));
            }
            out.push(SpriteDraw::logical(
                SpriteId::JudgeEffectHoldSustain,
                cx,
                cy,
                size,
                size,
                0.0,
                alpha,
            ));
        }
    }

    // 2. Tap / Break / SlideHead / HoldEnd / TouchHoldEnd 5 六边形集群
    let emit_trigger = |trig: LaneTrigger, out: &mut Vec<SpriteDraw>| {
        let elapsed = (time_sec - trig.second).clamp(0.0, JUDGE_EFFECT_DURATION_SEC) as f32;
        let (alpha, norm_t, motion_t) = if trig.use_approx_alpha {
            let vis_dur = (trig.visible_end - trig.visible_start).max(1e-5);
            let nt = ((time_sec - trig.visible_start) / vis_dur).clamp(0.0, 1.0) as f32;
            let m_start = (trig.visible_start - trig.second).max(0.0) as f32;
            let m_end = (trig.visible_end - trig.second).max(m_start as f64) as f32;
            let mt = (m_start + (m_end - m_start) * nt).clamp(0.0, JUDGE_EFFECT_DURATION_SEC as f32);
            (approx_lane_judge_alpha(nt).clamp(0.0, 1.0), nt, mt)
        } else {
            let a = sample_hermite(&ALPHA_HERMITE_KEYS, elapsed).clamp(0.0, 1.0);
            (a, 0.0, elapsed)
        };
        if alpha <= 0.001 {
            return;
        }

        let sprite = if trig.use_break {
            SpriteId::JudgeEffectTapBreak
        } else {
            SpriteId::JudgeEffectTap
        };
        let root_scale = sample_key1(&ROOT_SCALE_KEYS, motion_t);
        let sprite_angle = trig.facing_angle
            + if trig.use_break {
                JUDGE_EFFECT_BREAK_ANGLE_OFFSET
            } else {
                0.0
            };

        let push_hex = |x: f32, y: f32, sz: f32, out: &mut Vec<SpriteDraw>| {
            if sz <= 0.5 {
                return;
            }
            let glow_sz = sz * JUDGE_EFFECT_EDGE_GLOW_SCALE;
            let glow_a = (alpha * JUDGE_EFFECT_EDGE_GLOW_ALPHA).clamp(0.0, 1.0);
            if glow_a > 0.001 {
                out.push(SpriteDraw::logical(
                    sprite,
                    x,
                    y,
                    glow_sz,
                    0.0,
                    sprite_angle,
                    glow_a,
                ));
            }
            out.push(SpriteDraw::logical(
                sprite,
                x,
                y,
                sz,
                0.0,
                sprite_angle,
                alpha,
            ));
        };

        // 中心主六边形
        push_hex(trig.cx, trig.cy, effect_base * root_scale, out);

        // 4 颗围绕旋转并向内聚拢的子六边形
        let rot_base = if trig.use_approx_alpha {
            180.0 * norm_t
        } else {
            sample_key1(&ROTATION_KEYS, motion_t)
        };
        for i in 0..4 {
            let parent_rot = rot_base * PARENT_ROT_DIR[i];
            let (lx, ly) = sample_key2(&HEX_POS_KEYS[i], motion_t);
            let scale_off = effect_offset * root_scale;
            let (rx, ry) =
                rotate_vec_deg(lx * scale_off, ly * scale_off, trig.facing_angle + parent_rot);
            let child_scale = sample_key1(&HEX_SCALE_KEYS[i], motion_t);
            push_hex(
                trig.cx + rx,
                trig.cy + ry,
                effect_base * root_scale * child_scale,
                out,
            );
        }
    };

    for trig in lane_triggers.into_iter().flatten() {
        emit_trigger(trig, out);
    }
    for trig in free_triggers {
        emit_trigger(trig, out);
    }
}

// ============================================================================
// 3. Layer 13: Touch 判定特效（金色光环 + 内外 2×8 交错星芒）
// ============================================================================

const TOUCH_JUDGE_DURATION_SEC: f64 = 0.25;
const TOUCH_JUDGE_FADE_END_SEC: f32 = 0.31666666;
const TOUCH_JUDGE_CIRCLE_FADE_END_SEC: f32 = TOUCH_JUDGE_FADE_END_SEC * 0.5;
const TOUCH_CIRCLE_SCALE_KEYS: [Key1; 3] = [
    Key1(0.0, 0.18),
    Key1(0.08333333, 0.21),
    Key1(0.15833333, 0.24),
];
const TOUCH_INNER_SCALE_KEYS: [Key1; 2] = [Key1(0.0, 0.9), Key1(0.31666666, 1.15)];
const TOUCH_OUTER_RADIUS_KEYS: [Key1; 2] = [Key1(0.0, 0.82), Key1(0.31666666, 1.22)];
const TOUCH_OUTER_SPRITE_KEYS: [Key1; 2] = [Key1(0.0, 1.0), Key1(0.31666666, 1.02)];
const TOUCH_LAYOUT_ROTATIONS: [f32; 5] = [-45.0, -22.5, 0.0, 22.5, 45.0];

fn touch_layout_rotation(trigger_sec: f64) -> f32 {
    let q = (trigger_sec * 1_000_000.0).round() as i64 as u64;
    let mut h = q.wrapping_add(0x9e3779b97f4a7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d049bb133111eb);
    h ^= h >> 31;
    TOUCH_LAYOUT_ROTATIONS[(h % 5) as usize]
}

/// 发射 Layer 13（`touch_judge`），严格位于 Touch 音符之下。
pub fn emit_touch_judge_layer(
    notes: &[Note],
    time_sec: f64,
    note_scale: f32,
    alpha_layout: bool,
    out: &mut Vec<SpriteDraw>,
) {
    let mut triggers: HashMap<(i32, i32), (f32, f32, f64)> = HashMap::new();
    for note in notes {
        if note.kind != NoteKind::Touch || note.is_fake || note.is_mine {
            continue;
        }
        let elapsed = time_sec - note.time_sec;
        if !(0.0..=TOUCH_JUDGE_DURATION_SEC).contains(&elapsed) {
            continue;
        }
        let Some(pad) = note.touch_pad else {
            continue;
        };
        let (cx, cy) = display_touch_offset(pad.ring, pad.index, note.touch_radius, alpha_layout);
        let key = ((cx * 10.0).round() as i32, (cy * 10.0).round() as i32);
        triggers
            .entry(key)
            .and_modify(|e| {
                if note.time_sec >= e.2 {
                    *e = (cx, cy, note.time_sec);
                }
            })
            .or_insert((cx, cy, note.time_sec));
    }
    if triggers.is_empty() {
        return;
    }

    // touchBasePixels = touch_point.width (32) * 0.5 = 16.0; prefabUnit = 16.0 * 3.125 = 50.0
    let touch_base = 32.0 * TOUCH_ASSET_SCALE * note_scale;
    let prefab_unit = (touch_base * 3.125).max(6.0);

    for &(cx, cy, sec) in triggers.values() {
        let clip_t = (time_sec - sec).clamp(0.0, TOUCH_JUDGE_DURATION_SEC) as f32;
        if clip_t > TOUCH_JUDGE_FADE_END_SEC {
            continue;
        }
        let circle_units = sample_key1(&TOUCH_CIRCLE_SCALE_KEYS, clip_t);
        let inner_r_scale = sample_key1(&TOUCH_INNER_SCALE_KEYS, clip_t);
        let outer_r_scale = sample_key1(&TOUCH_OUTER_RADIUS_KEYS, clip_t);
        let outer_s_scale = sample_key1(&TOUCH_OUTER_SPRITE_KEYS, clip_t);
        let clip_fade = (1.0 - clip_t / TOUCH_JUDGE_FADE_END_SEC).clamp(0.0, 1.0);
        let circle_alpha = (1.0 - clip_t / TOUCH_JUDGE_CIRCLE_FADE_END_SEC).clamp(0.0, 1.0);
        let layout_rot = touch_layout_rotation(sec);

        // 金色判定环
        let circle_w = circle_units / (118.0 / 512.0) * prefab_unit;
        if circle_alpha > 0.001 {
            out.push(SpriteDraw::logical(
                SpriteId::JudgeEffectTouchCircle,
                cx,
                cy,
                circle_w,
                circle_w,
                0.0,
                circle_alpha,
            ));
        }

        // 内外两圈各 8 颗交错星芒
        let outer_w = (103.948685 / 100.0) * 0.282 * outer_s_scale * prefab_unit;
        let inner_w = outer_w * 0.5;
        let emit_ring = |r_units: f32, r_scale: f32, piece_w: f32, out: &mut Vec<SpriteDraw>| {
            for pt in 0..8 {
                let solid = pt % 2 == 0;
                let ang_deg = layout_rot + pt as f32 * 45.0;
                let rad = ang_deg.to_radians();
                let dist = r_units * prefab_unit * r_scale;
                let px = cx + rad.cos() * dist;
                let py = cy + rad.sin() * dist;
                let spr = if solid {
                    SpriteId::JudgeEffectTouchPart02
                } else {
                    SpriteId::JudgeEffectTouchPart01
                };
                let w = piece_w * if solid { 1.16 } else { 1.0 };
                let rot = layout_rot + if !solid { -45.0 } else { 0.0 };
                if clip_fade > 0.001 {
                    out.push(SpriteDraw::logical(spr, px, py, w, w, rot, clip_fade));
                }
            }
        };
        emit_ring(0.24, inner_r_scale, inner_w, out);
        emit_ring(0.50, outer_r_scale, outer_w, out);
    }
}

// ============================================================================
// 4. Layer 4: Modern Firework
// ============================================================================

const MODERN_FW_DURATION_SEC: f64 = 1.10;
const FW_SCALE_KEYS: [Key1; 7] = [
    Key1(0.0, 0.02),
    Key1(0.070, 0.36),
    Key1(0.115, 0.72),
    Key1(0.160, 0.93),
    Key1(0.200, 1.0),
    Key1(0.245, 1.06),
    Key1(1.1, 1.06),
];
const FW_ALPHA_KEYS: [Key1; 13] = [
    Key1(0.0, 0.0),
    Key1(0.070, 0.12),
    Key1(0.115, 0.48),
    Key1(0.165, 0.76),
    Key1(0.215, 0.88),
    Key1(0.265, 0.90),
    Key1(0.780, 0.86),
    Key1(0.850, 0.76),
    Key1(0.930, 0.56),
    Key1(0.985, 0.36),
    Key1(1.025, 0.19),
    Key1(1.065, 0.07),
    Key1(1.1, 0.0),
];
const FW_HALO_SCALE_KEYS: [Key1; 9] = [
    Key1(0.0, 0.44),
    Key1(0.1, 0.460),
    Key1(0.233, 0.490),
    Key1(0.3, 0.505),
    Key1(0.4, 0.515),
    Key1(0.6, 0.523),
    Key1(0.733, 0.529),
    Key1(0.867, 0.532),
    Key1(0.95, 0.533),
];
const FW_BIG_BALL_SCALE_KEYS: [Key1; 8] = [
    Key1(0.0, 0.44),
    Key1(0.10, 0.474),
    Key1(0.20, 0.503),
    Key1(0.35, 0.538),
    Key1(0.53, 0.565),
    Key1(0.71, 0.584),
    Key1(0.90, 0.598),
    Key1(1.05, 0.605),
];
const FW_BIG_BALL_ALPHA_KEYS: [Key1; 9] = [
    Key1(0.0, 0.95),
    Key1(0.020, 0.70),
    Key1(0.065, 0.26),
    Key1(0.125, 0.14),
    Key1(0.328, 0.18),
    Key1(0.528, 0.25),
    Key1(0.710, 0.08),
    Key1(0.900, 0.025),
    Key1(1.05, 0.0),
];
const FW_SMALL_BALL_SCALE_KEYS: [Key1; 6] = [
    Key1(0.0, 0.0),
    Key1(0.037, 0.16),
    Key1(0.100, 0.25),
    Key1(0.160, 0.28),
    Key1(0.240, 0.30),
    Key1(0.350, 0.32),
];
const FW_SMALL_BALL_ALPHA_KEYS: [Key1; 6] = [
    Key1(0.0, 0.90),
    Key1(0.042, 0.90),
    Key1(0.100, 0.38),
    Key1(0.142, 0.13),
    Key1(0.237, 0.028),
    Key1(0.350, 0.0),
];
const FW_HOLE_KEYS: [Key1; 9] = [
    Key1(0.0, -0.5),
    Key1(0.795, -0.5),
    Key1(0.835, -0.24),
    Key1(0.880, 0.06),
    Key1(0.925, 0.26),
    Key1(0.965, 0.5),
    Key1(1.005, 0.72),
    Key1(1.045, 0.98),
    Key1(1.080, 1.1),
];

/// 传给 `firework.wgsl` 的完整 Modern Firework 帧状态（所有长度均为 540 逻辑画布单位，clip_radius = 270.0）。
#[derive(Debug, Clone)]
pub struct ModernFireworkState {
    pub center_x: f32,
    pub center_y: f32,
    pub clip_radius: f32,
    pub outer_radius: f32,
    pub firework_alpha: f32,
    pub firework_rot_deg: f32,
    pub hole_radius: f32,
    pub hole_mask_radius: f32,
    pub small_ball_radius: f32,
    pub small_ball_alpha: f32,
    pub big_ball_radius: f32,
    pub big_ball_alpha: f32,
    pub halo_radius: f32,
    pub anim_time: f32,
    pub palette_time: f32,
    pub brightness: f32,
    pub trigger_seed: f32,
}

/// 评估当前帧最新触发的 Hanabi Modern Firework（同屏保留最新一次花火）。
pub fn evaluate_modern_firework(
    notes: &[Note],
    time_sec: f64,
    alpha_layout: bool,
) -> Option<ModernFireworkState> {
    let mut latest: Option<(&Note, f64)> = None;
    for note in notes {
        if !note.is_hanabi || note.is_fake || note.is_mine {
            continue;
        }
        let trig_sec = match note.kind {
            NoteKind::Touch => note.time_sec,
            NoteKind::TouchHold => note.time_sec + note.hold_sec.max(0.0),
            NoteKind::Tap | NoteKind::Hold | NoteKind::Slide => note.time_sec,
            NoteKind::NoiseZone => continue,
        };
        let elapsed = time_sec - trig_sec;
        if !(0.0..=MODERN_FW_DURATION_SEC).contains(&elapsed) {
            continue;
        }
        if latest.is_none_or(|(_, prev)| trig_sec >= prev) {
            latest = Some((note, trig_sec));
        }
    }
    let (note, trig_sec) = latest?;
    let (cx, cy) = match note.kind {
        NoteKind::Touch | NoteKind::TouchHold => {
            let pad = note.touch_pad?;
            let (lx, ly) = touch_pad_logical_point_for_mode(pad.ring, pad.index, alpha_layout);
            (lx - LOGICAL_CANVAS_CENTER, ly - LOGICAL_CANVAS_CENTER)
        }
        _ => {
            let (ux, uy) = lane_unit_vector(note.lane);
            (ux * LOGICAL_DISTANCE_EDGE, uy * LOGICAL_DISTANCE_EDGE)
        }
    };

    let elapsed = (time_sec - trig_sec).clamp(0.0, MODERN_FW_DURATION_SEC) as f32;
    let clip_t = elapsed + 0.10 * elapsed * (1.0 - elapsed / MODERN_FW_DURATION_SEC as f32);
    let anim_t = if clip_t > 1.0 / 30.0 {
        clip_t - 1.0 / 30.0
    } else {
        0.0
    };
    let clip_r = LOGICAL_CANVAS_CENTER; // 270.0
    let fw_scale = sample_key1(&FW_SCALE_KEYS, clip_t);
    let fw_alpha = sample_key1(&FW_ALPHA_KEYS, clip_t);
    let hole_r = clip_r * sample_key1(&FW_HOLE_KEYS, clip_t);
    let small_r = clip_r * sample_key1(&FW_SMALL_BALL_SCALE_KEYS, elapsed);
    let small_a = sample_key1(&FW_SMALL_BALL_ALPHA_KEYS, elapsed);
    let big_r = clip_r * sample_key1(&FW_BIG_BALL_SCALE_KEYS, elapsed);
    let big_a = sample_key1(&FW_BIG_BALL_ALPHA_KEYS, elapsed);
    let halo_r = clip_r * sample_key1(&FW_HALO_SCALE_KEYS, clip_t);

    if fw_alpha <= 0.001 && big_a <= 0.001 && small_a <= 0.001 {
        return None;
    }

    let q = (trig_sec * 1000.0).round() as i64 as u64;
    let seed = ((q.wrapping_mul(0x9e3779b97f4a7c15) >> 16) % 4096) as f32;

    Some(ModernFireworkState {
        center_x: cx,
        center_y: cy,
        clip_radius: clip_r,
        outer_radius: clip_r * fw_scale,
        firework_alpha: fw_alpha,
        firework_rot_deg: elapsed * 35.0,
        hole_radius: hole_r,
        hole_mask_radius: hole_r + clip_r * 0.50,
        small_ball_radius: small_r,
        small_ball_alpha: small_a,
        big_ball_radius: big_r,
        big_ball_alpha: big_a,
        halo_radius: halo_r,
        anim_time: anim_t,
        palette_time: time_sec as f32,
        brightness: 1.0,
        trigger_seed: seed,
    })
}

// ============================================================================
// 5. Layer 12: Slide-OK 形状判定 (`just_str` / `just_curv` / `just_wifi`)
// ============================================================================

const SLIDE_JUDGE_LIFE: f64 = 90.0 / JUDGE_TPS;
const SLIDE_JUDGE_FADE_IN: f64 = 6.0 / JUDGE_TPS;
const SLIDE_JUDGE_FADE_OUT_START: f64 = 51.0 / JUDGE_TPS;
const SLIDE_JUDGE_FADE_OUT_END: f64 = 75.0 / JUDGE_TPS;

const JUDGE_STRAIGHT_WIDTH_LOGICAL: f32 = 214.0;
const JUDGE_CIRCLE_WIDTH_LOGICAL: f32 = 205.0;
const JUDGE_WIFI_WIDTH_LOGICAL: f32 = 334.0;
const JUDGE_STRAIGHT_OFFSET_LOGICAL: f32 = LOGICAL_CANVAS_SIZE * 220.0 / 1080.0; // 110.0
const JUDGE_CIRCLE_DIST_LOGICAL: f32 = LOGICAL_CANVAS_SIZE * 463.0 / 1080.0; // 231.5
const JUDGE_WIFI_DIST_LOGICAL: f32 = LOGICAL_CANVAS_SIZE * 406.0 / 1080.0; // 203.0

fn slide_judge_alpha(elapsed: f64) -> f32 {
    if elapsed < 0.0 || elapsed > SLIDE_JUDGE_LIFE {
        return 0.0;
    }
    if elapsed < SLIDE_JUDGE_FADE_IN {
        return (elapsed / SLIDE_JUDGE_FADE_IN).clamp(0.0, 1.0) as f32;
    }
    if elapsed <= SLIDE_JUDGE_FADE_OUT_START {
        return 1.0;
    }
    if elapsed >= SLIDE_JUDGE_FADE_OUT_END {
        return 0.0;
    }
    (1.0 - (elapsed - SLIDE_JUDGE_FADE_OUT_START)
        / (SLIDE_JUDGE_FADE_OUT_END - SLIDE_JUDGE_FADE_OUT_START))
        .clamp(0.0, 1.0) as f32
}

/// 发射单个 Slide 终点的 `JUST` 形状贴图（Layer 12，位于轨道之上、音符之下）。
pub fn emit_slide_judge_shape(
    end_sec: f64,
    time_sec: f64,
    end_lane: u8,
    judge_kind: SlideJudgeKind,
    last_seg: Option<&BakedSlideSegment>,
    out: &mut Vec<SpriteDraw>,
) {
    let elapsed = time_sec - end_sec;
    let alpha = slide_judge_alpha(elapsed);
    if alpha <= 0.001 {
        return;
    }
    let lane = wrapped_lane(end_lane as i32);

    let (sprite, cx, cy, width, angle_deg, aspect_h_over_w) = match judge_kind {
        SlideJudgeKind::Wifi => {
            let use_up = matches!(lane, 1 | 2 | 7 | 8);
            let (ux, uy) = lane_unit_vector(lane);
            let placement_angle = if use_up {
                22.5 - 45.0 * lane as f32
            } else {
                202.5 - 45.0 * lane as f32
            };
            (
                if use_up {
                    SpriteId::JustWifiU
                } else {
                    SpriteId::JustWifiD
                },
                ux * JUDGE_WIFI_DIST_LOGICAL,
                uy * JUDGE_WIFI_DIST_LOGICAL,
                JUDGE_WIFI_WIDTH_LOGICAL,
                -placement_angle,
                188.0 / 668.0,
            )
        }
        SlideJudgeKind::CircleCcw => {
            let (lx, ly) = touch_pad_logical_point('E', wrapped_lane(lane as i32 + 1));
            let dx = lx - LOGICAL_CANVAS_CENTER;
            let dy = ly - LOGICAL_CANVAS_CENTER;
            let len = dx.hypot(dy).max(1e-4);
            let placement_angle = 45.0 * (8 - lane as i32) as f32;
            (
                SpriteId::JustCurvL,
                (dx / len) * JUDGE_CIRCLE_DIST_LOGICAL,
                (dy / len) * JUDGE_CIRCLE_DIST_LOGICAL,
                JUDGE_CIRCLE_WIDTH_LOGICAL,
                -placement_angle,
                140.0 / 410.0,
            )
        }
        SlideJudgeKind::CircleCw => {
            let (lx, ly) = touch_pad_logical_point('E', lane);
            let dx = lx - LOGICAL_CANVAS_CENTER;
            let dy = ly - LOGICAL_CANVAS_CENTER;
            let len = dx.hypot(dy).max(1e-4);
            let placement_angle = -45.0 * (lane as i32 - 1) as f32;
            (
                SpriteId::JustCurvR,
                (dx / len) * JUDGE_CIRCLE_DIST_LOGICAL,
                (dy / len) * JUDGE_CIRCLE_DIST_LOGICAL,
                JUDGE_CIRCLE_WIDTH_LOGICAL,
                -placement_angle,
                140.0 / 410.0,
            )
        }
        SlideJudgeKind::Straight => {
            let (tx, ty) = last_seg
                .and_then(|s| {
                    let n = s.samples.len();
                    if n >= 2 {
                        let dx = s.samples[n - 1].x - s.samples[n - 2].x;
                        let dy = s.samples[n - 1].y - s.samples[n - 2].y;
                        let len = dx.hypot(dy);
                        if len > 1e-4 {
                            return Some((dx / len, dy / len));
                        }
                    }
                    None
                })
                .unwrap_or_else(|| lane_unit_vector(lane));
            let tangent_deg = ty.atan2(tx).to_degrees();
            let use_right = (-90.0..90.0).contains(&tangent_deg);
            let (ux, uy) = lane_unit_vector(lane);
            let placement_angle = if use_right {
                -tangent_deg
            } else {
                180.0 - tangent_deg
            };
            (
                if use_right {
                    SpriteId::JustStrR
                } else {
                    SpriteId::JustStrL
                },
                ux * LOGICAL_DISTANCE_EDGE - tx * JUDGE_STRAIGHT_OFFSET_LOGICAL,
                uy * LOGICAL_DISTANCE_EDGE - ty * JUDGE_STRAIGHT_OFFSET_LOGICAL,
                JUDGE_STRAIGHT_WIDTH_LOGICAL,
                -placement_angle,
                140.0 / 428.0,
            )
        }
    };

    out.push(SpriteDraw::logical(
        sprite,
        cx,
        cy,
        width,
        width * aspect_h_over_w,
        angle_deg,
        alpha,
    ));
}

// ============================================================================
// 6. Layer 18: 单键判定字 (`JudgeTextOnly`，位于所有音符与六边形特效之上)
// ============================================================================

const SIMPLE_JUDGE_LIFE: f64 = 63.0 / JUDGE_TPS;
const SIMPLE_JUDGE_FADE_START: f64 = 30.0 / JUDGE_TPS;
const SIMPLE_BREAK_FADE_START: f64 = 36.0 / JUDGE_TPS;
const SIMPLE_JUDGE_FADE_END: f64 = 48.0 / JUDGE_TPS;
const SIMPLE_JUDGE_POP_END: f64 = 12.0 / JUDGE_TPS;
const SIMPLE_BREAK_FLASH_PERIOD: f64 = 24.0 / JUDGE_TPS;
const SIMPLE_BREAK_FLASH_END: f64 = 48.0 / JUDGE_TPS;
const SIMPLE_JUDGE_WIDTH_LOGICAL: f32 = 112.0;
// 判定字基准半径 205.0（540 * 410 / 1080）与默认内偏 18.0
const MURI_PAD_DIST_A: f32 = LOGICAL_CANVAS_SIZE * 410.0 / 1080.0; // 205.0
const SIMPLE_JUDGE_OFFSET_LOGICAL: f32 = (LOGICAL_CANVAS_SIZE * 80.0 / 1080.0) * 0.45; // 18.0

fn simple_judge_alpha(elapsed: f64, is_break: bool) -> f32 {
    if elapsed < 0.0 || elapsed > SIMPLE_JUDGE_LIFE {
        return 0.0;
    }
    let fade_start = if is_break {
        SIMPLE_BREAK_FADE_START
    } else {
        SIMPLE_JUDGE_FADE_START
    };
    let mut a = if elapsed <= fade_start {
        1.0
    } else if elapsed >= SIMPLE_JUDGE_FADE_END {
        0.0
    } else {
        (1.0 - (elapsed - fade_start) / (SIMPLE_JUDGE_FADE_END - fade_start)).clamp(0.0, 1.0)
    };
    if is_break && elapsed < SIMPLE_BREAK_FLASH_END {
        let phase = (elapsed % SIMPLE_BREAK_FLASH_PERIOD) / SIMPLE_BREAK_FLASH_PERIOD;
        let pulse = if phase < 1.0 / 12.0 {
            phase * 12.0
        } else if phase < 11.0 / 12.0 {
            1.0
        } else {
            (1.0 - phase) * 12.0
        };
        a *= 0.45 + 0.55 * pulse.clamp(0.0, 1.0);
    }
    a as f32
}

fn simple_judge_scale(elapsed: f64) -> f32 {
    if elapsed <= 0.0 {
        return 1.2;
    }
    if elapsed >= SIMPLE_JUDGE_POP_END {
        return 1.0;
    }
    (1.2 - 0.2 * (elapsed / SIMPLE_JUDGE_POP_END)) as f32
}

/// 发射 Layer 18（`chart_review` `JudgeTextOnly`）：所有单键/Hold/Touch/SlideHead 的判定文字。
pub fn emit_judge_text_layer(
    notes: &[Note],
    time_sec: f64,
    alpha_layout: bool,
    out: &mut Vec<SpriteDraw>,
) {
    // 同一键位同帧去重（避免同头多滑条重复绘制）
    let mut emitted_slide_heads: HashMap<(u64, u8, bool), ()> = HashMap::new();

    for note in notes {
        if note.is_fake || note.is_mine {
            continue;
        }
        let ring_placement = |lane: u8, d_zone: bool| -> (f32, f32, f32) {
            let (ux, uy) = lane_unit_vector_ex(lane, d_zone);
            let r = MURI_PAD_DIST_A - SIMPLE_JUDGE_OFFSET_LOGICAL;
            let lane_mod = (wrapped_lane(lane as i32) & 7) as f32;
            let ang = if d_zone {
                45.0 - 45.0 * lane_mod
            } else {
                22.5 - 45.0 * lane_mod
            };
            (ux * r, uy * r, -ang)
        };
        let (judge_sec, is_break, cx, cy, angle_deg) = match note.kind {
            NoteKind::Tap => {
                let (cx, cy, ang) = ring_placement(note.lane, note.is_d_lane);
                (note.time_sec, note.is_break, cx, cy, ang)
            }
            NoteKind::Hold => {
                let end_sec = note.time_sec + note.hold_sec.max(0.0);
                let (cx, cy, ang) = ring_placement(note.lane, note.is_d_lane);
                (end_sec, note.is_break, cx, cy, ang)
            }
            NoteKind::Slide => {
                if note.is_slide_no_head {
                    continue;
                }
                let key = (
                    (note.time_sec * 1000.0).round() as u64,
                    note.lane,
                    note.is_d_lane,
                );
                if emitted_slide_heads.insert(key, ()).is_some() {
                    continue;
                }
                let (cx, cy, ang) = ring_placement(note.lane, note.is_d_lane);
                (note.time_sec, note.is_break, cx, cy, ang)
            }
            NoteKind::Touch | NoteKind::TouchHold => {
                let Some(pad) = note.touch_pad else {
                    continue;
                };
                let sec = if note.kind == NoteKind::TouchHold {
                    note.time_sec + note.hold_sec.max(0.0)
                } else {
                    note.time_sec
                };
                let (bx, by) =
                    display_touch_offset(pad.ring, pad.index, note.touch_radius, alpha_layout);
                let (cx, cy, placement_ang) = if pad.ring.eq_ignore_ascii_case(&'C') {
                    (0.0, 0.0, 0.0)
                } else {
                    let len = bx.hypot(by).max(1e-4);
                    let lane_mod = (wrapped_lane(pad.index as i32) & 7) as f32;
                    let ang = match pad.ring.to_ascii_uppercase() {
                        'A' | 'B' => 22.5 - 45.0 * lane_mod,
                        'D' | 'E' => 45.0 - 45.0 * lane_mod,
                        _ => 0.0,
                    };
                    (
                        bx - (bx / len) * SIMPLE_JUDGE_OFFSET_LOGICAL,
                        by - (by / len) * SIMPLE_JUDGE_OFFSET_LOGICAL,
                        ang,
                    )
                };
                (sec, note.is_break, cx, cy, -placement_ang)
            }
            NoteKind::NoiseZone => continue,
        };

        let elapsed = time_sec - judge_sec;
        let alpha = simple_judge_alpha(elapsed, is_break);
        if alpha <= 0.001 {
            continue;
        }
        let scale = simple_judge_scale(elapsed);
        let sprite = if is_break {
            SpriteId::JudgeTextBreak
        } else {
            SpriteId::JudgeTextNormal
        };
        let w = SIMPLE_JUDGE_WIDTH_LOGICAL * scale;
        // 裁剪后实际宽高比约 1:0.35（由渲染器按真实 AtlasEntry.aspect 自动保持）
        let mut draw = SpriteDraw::logical(sprite, cx, cy, w, 0.0, angle_deg, alpha);
        draw.effect = SpriteEffect::None;
        out.push(draw);
    }
}
