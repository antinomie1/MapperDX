//! 官机级判定爆炸光效、Hold 持续光环、Touch 四角星爆、Hanabi 多层烟花与 Slide JUST 横幅。

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

use mapperdx_simai::geometry::{SampledPath, Vec2};
use mapperdx_simai::{SlideShape, SlideTrack};

use crate::scene::SpriteDraw;
use crate::skin::SpriteId;
use crate::timing::sample_linear_curve;

pub const JUDGE_FX_DURATION: f64 = 0.583;
pub const BREAK_FX_DURATION: f64 = 0.620;
pub const TOUCH_FX_DURATION: f64 = 0.317;
pub const FIREWORK_DURATION: f64 = 1.100;
pub const SLIDE_JUST_DURATION: f64 = 0.450;

/// 精灵标志位常量（与 `sprite.wgsl` 严格一致）。
pub const FLAG_CIRCLE_MASK: u32 = 1 << 0;
pub const FLAG_ADDITIVE_GLOW: u32 = 1 << 1;
pub const FLAG_BREAK_SHEEN: u32 = 1 << 2;
pub const FLAG_CLOCKWISE_ARC: u32 = 1 << 3;
pub const FLAG_FIREWORK_HOLE: u32 = 1 << 4;
pub const FLAG_LUMA_TO_ALPHA: u32 = 1 << 5;

/// 外圈 Tap / Hold / Star / Break 命中爆炸光效：
/// - 官机四联交错金色 `Hex.png`（严格采用 MiaCode 实测偏移、RootScale 与 Alpha 曲线 + 真加法发光）
/// - Break 命中额外叠加与判定圈完全同半径 `1.022` 的全环赤红爆裂 `Break.png`
/// - 底部半圆判定文字自动正立不倒置
#[allow(clippy::too_many_arguments)]
pub fn emit_ring_judge_effect(
    fx_layer: &mut Vec<SpriteDraw>,
    text_layer: &mut Vec<SpriteDraw>,
    hit_pos: Vec2,
    lane_ang: f64,
    elapsed: f64,
    is_break: bool,
    scale_mul: f32,
    seed_id: usize,
) {
    let t = elapsed as f32;

    // 1. Break 全环赤红流光爆裂（实测 540/480.5 = 1.124，精确贴合 outline.png 白环中心线）
    if is_break && elapsed <= 0.42 {
        let bp = (elapsed / 0.42) as f32;
        let ba = (1.0 - bp).powf(1.5) * 0.96;
        let mut ring_flash = SpriteDraw::new(
            SpriteId::BreakRingFlash,
            [0.0, 0.0],
            [1.124, 1.124],
            (lane_ang + FRAC_PI_2) as f32,
            [1.0, 0.95, 0.80, ba],
        );
        ring_flash.flags = FLAG_ADDITIVE_GLOW;
        fx_layer.push(ring_flash);
    }

    // 2. 四联金色六边形爆裂 (`Hex.png`，真加法辉光，无暗边不发灰)
    if elapsed <= JUDGE_FX_DURATION {
        let root_scale = sample_linear_curve(
            &[
                (0.0, 0.50),
                (0.083, 0.68),
                (0.183, 1.00),
                (0.450, 1.30),
                (0.583, 1.32),
            ],
            t,
        );
        let alpha = sample_linear_curve(
            &[(0.0, 1.0), (0.233, 0.96), (0.417, 0.16), (0.583, 0.0)],
            t,
        );
        if alpha > 0.008 {
            let base_r = (if is_break { 0.188 } else { 0.156 }) * scale_mul * root_scale;
            let rot_rad = ((t / 0.717) * TAU as f32) + (seed_id as f32 * 0.37);
            let (rc, rs) = (rot_rad.cos(), rot_rad.sin());

            const HEX_OFFSETS: [(f32, f32); 4] = [
                (0.552, 0.500),
                (-0.431, -0.527),
                (0.473, -0.468),
                (-0.502, 0.492),
            ];
            let retract = (1.0 - (t / 0.52).clamp(0.0, 1.0)).powf(0.85);
            let hex_tint = if is_break {
                [1.0, 0.68, 0.18, alpha * 0.95]
            } else {
                [1.0, 0.96, 0.52, alpha * 0.85]
            };

            for &(ox, oy) in &HEX_OFFSETS {
                let lx = ox * retract * base_r * 0.58;
                let ly = oy * retract * base_r * 0.58;
                let wx = hit_pos.x as f32 + lx * rc - ly * rs;
                let wy = hit_pos.y as f32 + lx * rs + ly * rc;
                let h_sz = base_r * (0.48 + 0.12 * (t / 0.27).clamp(0.0, 1.0));
                let mut hx =
                    SpriteDraw::new(SpriteId::HexBurst, [wx, wy], [h_sz, h_sz], rot_rad, hex_tint);
                hx.flags = FLAG_ADDITIVE_GLOW;
                fx_layer.push(hx);
            }

            // 瞬间中心柔光环（前 0.20s 扩张消散）
            if elapsed <= 0.20 {
                let cp = (elapsed / 0.20) as f32;
                let cr = (0.105 + 0.095 * cp) * scale_mul * (if is_break { 1.22 } else { 1.0 });
                let mut ring = SpriteDraw::new(
                    SpriteId::CircleGlow,
                    [hit_pos.x as f32, hit_pos.y as f32],
                    [cr, cr],
                    0.0,
                    if is_break {
                        [1.0, 0.62, 0.16, (1.0 - cp) * 0.85]
                    } else {
                        [1.0, 0.96, 0.48, (1.0 - cp) * 0.65]
                    },
                );
                ring.flags = FLAG_ADDITIVE_GLOW;
                fx_layer.push(ring);
            }
        }
    }

    // 3. 判定文字（CRITICAL PERFECT / BREAK，平滑弹入淡出）
    if elapsed <= 0.34 {
        let jp = (elapsed / 0.34) as f32;
        let pop = if jp < 0.16 {
            0.76 + (jp / 0.16) * 0.28
        } else {
            1.04 - ((jp - 0.16) / 0.84) * 0.06
        };
        let ja = if jp < 0.62 {
            1.0
        } else {
            ((1.0 - jp) / 0.38).clamp(0.0, 1.0)
        };
        let judge_p = hit_pos.scale(0.75);
        let text_rot = if lane_ang.sin() > 0.15 {
            (lane_ang - FRAC_PI_2) as f32
        } else {
            (lane_ang + FRAC_PI_2) as f32
        };
        let spr = if is_break {
            SpriteId::JudgeBreak
        } else {
            SpriteId::JudgePerfect
        };
        text_layer.push(SpriteDraw::new(
            spr,
            [judge_p.x as f32, judge_p.y as f32],
            [0.172 * scale_mul * pop, 0.063 * scale_mul * pop],
            text_rot,
            [1.0, 1.0, 1.0, ja],
        ));
    }
}

/// Hold / TouchHold 长按期间柔和持续光环（3 环错峰扩散 + 轻柔加法辉光，不刺眼不画成靶心）。
pub fn emit_hold_sustain_effect(
    fx_layer: &mut Vec<SpriteDraw>,
    pos: Vec2,
    hold_elapsed: f64,
    is_break: bool,
    scale_mul: f32,
) {
    const LIFE: f64 = 0.60;
    const COUNT: usize = 3;
    for i in 0..COUNT {
        let phase = ((hold_elapsed + (i as f64) * (LIFE / COUNT as f64)) % LIFE) / LIFE;
        let p = phase as f32;
        let r = (0.095 + 0.115 * p) * scale_mul;
        let a = ((1.0 - p).powf(1.3) * (p * 6.0).min(1.0)) * 0.42;
        let mut ring = SpriteDraw::new(
            SpriteId::CircleGlow,
            [pos.x as f32, pos.y as f32],
            [r, r],
            0.0,
            if is_break {
                [1.0, 0.68, 0.20, a]
            } else {
                [1.0, 0.96, 0.48, a]
            },
        );
        ring.flags = FLAG_ADDITIVE_GLOW;
        fx_layer.push(ring);
    }
}

/// 内屏 Touch / TouchHold 命中特效（真加法金圈 + 双层 4 角金星 `TouchEffparts_01/02` + `TouchJust`）。
pub fn emit_touch_judge_effect(
    fx_layer: &mut Vec<SpriteDraw>,
    text_layer: &mut Vec<SpriteDraw>,
    center: Vec2,
    elapsed: f64,
    is_break: bool,
    scale_mul: f32,
    seed_id: usize,
) {
    let t = elapsed as f32;
    let fade = (1.0 - (t / TOUCH_FX_DURATION as f32)).clamp(0.0, 1.0);
    if fade <= 0.006 {
        return;
    }

    // 1. 扩张金圈（CircleGlow 自带清晰金环透明底，真加法辉光绝无黑灰圆饼！）
    if elapsed <= TOUCH_FX_DURATION * 0.55 {
        let cp = (elapsed / (TOUCH_FX_DURATION * 0.55)) as f32;
        let r = (0.115 + 0.085 * cp) * scale_mul;
        let mut ring = SpriteDraw::new(
            SpriteId::CircleGlow,
            [center.x as f32, center.y as f32],
            [r, r],
            0.0,
            if is_break {
                [1.0, 0.70, 0.22, (1.0 - cp) * 0.85]
            } else {
                [1.0, 0.97, 0.40, (1.0 - cp) * 0.78]
            },
        );
        ring.flags = FLAG_ADDITIVE_GLOW;
        fx_layer.push(ring);
    }

    // 2. 双层 8 颗四角闪星（内环 4 颗空心 + 外环 4 颗实心，真加法发光）
    let base_rot = [-45.0_f32, -22.5, 0.0, 22.5, 45.0][seed_id % 5].to_radians();
    let p = (t / TOUCH_FX_DURATION as f32).clamp(0.0, 1.0);
    let inner_r = (0.082 + 0.048 * p) * scale_mul;
    let outer_r = (0.132 + 0.108 * p) * scale_mul;
    let col = if is_break {
        [1.0, 0.72, 0.24, fade * 0.92]
    } else {
        [0.98, 0.92, 0.39, fade * 0.92]
    };

    for k in 0..4 {
        let a_in = base_rot + (k as f32) * FRAC_PI_2 as f32;
        let p_in = [
            center.x as f32 + a_in.cos() * inner_r,
            center.y as f32 + a_in.sin() * inner_r,
        ];
        let mut sp1 = SpriteDraw::new(
            SpriteId::TouchEffPart1,
            p_in,
            [0.046 * scale_mul, 0.046 * scale_mul],
            a_in,
            col,
        );
        sp1.flags = FLAG_LUMA_TO_ALPHA | FLAG_ADDITIVE_GLOW;
        fx_layer.push(sp1);

        let a_out = base_rot + FRAC_PI_4 as f32 + (k as f32) * FRAC_PI_2 as f32;
        let p_out = [
            center.x as f32 + a_out.cos() * outer_r,
            center.y as f32 + a_out.sin() * outer_r,
        ];
        let mut sp2 = SpriteDraw::new(
            SpriteId::TouchEffPart2,
            p_out,
            [0.062 * scale_mul, 0.062 * scale_mul],
            a_out,
            col,
        );
        sp2.flags = FLAG_LUMA_TO_ALPHA | FLAG_ADDITIVE_GLOW;
        fx_layer.push(sp2);
    }

    // 3. TouchJust 瞬间星辉
    if elapsed <= 0.18 {
        let jp = (elapsed / 0.18) as f32;
        let sz = (0.085 + 0.055 * jp) * scale_mul;
        let mut tj = SpriteDraw::new(
            SpriteId::TouchJust,
            [center.x as f32, center.y as f32],
            [sz, sz],
            0.0,
            [1.0, 1.0, 1.0, (1.0 - jp) * 0.88],
        );
        tj.flags = FLAG_ADDITIVE_GLOW;
        text_layer.push(tj);
    }
}

/// 官机花火 Hanabi (`f` 修饰符) 完整多层烟花绽放（彩色 16 瓣烟花 + 内圆扩散挖空 + 真加法糖果星粒，零灰底圆饼）。
pub fn emit_hanabi_firework(
    fx_layer: &mut Vec<SpriteDraw>,
    center: Vec2,
    elapsed: f64,
    scale_mul: f32,
    seed_id: usize,
) {
    let t = elapsed as f32;
    let scale = sample_linear_curve(
        &[
            (0.0, 0.02),
            (0.070, 0.36),
            (0.115, 0.72),
            (0.160, 0.93),
            (0.200, 1.00),
            (0.245, 1.06),
            (1.10, 1.06),
        ],
        t,
    );
    let alpha = sample_linear_curve(
        &[
            (0.0, 0.0),
            (0.070, 0.14),
            (0.115, 0.50),
            (0.165, 0.76),
            (0.265, 0.86),
            (0.780, 0.80),
            (0.930, 0.46),
            (1.030, 0.14),
            (1.10, 0.0),
        ],
        t,
    );
    let hole = sample_linear_curve(
        &[
            (0.0, -0.50),
            (0.795, -0.50),
            (0.840, -0.20),
            (0.900, 0.16),
            (0.965, 0.52),
            (1.045, 0.95),
            (1.090, 1.12),
        ],
        t,
    );
    let rot = (t * 35.0_f32.to_radians()) + (seed_id as f32 * 0.41);

    // 1. 彩色 16 瓣主烟花（`Firework.png` 透明底 + 内圆扩散挖空 + 真加法辉光）
    if alpha > 0.008 {
        let sz = 0.58 * scale * scale_mul;
        let mut fw = SpriteDraw::new(
            SpriteId::FireworkColor,
            [center.x as f32, center.y as f32],
            [sz, sz],
            rot,
            [1.0, 1.0, 1.0, alpha * 0.76],
        );
        fw.flags = FLAG_FIREWORK_HOLE | FLAG_ADDITIVE_GLOW;
        fw.extra[0] = hole;
        fx_layer.push(fw);
    }

    // 2. 20 颗糖果色闪耀星粒（柔和放射减速 + 闪烁，真加法辉光）
    if t <= 0.95 {
        const PALETTE: [[f32; 3]; 5] = [
            [1.00, 0.55, 0.78],
            [1.00, 0.88, 0.40],
            [0.42, 0.92, 1.00],
            [0.55, 1.00, 0.72],
            [0.78, 0.65, 1.00],
        ];
        let pt = t / 0.95;
        let ease = 1.0 - (1.0 - pt).powi(3);
        let p_alpha = ((1.0 - pt).powf(1.3) * (pt * 10.0).min(1.0)) * 0.82;
        for k in 0..20usize {
            let h = ((seed_id.wrapping_mul(31) ^ k.wrapping_mul(131)) % 100) as f32 / 100.0;
            let ring_mul = if k % 2 == 0 { 1.0 } else { 0.62 };
            let ang = (k as f32 / 20.0) * TAU as f32 + (h - 0.5) * 0.20;
            let dist = (0.05 + (0.48 * ring_mul + h * 0.12) * ease) * scale_mul;
            let px = center.x as f32 + ang.cos() * dist;
            let py = center.y as f32 + ang.sin() * dist;
            let twinkle = 0.65 + 0.35 * ((t * 20.0 + k as f32 * 1.7).sin());
            let sz = (0.026 + 0.014 * h) * scale_mul * (1.0 - 0.35 * pt) * twinkle;
            let c = PALETTE[k % PALETTE.len()];
            let mut st = SpriteDraw::new(
                SpriteId::StarWhite,
                [px, py],
                [sz, sz],
                t * 4.0 + k as f32,
                [c[0], c[1], c[2], p_alpha * twinkle],
            );
            st.flags = FLAG_ADDITIVE_GLOW;
            fx_layer.push(st);
        }
    }
}

/// Slide 完成终点 `JUST` 判定横幅（区分直线 / 弧线 / Wifi，底部自动正立）。
pub fn emit_slide_just_banner(
    text_layer: &mut Vec<SpriteDraw>,
    track: &SlideTrack,
    paths: &[SampledPath],
    elapsed: f64,
    scale_mul: f32,
) {
    let Some(path) = paths.first() else {
        return;
    };
    let (end_pos, end_dir) = path.sample(1.0);
    let p = (elapsed / SLIDE_JUST_DURATION) as f32;
    let pop = if p < 0.16 {
        0.72 + (p / 0.16) * 0.32
    } else {
        1.04 - ((p - 0.16) / 0.84) * 0.06
    };
    let alpha = if p < 0.62 {
        1.0
    } else {
        ((1.0 - p) / 0.38).clamp(0.0, 1.0)
    };

    let (spr, hw, hh) = if track.is_wifi() {
        let s = if end_pos.y < 0.0 {
            SpriteId::JustWifiU
        } else {
            SpriteId::JustWifiD
        };
        (s, 0.30 * scale_mul * pop, 0.086 * scale_mul * pop)
    } else {
        let is_curved = track.segments.last().is_some_and(|seg| {
            matches!(
                seg.shape,
                SlideShape::ShortArc
                    | SlideShape::ArcLeft
                    | SlideShape::ArcRight
                    | SlideShape::LoopP
                    | SlideShape::LoopQ
                    | SlideShape::BigLoopP
                    | SlideShape::BigLoopQ
                    | SlideShape::SpiralLeft
                    | SlideShape::SpiralRight
            )
        });
        let right_side = end_pos.x >= 0.0;
        let s = match (is_curved, right_side) {
            (true, true) => SpriteId::JustCurvR,
            (true, false) => SpriteId::JustCurvL,
            (false, true) => SpriteId::JustStrR,
            (false, false) => SpriteId::JustStrL,
        };
        (s, 0.22 * scale_mul * pop, 0.075 * scale_mul * pop)
    };

    let banner_pos = end_pos.scale(0.80);
    let rot = if track.is_wifi() {
        let a = end_dir.angle();
        if end_pos.y > 0.0 {
            (a - FRAC_PI_2) as f32
        } else {
            (a + FRAC_PI_2) as f32
        }
    } else {
        let a = end_pos.angle();
        if end_pos.y > 0.15 {
            (a - FRAC_PI_2) as f32
        } else {
            (a + FRAC_PI_2) as f32
        }
    };

    text_layer.push(SpriteDraw::new(
        spr,
        [banner_pos.x as f32, banner_pos.y as f32],
        [hw, hh],
        rot,
        [1.0, 1.0, 1.0, alpha],
    ));
}
