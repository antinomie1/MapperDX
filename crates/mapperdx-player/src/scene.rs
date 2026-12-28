//! 真实精灵图谱面帧求值引擎（输出 `SpriteDraw` 批次，彻底告别代码硬画假音符）。

use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use mapperdx_muri::MuriReport;
use mapperdx_simai::geometry::{
    SampledPath, Vec2, button_angle_rad, button_pos, d_button_pos, de_angle_rad, pad_center,
    pad_radius, sample_slide_track,
};
use mapperdx_simai::{
    AlphaDisplayEventKind, AlphaEffectKind, AlphaEffectMode, Chart, NoteKind, SubtitleStyle,
};

use crate::config::{JudgeLineStyle, PlayerConfig};
use crate::skin::SpriteId;

/// 外部游戏前端（如类 AstroDX 玩法模式）可注入的实时判定状态。
#[derive(Debug, Clone, Default)]
pub struct GameplayState {
    pub judged_notes: HashSet<usize>,
    pub live_combo: Option<u32>,
    pub live_achievement: Option<f64>,
}

/// 预编译缓存后的谱面（预先采样全部 Slide 路径，热路径微秒级求值）。
#[derive(Debug, Clone)]
pub struct PreparedChart {
    pub chart: Chart,
    pub slide_paths: Vec<Vec<Vec<SampledPath>>>,
    pub total_score_notes: u32,
}

impl PreparedChart {
    pub fn new(chart: Chart) -> Self {
        let mut slide_paths = Vec::with_capacity(chart.notes.len());
        let mut total_score_notes = 0u32;

        for note in &chart.notes {
            if note.counts_for_score() {
                match note.kind {
                    NoteKind::Slide => {
                        if !note.is_slide_no_head {
                            total_score_notes += 1;
                        }
                        total_score_notes += note.slides.iter().filter(|s| !s.is_mine).count() as u32;
                    }
                    NoteKind::NoiseZone => {}
                    _ => total_score_notes += 1,
                }
            }
            if note.kind == NoteKind::Slide {
                let tracks = note
                    .slides
                    .iter()
                    .map(sample_slide_track)
                    .collect::<Vec<_>>();
                slide_paths.push(tracks);
            } else {
                slide_paths.push(Vec::new());
            }
        }

        Self {
            chart,
            slide_paths,
            total_score_notes,
        }
    }
}

/// 单个纹理精灵绘制指令（归一化盘面坐标：圆心 `(0,0)`，判定圈半径 `1.0`，Y 向下）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteDraw {
    pub sprite: SpriteId,
    pub pos: [f32; 2],
    /// 半宽、半高（归一化半径单位）
    pub half_size: [f32; 2],
    /// 顺时针旋转角（弧度）
    pub rotation: f32,
    /// 精灵内部子 UV 裁切 `[u_min, v_min, u_max, v_max]`（默认 `[0, 0, 1, 1]`，Hold 3-slice 切分使用）
    pub uv_sub: [f32; 4],
    /// 叠加染色与透明度
    pub tint: [f32; 4],
    /// 附加标志：bit0 = 圆形裁切（用于无理垫片/噪域），bit1 = 加法发光（EX 光晕）
    pub flags: u32,
}

impl SpriteDraw {
    fn full(sprite: SpriteId, pos: [f32; 2], half_size: [f32; 2], rotation: f32, tint: [f32; 4]) -> Self {
        Self {
            sprite,
            pos,
            half_size,
            rotation,
            uv_sub: [0.0, 0.0, 1.0, 1.0],
            tint,
            flags: 0,
        }
    }
}

/// 当前帧活跃 Alpha 画面后处理滤镜状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostEffectState {
    pub brightness: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub hue_deg: f32,
    pub flash: f32,
    pub vignette: f32,
    pub vignette_soft: bool,
    pub invert: f32,
    pub posterize: f32,
    pub pixelate: f32,
    pub radial_blur: f32,
    pub ripple: f32,
    pub lens_distort: f32,
    pub split: f32,
    pub kaleidoscope_deg: f32,
    pub kaleidoscope_active: bool,
    pub glitch: f32,
    pub tv_noise: f32,
    pub shatter: f32,
    pub bloom: f32,
    pub tint_color: [f32; 4],
    pub tint_strength: f32,
    pub zoom: f32,
    pub rotate_deg: f32,
    pub flip_x: bool,
    pub move_xy: [f32; 2],
    pub shake_xy: [f32; 2],
}

impl Default for PostEffectState {
    fn default() -> Self {
        Self {
            brightness: 1.0,
            saturation: 1.0,
            contrast: 1.0,
            hue_deg: 0.0,
            flash: 0.0,
            vignette: 0.0,
            vignette_soft: true,
            invert: 0.0,
            posterize: 0.0,
            pixelate: 0.0,
            radial_blur: 0.0,
            ripple: 0.0,
            lens_distort: 0.0,
            split: 0.0,
            kaleidoscope_deg: 0.0,
            kaleidoscope_active: false,
            glitch: 0.0,
            tv_noise: 0.0,
            shatter: 0.0,
            bloom: 0.0,
            tint_color: [1.0, 1.0, 1.0, 0.0],
            tint_strength: 0.0,
            zoom: 1.0,
            rotate_deg: 0.0,
            flip_x: false,
            move_xy: [0.0, 0.0],
            shake_xy: [0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSubtitle {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub color: [f32; 4],
    pub alpha: f32,
    pub origin_center: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HudSnapshot {
    pub time_sec: f64,
    pub combo: u32,
    pub total_notes: u32,
    pub achievement_pct: f64,
    pub dx_score: u32,
    pub current_bpm: f64,
    pub current_hs: f64,
}

/// 单帧完整求值结果（纯纹理精灵批次 + Alpha 后处理状态 + 字幕 + HUD）。
#[derive(Debug, Clone)]
pub struct FrameScene {
    pub time_sec: f64,
    pub background_color: [f32; 4],
    pub background_dim: f32,
    pub sprites: Vec<SpriteDraw>,
    pub post_effects: PostEffectState,
    pub subtitles: Vec<ActiveSubtitle>,
    pub hud: HudSnapshot,
}

/// 核心求值入口：按 MiaCode / MajdataViewAlpha 精确层序与贴图比例生成单帧精灵批次。
pub fn evaluate_scene(
    prepared: &PreparedChart,
    time_sec: f64,
    cfg: &PlayerConfig,
    muri: Option<&MuriReport>,
    gameplay: Option<&GameplayState>,
) -> FrameScene {
    let chart = &prepared.chart;
    let mut sprites = Vec::with_capacity(256);

    // 1. 解析 Alpha 显示控制状态
    let mut judge_ring_tint = [1.0_f32, 1.0, 1.0, 0.94];
    let mut judge_style = cfg.judge_line_style;
    let mut judge_expand_deg = 0.0_f32;
    let mut inner_brightness = 1.0_f32;

    if cfg.enable_alpha_effects && chart.alpha_enabled {
        for ev in &chart.alpha_display_events {
            if ev.time_sec > time_sec {
                break;
            }
            match &ev.kind {
                AlphaDisplayEventKind::JudgeLineColor { color, .. } => judge_ring_tint = *color,
                AlphaDisplayEventKind::JudgeLineStyle { style_id, .. } => {
                    judge_style = match style_id {
                        0 => JudgeLineStyle::Hidden,
                        2 => JudgeLineStyle::SensorArea,
                        3 => JudgeLineStyle::Magical,
                        _ => JudgeLineStyle::Default,
                    };
                }
                AlphaDisplayEventKind::JudgeLineExpand {
                    enabled,
                    transition_sec,
                    clockwise,
                } => {
                    let frac = if *transition_sec > 1e-4 {
                        ((time_sec - ev.time_sec) / *transition_sec).clamp(0.0, 1.0) as f32
                    } else {
                        1.0
                    };
                    let dir = if *clockwise { 1.0 } else { -1.0 };
                    judge_expand_deg = if *enabled { 22.5 * frac * dir } else { 0.0 };
                }
                AlphaDisplayEventKind::InnerBrightness { value, .. } => {
                    inner_brightness = *value;
                }
                _ => {}
            }
        }
    }

    // 2. 真实圆形盘面暗化底盘 + `outline.png` + 可选 `judge_area.png`
    sprites.push(SpriteDraw {
        sprite: SpriteId::WhitePixel,
        pos: [0.0, 0.0],
        half_size: [1.01, 1.01],
        rotation: 0.0,
        uv_sub: [0.0, 0.0, 1.0, 1.0],
        tint: [
            0.03,
            0.035,
            0.055,
            (cfg.background_dim + (1.0 - inner_brightness) * 0.5).clamp(0.15, 0.96),
        ],
        flags: 1, // 圆形盘面遮罩
    });

    if judge_style != JudgeLineStyle::Hidden {
        if cfg.show_touch_grid || judge_style == JudgeLineStyle::SensorArea {
            sprites.push(SpriteDraw::full(
                SpriteId::JudgeArea,
                [0.0, 0.0],
                [1.015, 1.015],
                0.0,
                [1.0, 1.0, 1.0, 0.42],
            ));
        }
        sprites.push(SpriteDraw::full(
            SpriteId::Outline,
            [0.0, 0.0],
            [1.015, 1.015],
            0.0,
            judge_ring_tint,
        ));
        if judge_expand_deg.abs() > 0.1 {
            sprites.push(SpriteDraw::full(
                SpriteId::Outline,
                [0.0, 0.0],
                [1.045, 1.045],
                judge_expand_deg.to_radians(),
                [1.0, 1.0, 1.0, 0.65],
            ));
        }
    }

    // 3. 可选无理垫片覆盖层
    if cfg.show_muri_overlay
        && let Some(report) = muri
    {
        for w in &report.pad_windows {
            if w.start_sec > time_sec + 0.02 {
                break;
            }
            if w.end_sec >= time_sec - 0.02 {
                let c = pad_center(w.pad);
                let r = pad_radius(w.pad) as f32 * 0.88;
                let col = if w.is_muri_conflict {
                    [1.0, 0.16, 0.22, 0.55]
                } else {
                    [0.20, 0.82, 0.95, 0.24]
                };
                sprites.push(SpriteDraw {
                    sprite: SpriteId::WhitePixel,
                    pos: [c.x as f32, c.y as f32],
                    half_size: [r, r],
                    rotation: 0.0,
                    uv_sub: [0.0, 0.0, 1.0, 1.0],
                    tint: col,
                    flags: 1,
                });
            }
        }
    }

    let base_ring_approach = cfg.ring_approach_sec();
    let base_touch_approach = cfg.touch_approach_sec();
    let note_scale = cfg.note_scale.clamp(0.6, 1.5);
    let ring_r_spawn = 0.255_f64;

    // 4. 分层收集真实精灵批次（严格匹配街机与 MajdataViewAlpha 视觉层序）
    let mut noise_layer = Vec::new();
    let mut slide_layer = Vec::new();
    let mut touch_layer = Vec::new();
    let mut hold_layer = Vec::new();
    let mut tap_layer = Vec::new();
    let mut star_layer = Vec::new();
    let mut judge_layer = Vec::new();

    let mut auto_combo = 0u32;

    for (ni, note) in chart.notes.iter().enumerate() {
        let is_judged = gameplay.is_some_and(|g| g.judged_notes.contains(&note.id));

        if note.counts_for_score() {
            match note.kind {
                NoteKind::Slide => {
                    if !note.is_slide_no_head && note.time_sec <= time_sec {
                        auto_combo += 1;
                    }
                    for tr in &note.slides {
                        if !tr.is_mine && tr.end_time(note.time_sec) <= time_sec {
                            auto_combo += 1;
                        }
                    }
                }
                NoteKind::Hold | NoteKind::TouchHold => {
                    if note.end_time_sec() <= time_sec {
                        auto_combo += 1;
                    }
                }
                NoteKind::Tap | NoteKind::Touch => {
                    if note.time_sec <= time_sec {
                        auto_combo += 1;
                    }
                }
                NoteKind::NoiseZone => {}
            }
        }

        let eff_hs = (note.hs * note.alpha_visual.sv).abs().max(0.05);
        let ring_approach = base_ring_approach / eff_hs;
        let touch_approach = base_touch_approach / eff_hs;
        let alpha_mul = note.alpha_visual.alpha;
        let scale_mul =
            note_scale * 0.5 * (note.alpha_visual.scale[0] + note.alpha_visual.scale[1]);
        let tint_rgb = note.alpha_visual.color.unwrap_or([1.0, 1.0, 1.0, 1.0]);

        match note.kind {
            NoteKind::NoiseZone => {
                if !cfg.enable_alpha_effects || !chart.alpha_enabled {
                    continue;
                }
                let Some(pad) = note.touch_pad else { continue };
                let warn_start = note.time_sec - touch_approach;
                let active_end = note.time_sec + note.hold_sec.max(0.10);
                if time_sec < warn_start || time_sec > active_end + 0.12 {
                    continue;
                }
                let c = pad_center(pad);
                let r = pad_radius(pad) as f32 * scale_mul;
                let is_active = time_sec >= note.time_sec;
                let pulse = 0.78 + 0.22 * ((time_sec * 18.0).sin() as f32);
                let col = note.alpha_visual.color.unwrap_or(if is_active {
                    [1.0, 0.14, 0.24, 0.72]
                } else {
                    [0.95, 0.28, 0.22, 0.30]
                });
                noise_layer.push(SpriteDraw {
                    sprite: SpriteId::WhitePixel,
                    pos: [c.x as f32, c.y as f32],
                    half_size: [r, r],
                    rotation: 0.0,
                    uv_sub: [0.0, 0.0, 1.0, 1.0],
                    tint: [col[0], col[1], col[2], col[3] * pulse * alpha_mul],
                    flags: 1,
                });
            }

            NoteKind::Tap => {
                let dt = note.time_sec - time_sec;
                if (-0.22..=0.0).contains(&dt) {
                    let p = if note.is_d_lane {
                        d_button_pos(note.lane)
                    } else {
                        button_pos(note.lane)
                    };
                    let prog = (-dt / 0.22) as f32;
                    let judge_p = p.scale(0.76);
                    let ang = p.angle() as f32 + FRAC_PI_2 as f32;
                    let spr = if note.is_break {
                        SpriteId::JudgeBreak
                    } else {
                        SpriteId::JudgePerfect
                    };
                    judge_layer.push(SpriteDraw::full(
                        spr,
                        [judge_p.x as f32, judge_p.y as f32],
                        [0.18 * scale_mul, 0.066 * scale_mul],
                        ang,
                        [1.0, 1.0, 1.0, (1.0 - prog) * 0.92],
                    ));
                }
                if is_judged || dt < -0.02 || dt > ring_approach * 1.12 {
                    continue;
                }
                let raw_t = (1.0 - dt / ring_approach).clamp(0.0, 1.05);
                let appear = (raw_t / 0.20).clamp(0.0, 1.0) as f32;
                let spawn_r = note
                    .alpha_visual
                    .spawn_radius
                    .map(|r| r / 4.8)
                    .unwrap_or(ring_r_spawn);
                let dest_r = note
                    .alpha_visual
                    .destroy_radius
                    .map(|r| r / 4.8)
                    .unwrap_or(1.0);
                let rad = spawn_r + (dest_r - spawn_r) * raw_t;
                let ang = if note.is_d_lane {
                    de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                let pos = Vec2::from_polar(rad, ang);
                let half_r = 0.128 * scale_mul * (0.42 + 0.58 * appear);
                let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], appear * alpha_mul];

                if note.is_force_star {
                    let spr = if note.is_mine {
                        SpriteId::StarMine
                    } else if note.is_break {
                        SpriteId::StarBreak
                    } else if note.is_each {
                        SpriteId::StarEach
                    } else {
                        SpriteId::Star
                    };
                    let rot = (time_sec * 4.2) as f32;
                    if note.is_ex {
                        let mut ex = SpriteDraw::full(
                            SpriteId::StarEx,
                            [pos.x as f32, pos.y as f32],
                            [half_r * 1.08, half_r * 1.08],
                            rot,
                            [1.0, 1.0, 1.0, appear * alpha_mul],
                        );
                        ex.flags = 2;
                        star_layer.push(ex);
                    }
                    star_layer.push(SpriteDraw::full(
                        spr,
                        [pos.x as f32, pos.y as f32],
                        [half_r, half_r],
                        rot,
                        tint,
                    ));
                } else {
                    let spr = if note.is_mine {
                        SpriteId::TapMine
                    } else if note.is_break {
                        SpriteId::TapBreak
                    } else if note.is_each {
                        SpriteId::TapEach
                    } else {
                        SpriteId::Tap
                    };
                    let rot = (ang + FRAC_PI_2) as f32 + note.alpha_visual.angle_deg.to_radians();
                    if note.is_ex {
                        let mut ex = SpriteDraw::full(
                            SpriteId::TapEx,
                            [pos.x as f32, pos.y as f32],
                            [half_r * 1.08, half_r * 1.08],
                            rot,
                            [1.0, 1.0, 1.0, appear * alpha_mul],
                        );
                        ex.flags = 2;
                        tap_layer.push(ex);
                    }
                    tap_layer.push(SpriteDraw::full(
                        spr,
                        [pos.x as f32, pos.y as f32],
                        [half_r, half_r],
                        rot,
                        tint,
                    ));
                }
            }

            NoteKind::Hold => {
                let end_t = note.time_sec + note.hold_sec;
                let dt_head = note.time_sec - time_sec;
                let dt_tail = end_t - time_sec;
                if dt_tail < -0.18 || dt_head > ring_approach * 1.12 {
                    continue;
                }
                let ang = if note.is_d_lane {
                    de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                if dt_tail <= 0.0 {
                    continue;
                }
                let head_prog = (1.0 - dt_head / ring_approach).clamp(0.0, 1.0);
                let tail_prog = (1.0 - dt_tail / ring_approach).clamp(0.0, 1.0);
                let head_r = ring_r_spawn + (1.0 - ring_r_spawn) * head_prog;
                let tail_r = ring_r_spawn + (1.0 - ring_r_spawn) * tail_prog;
                let appear = (head_prog / 0.20).clamp(0.0, 1.0) as f32;
                let holding = dt_head <= 0.0;

                let spr = if note.is_mine {
                    SpriteId::HoldMine
                } else if note.is_break {
                    if holding {
                        SpriteId::HoldBreakOn
                    } else {
                        SpriteId::HoldBreak
                    }
                } else if note.is_each {
                    if holding {
                        SpriteId::HoldEachOn
                    } else {
                        SpriteId::HoldEach
                    }
                } else if holding {
                    SpriteId::HoldOn
                } else {
                    SpriteId::Hold
                };

                let half_w = 0.125 * scale_mul * (0.45 + 0.55 * appear);
                let rot = (ang + FRAC_PI_2) as f32;
                let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], appear * alpha_mul];

                // 真实 3-slice Hold 拼接：头帽 + 拉伸中段 + 尾帽（零拉伸变形！）
                push_hold_3slice(&mut hold_layer, spr, ang, head_r, tail_r, half_w, rot, tint, 0);
                if note.is_ex {
                    push_hold_3slice(
                        &mut hold_layer,
                        SpriteId::HoldEx,
                        ang,
                        head_r,
                        tail_r,
                        half_w * 1.04,
                        rot,
                        [1.0, 1.0, 1.0, appear * alpha_mul],
                        2,
                    );
                }
            }

            NoteKind::Touch | NoteKind::TouchHold => {
                let Some(pad) = note.touch_pad else { continue };
                let center = pad_center(pad);
                let dt_head = note.time_sec - time_sec;
                let end_t = note.end_time_sec();
                let dt_tail = end_t - time_sec;

                if dt_tail < -0.22 || dt_head > touch_approach {
                    continue;
                }
                if dt_tail <= 0.0 {
                    let prog = (-dt_tail / 0.22).clamp(0.0, 1.0) as f32;
                    let sz = (if note.is_hanabi { 0.34 } else { 0.19 }) * scale_mul * (0.7 + 0.5 * prog);
                    judge_layer.push(SpriteDraw::full(
                        SpriteId::JudgePerfect,
                        [center.x as f32, center.y as f32],
                        [sz, sz * 0.37],
                        0.0,
                        [1.0, 1.0, 1.0, (1.0 - prog) * 0.90],
                    ));
                    continue;
                }

                let approach_prog = (1.0 - dt_head / touch_approach).clamp(0.0, 1.0) as f32;
                let fade = (approach_prog / 0.25).clamp(0.0, 1.0);
                let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], fade * alpha_mul];

                // 中心定位点
                let pt_spr = if note.is_break {
                    SpriteId::TouchBreakPoint
                } else if note.is_each {
                    SpriteId::TouchPointEach
                } else {
                    SpriteId::TouchPoint
                };
                touch_layer.push(SpriteDraw::full(
                    pt_spr,
                    [center.x as f32, center.y as f32],
                    [0.032 * scale_mul, 0.032 * scale_mul],
                    0.0,
                    tint,
                ));

                // 4 片真实花瓣沿 4 个正交方向向中心收敛（touch.png / touchhold_0..3.png 尖端朝上）
                let petal_dist = (0.195 * (1.0 - approach_prog) + 0.068) * scale_mul;
                let petal_w = 0.095 * scale_mul;
                let petal_h = 0.070 * scale_mul;

                for k in 0..4u8 {
                    let dir_ang = (k as f64) * FRAC_PI_2;
                    let offset = Vec2::from_polar(petal_dist as f64, dir_ang);
                    let pos = center.add(offset);
                    // 原始贴图尖端朝 -Y（上），顺时针旋转 dir_ang - PI/2 使尖端严格指向圆心
                    let rot = (dir_ang - FRAC_PI_2) as f32;
                    let spr = if note.kind == NoteKind::TouchHold {
                        if note.is_mine {
                            SpriteId::TouchHoldMine(k)
                        } else if note.is_break {
                            SpriteId::TouchHoldBreak(k)
                        } else {
                            SpriteId::TouchHold(k)
                        }
                    } else if note.is_mine {
                        SpriteId::TouchMine
                    } else if note.is_break {
                        SpriteId::TouchBreak
                    } else if note.is_each {
                        SpriteId::TouchEach
                    } else {
                        SpriteId::Touch
                    };
                    touch_layer.push(SpriteDraw::full(
                        spr,
                        [pos.x as f32, pos.y as f32],
                        [petal_w, petal_h],
                        rot,
                        tint,
                    ));
                }

                // TouchHold 外框环
                if note.kind == NoteKind::TouchHold {
                    let b_spr = if note.is_mine {
                        SpriteId::TouchHoldBorderMine
                    } else if note.is_break {
                        SpriteId::TouchHoldBreakBorder
                    } else {
                        SpriteId::TouchHoldBorder
                    };
                    let b_sz = 0.165 * scale_mul;
                    touch_layer.push(SpriteDraw::full(
                        b_spr,
                        [center.x as f32, center.y as f32],
                        [b_sz, b_sz],
                        if dt_head <= 0.0 {
                            ((time_sec - note.time_sec) * 3.0) as f32
                        } else {
                            0.0
                        },
                        tint,
                    ));
                } else if note.is_hanabi {
                    let b_spr = if note.is_break {
                        SpriteId::TouchBreakBorder2
                    } else if note.is_each {
                        SpriteId::TouchBorder2Each
                    } else {
                        SpriteId::TouchBorder2
                    };
                    let b_sz = (0.145 + 0.05 * (1.0 - approach_prog)) * scale_mul;
                    touch_layer.push(SpriteDraw::full(
                        b_spr,
                        [center.x as f32, center.y as f32],
                        [b_sz, b_sz],
                        0.0,
                        [tint[0], tint[1], tint[2], tint[3] * 0.78],
                    ));
                }
            }

            NoteKind::Slide => {
                // 4A. 星星头（真实 star.png / star_double.png / star_each / star_break + star_ex）
                let dt_head = note.time_sec - time_sec;
                let is_double = note.slides.len() >= 2;
                if !note.is_slide_no_head
                    && !is_judged
                    && dt_head >= -0.02
                    && dt_head <= ring_approach * 1.12
                {
                    let raw_t = (1.0 - dt_head / ring_approach).clamp(0.0, 1.04);
                    let appear = (raw_t / 0.20).clamp(0.0, 1.0) as f32;
                    let rad = ring_r_spawn + (1.0 - ring_r_spawn) * raw_t;
                    let ang = if note.is_d_lane {
                        de_angle_rad(note.lane)
                    } else {
                        button_angle_rad(note.lane)
                    };
                    let pos = Vec2::from_polar(rad, ang);
                    let half_r = 0.138 * scale_mul * (0.42 + 0.58 * appear);
                    let spin = if note.is_fake_rotate {
                        8.5
                    } else {
                        note.slides
                            .first()
                            .map(|s| (TAU / s.duration_sec.max(0.30)).min(10.0))
                            .unwrap_or(3.0)
                    };
                    let rot = (time_sec * spin) as f32;
                    let spr = select_star_sprite(note.is_mine, note.is_break, note.is_each, is_double);
                    let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], appear * alpha_mul];

                    if note.is_ex {
                        let ex_spr = if is_double {
                            SpriteId::StarExDouble
                        } else {
                            SpriteId::StarEx
                        };
                        let mut ex = SpriteDraw::full(
                            ex_spr,
                            [pos.x as f32, pos.y as f32],
                            [half_r * 1.08, half_r * 1.08],
                            rot,
                            [1.0, 1.0, 1.0, appear * alpha_mul],
                        );
                        ex.flags = 2;
                        star_layer.push(ex);
                    }
                    star_layer.push(SpriteDraw::full(
                        spr,
                        [pos.x as f32, pos.y as f32],
                        [half_r, half_r],
                        rot,
                        tint,
                    ));
                }

                // 4B. 真实 Slide 箭头贴图与 Wifi 11 级扇形贴图 + 沿轨运动引导星
                let tracks_paths = &prepared.slide_paths[ni];
                for (ti, track) in note.slides.iter().enumerate() {
                    let t_start = track.start_time(note.time_sec);
                    let t_end = track.end_time(note.time_sec);
                    let track_appear_t = if note.is_slide_sudden {
                        note.time_sec
                    } else {
                        note.time_sec - ring_approach * 0.85
                    };
                    if time_sec < track_appear_t || time_sec > t_end + 0.16 {
                        continue;
                    }
                    if time_sec >= t_end {
                        continue;
                    }

                    let fade_in = ((time_sec - track_appear_t) / 0.18).clamp(0.0, 1.0) as f32;
                    let slide_prog = if time_sec <= t_start {
                        0.0
                    } else if track.duration_sec > 1e-4 {
                        ((time_sec - t_start) / track.duration_sec).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };

                    let track_tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], fade_in * alpha_mul * 0.94];
                    let Some(paths) = tracks_paths.get(ti) else {
                        continue;
                    };

                    if track.is_wifi() {
                        // 使用真实 wifi_0.png .. wifi_10.png 扇形分段贴图
                        let center_path = &paths[0];
                        let (p0, _) = center_path.sample(0.0);
                        let (p1, _) = center_path.sample(1.0);
                        let axis = p1.sub(p0);
                        let dir_ang = axis.angle();
                        // wifi_*.png 扇形窄端朝上(-Y)，向终点展开 -> 旋转 dir_ang - PI/2
                        let rot = (dir_ang - FRAC_PI_2) as f32;
                        for k in 0..=10u8 {
                            let u = (k as f64 + 0.9) / 12.6;
                            if u < slide_prog {
                                continue;
                            }
                            let pos = p0.lerp(p1, u);
                            let spr = if track.is_mine || note.is_mine {
                                SpriteId::WifiMine(k)
                            } else if track.is_break {
                                SpriteId::WifiBreak(k)
                            } else if note.is_each || is_double {
                                SpriteId::WifiEach(k)
                            } else {
                                SpriteId::Wifi(k)
                            };
                            // 比例严格贴合判定圈内扇形展开
                            let w_norm = (0.090 + (k as f32) * 0.043) * scale_mul;
                            let h_norm = (0.056 + (k as f32) * 0.020) * scale_mul;
                            slide_layer.push(SpriteDraw::full(
                                spr,
                                [pos.x as f32, pos.y as f32],
                                [w_norm, h_norm],
                                rot,
                                track_tint,
                            ));
                        }
                    } else {
                        let arrow_spr = if track.is_mine || note.is_mine {
                            SpriteId::SlideMine
                        } else if track.is_break {
                            SpriteId::SlideBreak
                        } else if note.is_each || is_double {
                            SpriteId::SlideEach
                        } else {
                            SpriteId::Slide
                        };
                        let path = &paths[0];
                        let spacing = 0.125_f64;
                        let count = ((path.total_len / spacing).ceil() as usize).clamp(4, 38);
                        for k in 1..count {
                            let u = k as f64 / count as f64;
                            if u < slide_prog {
                                continue;
                            }
                            let (pos, dir) = path.sample(u);
                            // slide.png 原始箭头朝左(-X)，旋转 dir.angle() + PI 指向行进方向
                            slide_layer.push(SpriteDraw::full(
                                arrow_spr,
                                [pos.x as f32, pos.y as f32],
                                [0.064 * scale_mul, 0.086 * scale_mul],
                                (dir.angle() + PI) as f32,
                                track_tint,
                            ));
                        }
                    }

                    // 沿轨运动引导星（Wifi 三星齐发）
                    if time_sec >= note.time_sec {
                        let grow = if time_sec < t_start && track.wait_sec > 1e-4 {
                            0.45 + 0.55 * ((time_sec - note.time_sec) / track.wait_sec).clamp(0.0, 1.0) as f32
                        } else {
                            1.0
                        };
                        let star_spr =
                            select_star_sprite(track.is_mine || note.is_mine, track.is_break, note.is_each || is_double, false);
                        let half_r = 0.132 * scale_mul * grow;
                        for path in paths {
                            let (sp, _) = path.sample(slide_prog);
                            star_layer.push(SpriteDraw::full(
                                star_spr,
                                [sp.x as f32, sp.y as f32],
                                [half_r, half_r],
                                (time_sec * 7.5) as f32,
                                [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha_mul],
                            ));
                        }
                    }
                }
            }
        }
    }

    if !cfg.legacy_star_order {
        star_layer.reverse();
    }

    sprites.extend(noise_layer);
    sprites.extend(slide_layer);
    sprites.extend(touch_layer);
    sprites.extend(hold_layer);
    sprites.extend(tap_layer);
    sprites.extend(star_layer);
    sprites.extend(judge_layer);

    let post_effects = if cfg.enable_alpha_effects && chart.alpha_enabled {
        evaluate_post_effects(chart, time_sec)
    } else {
        PostEffectState::default()
    };

    let subtitles = if cfg.enable_alpha_effects && chart.alpha_enabled {
        evaluate_subtitles(chart, time_sec)
    } else {
        Vec::new()
    };

    let current_bpm = chart
        .bpm_changes
        .iter()
        .rev()
        .find(|b| b.time_sec <= time_sec)
        .map(|b| b.bpm)
        .or_else(|| chart.bpm_changes.first().map(|b| b.bpm))
        .unwrap_or(120.0);
    let current_hs = chart
        .hs_changes
        .iter()
        .rev()
        .find(|h| h.time_sec <= time_sec)
        .map(|h| h.hs)
        .unwrap_or(1.0);

    let combo = gameplay.and_then(|g| g.live_combo).unwrap_or(auto_combo);
    let achievement_pct = gameplay.and_then(|g| g.live_achievement).unwrap_or_else(|| {
        if prepared.total_score_notes == 0 {
            101.0
        } else {
            (combo as f64 / prepared.total_score_notes as f64) * 101.0
        }
    });

    FrameScene {
        time_sec,
        background_color: [0.035, 0.04, 0.06, 1.0],
        background_dim: cfg.background_dim,
        sprites,
        post_effects,
        subtitles,
        hud: HudSnapshot {
            time_sec,
            combo,
            total_notes: prepared.total_score_notes,
            achievement_pct,
            dx_score: combo * 3,
            current_bpm,
            current_hs,
        },
    }
}

/// 真实 3-slice Hold 绘制（头帽 0..0.30 + 均匀拉伸中段 0.30..0.70 + 尾帽 0.70..1.0）。
#[allow(clippy::too_many_arguments)]
fn push_hold_3slice(
    out: &mut Vec<SpriteDraw>,
    sprite: SpriteId,
    lane_ang: f64,
    head_r: f64,
    tail_r: f64,
    half_w: f32,
    rotation: f32,
    tint: [f32; 4],
    flags: u32,
) {
    let total_len = (head_r - tail_r).max(0.02) as f32;
    let cap_h = (half_w * 0.85).min(total_len * 0.48);
    let mid_len = (total_len - cap_h * 2.0).max(0.0);

    // 1. 头帽（靠近外圈判定线一端）
    let head_center_r = head_r - (cap_h * 0.5) as f64;
    let hp = Vec2::from_polar(head_center_r, lane_ang);
    out.push(SpriteDraw {
        sprite,
        pos: [hp.x as f32, hp.y as f32],
        half_size: [half_w, cap_h * 0.5],
        rotation,
        uv_sub: [0.0, 0.0, 1.0, 0.30],
        tint,
        flags,
    });

    // 2. 中段机身（随 Hold 长度无畸变拉伸）
    if mid_len > 0.002 {
        let mid_r = tail_r + cap_h as f64 + (mid_len * 0.5) as f64;
        let mp = Vec2::from_polar(mid_r, lane_ang);
        out.push(SpriteDraw {
            sprite,
            pos: [mp.x as f32, mp.y as f32],
            half_size: [half_w, mid_len * 0.5 + 0.002],
            rotation,
            uv_sub: [0.0, 0.30, 1.0, 0.70],
            tint,
            flags,
        });
    }

    // 3. 尾帽（靠近圆心一端）
    let tail_center_r = tail_r + (cap_h * 0.5) as f64;
    let tp = Vec2::from_polar(tail_center_r, lane_ang);
    out.push(SpriteDraw {
        sprite,
        pos: [tp.x as f32, tp.y as f32],
        half_size: [half_w, cap_h * 0.5],
        rotation,
        uv_sub: [0.0, 0.70, 1.0, 1.0],
        tint,
        flags,
    });
}

fn select_star_sprite(is_mine: bool, is_break: bool, is_each: bool, is_double: bool) -> SpriteId {
    match (is_mine, is_break, is_each, is_double) {
        (true, _, _, true) => SpriteId::StarMineDouble,
        (true, _, _, false) => SpriteId::StarMine,
        (_, true, _, true) => SpriteId::StarBreakDouble,
        (_, true, _, false) => SpriteId::StarBreak,
        (_, _, true, true) => SpriteId::StarEachDouble,
        (_, _, true, false) => SpriteId::StarEach,
        (_, _, _, true) => SpriteId::StarDouble,
        _ => SpriteId::Star,
    }
}

fn evaluate_post_effects(chart: &Chart, t: f64) -> PostEffectState {
    let mut state = PostEffectState::default();
    let mut last_stateful_val: std::collections::HashMap<AlphaEffectKind, f32> =
        std::collections::HashMap::new();

    for ev in &chart.alpha_effects {
        if ev.time_sec > t {
            break;
        }
        let elapsed = t - ev.time_sec;
        let prev = last_stateful_val.get(&ev.kind).copied().unwrap_or(0.0);
        let (val, active) = match ev.mode {
            AlphaEffectMode::StateOn { transition_sec } => {
                let frac = if transition_sec > 1e-4 {
                    (elapsed / transition_sec).clamp(0.0, 1.0) as f32
                } else {
                    1.0
                };
                let cur = prev + (ev.intensity - prev) * frac;
                if frac >= 1.0 {
                    last_stateful_val.insert(ev.kind, ev.intensity);
                }
                (cur, true)
            }
            AlphaEffectMode::StateOff { transition_sec } => {
                let frac = if transition_sec > 1e-4 {
                    (elapsed / transition_sec).clamp(0.0, 1.0) as f32
                } else {
                    1.0
                };
                let cur = prev * (1.0 - frac);
                if frac >= 1.0 {
                    last_stateful_val.insert(ev.kind, 0.0);
                }
                (cur, frac < 1.0)
            }
            AlphaEffectMode::Instant { duration_sec } => {
                if elapsed <= duration_sec {
                    (ev.intensity, true)
                } else {
                    (0.0, false)
                }
            }
            AlphaEffectMode::Envelope {
                attack_sec,
                hold_sec,
                release_sec,
            } => {
                if elapsed < attack_sec && attack_sec > 1e-4 {
                    (ev.intensity * (elapsed / attack_sec) as f32, true)
                } else if elapsed < attack_sec + hold_sec {
                    (ev.intensity, true)
                } else if elapsed < attack_sec + hold_sec + release_sec && release_sec > 1e-4 {
                    let r = 1.0 - ((elapsed - attack_sec - hold_sec) / release_sec) as f32;
                    (ev.intensity * r.clamp(0.0, 1.0), true)
                } else {
                    (0.0, false)
                }
            }
        };

        if !active && val.abs() < 1e-4 {
            continue;
        }
        match ev.kind {
            AlphaEffectKind::Brightness => state.brightness = val.clamp(0.0, 3.0),
            AlphaEffectKind::Saturation => state.saturation = val.clamp(0.0, 3.0),
            AlphaEffectKind::Contrast => state.contrast = val.clamp(0.0, 3.0),
            AlphaEffectKind::Hue => state.hue_deg = val,
            AlphaEffectKind::Flash => state.flash = val.clamp(-1.0, 1.0),
            AlphaEffectKind::Fade => state.flash = -val.clamp(0.0, 1.0),
            AlphaEffectKind::Vignette => {
                state.vignette = val.clamp(0.0, 1.0);
                state.vignette_soft = ev.flag;
            }
            AlphaEffectKind::Invert => state.invert = val.clamp(0.0, 1.0),
            AlphaEffectKind::Posterize => state.posterize = val.clamp(0.0, 1.0),
            AlphaEffectKind::Pixelate => state.pixelate = val.clamp(0.0, 1.0),
            AlphaEffectKind::RadialBlur => state.radial_blur = val.clamp(0.0, 1.0),
            AlphaEffectKind::Ripple => state.ripple = val.clamp(0.0, 1.0),
            AlphaEffectKind::LensDistort => state.lens_distort = val.clamp(-1.0, 1.0),
            AlphaEffectKind::Split => state.split = val.clamp(0.0, 1.0),
            AlphaEffectKind::Kaleidoscope => {
                state.kaleidoscope_deg = val;
                state.kaleidoscope_active = active;
            }
            AlphaEffectKind::Glitch => state.glitch = val.clamp(0.0, 1.0),
            AlphaEffectKind::TvNoise => state.tv_noise = val.clamp(0.0, 1.0),
            AlphaEffectKind::Shatter => state.shatter = val.clamp(0.0, 1.0),
            AlphaEffectKind::Bloom | AlphaEffectKind::Neon => state.bloom = val.clamp(0.0, 4.0),
            AlphaEffectKind::Tint => {
                state.tint_strength = val.clamp(0.0, 1.0);
                if let Some(c) = ev.color {
                    state.tint_color = c;
                }
            }
            AlphaEffectKind::Zoom => state.zoom = val.max(0.1),
            AlphaEffectKind::Rotate => state.rotate_deg = val,
            AlphaEffectKind::Flip => state.flip_x = active,
            AlphaEffectKind::Move => state.move_xy = [val, ev.secondary],
            AlphaEffectKind::Shake => {
                let freq = if ev.secondary > 0.1 { ev.secondary } else { 18.0 };
                state.shake_xy = [
                    val * 0.04 * (t as f32 * freq * TAU as f32).sin(),
                    val * 0.04 * (t as f32 * freq * 1.37 * TAU as f32).cos(),
                ];
            }
            AlphaEffectKind::Gaussian | AlphaEffectKind::Trail | AlphaEffectKind::Rainbow => {
                state.bloom = state.bloom.max(val.clamp(0.0, 2.0));
            }
        }
    }
    let _ = PI;
    state
}

fn evaluate_subtitles(chart: &Chart, t: f64) -> Vec<ActiveSubtitle> {
    let mut out = Vec::new();
    for sub in &chart.alpha_subtitles {
        if t < sub.time_sec || t > sub.time_sec + sub.duration_sec {
            continue;
        }
        let elapsed = t - sub.time_sec;
        let rem = (sub.time_sec + sub.duration_sec) - t;
        let tr = sub.transition_sec.max(0.01);
        let fade_in = (elapsed / tr).clamp(0.0, 1.0) as f32;
        let fade_out = (rem / tr).clamp(0.0, 1.0) as f32;

        let text = match sub.style {
            SubtitleStyle::Fade => sub.text.clone(),
            SubtitleStyle::Typewriter => {
                let chars: Vec<char> = sub.text.chars().collect();
                let show_n = ((elapsed / (sub.duration_sec * 0.65).max(0.05)).clamp(0.0, 1.0)
                    * chars.len() as f64)
                    .ceil() as usize;
                chars.into_iter().take(show_n).collect()
            }
        };

        out.push(ActiveSubtitle {
            text,
            x: sub.x,
            y: sub.y,
            size: sub.size,
            color: sub.color,
            alpha: fade_in.min(fade_out),
            origin_center: sub.origin_center,
        });
    }
    out
}
