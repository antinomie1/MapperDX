//! 从零重构的 maimaiDX 官机级 12 层场景求值引擎（纯时间函数，实时预览与离线导出 100% 同源）。

use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use mapperdx_muri::MuriReport;
use mapperdx_simai::geometry::{
    SampledPath, Vec2, button_angle_rad, de_angle_rad, pad_center, pad_radius, sample_slide_track,
};
use mapperdx_simai::{
    AlphaDisplayEventKind, AlphaEffectKind, AlphaEffectMode, Chart, NoteKind, SubtitleStyle,
};

use crate::config::{JudgeLineStyle, PlayerConfig};
use crate::effects::{
    BREAK_FX_DURATION, FIREWORK_DURATION, FLAG_ADDITIVE_GLOW, FLAG_BREAK_SHEEN, FLAG_CIRCLE_MASK,
    FLAG_CLOCKWISE_ARC, JUDGE_FX_DURATION, SLIDE_JUST_DURATION, TOUCH_FX_DURATION,
    emit_hanabi_firework, emit_hold_sustain_effect, emit_ring_judge_effect, emit_slide_just_banner,
    emit_touch_judge_effect,
};
use crate::skin::SpriteId;
use crate::timing::{
    SPAWN_RADIUS, SlideTrackTiming, TapTiming, TouchTiming, sample_tap_approach,
};

/// `assets/skin/dx/wifi_0..10.png` 的精确原始像素尺寸（用于 `kSlideTrackScale = 0.5` 像素级等比缩放）。
const WIFI_SRC_SIZES: [(f32, f32); 11] = [
    (111.0, 68.0),
    (160.0, 90.0),
    (204.0, 110.0),
    (253.0, 136.0),
    (298.0, 154.0),
    (353.0, 179.0),
    (410.0, 205.0),
    (464.0, 226.0),
    (519.0, 251.0),
    (571.0, 271.0),
    (653.0, 313.0),
];

/// 外部游戏前端（如类 AstroDX 玩法模式）可注入的实时判定状态。
#[derive(Debug, Clone, Default)]
pub struct GameplayState {
    pub judged_notes: HashSet<usize>,
    pub live_combo: Option<u32>,
    pub live_achievement: Option<f64>,
}

/// 预编译缓存后的谱面（预先采样全部 Slide 路径与同垫 Touch 叠加数，热路径微秒级求值）。
#[derive(Debug, Clone)]
pub struct PreparedChart {
    pub chart: Chart,
    pub slide_paths: Vec<Vec<Vec<SampledPath>>>,
    /// 同传感器垫位上的重叠 Touch 数量（对标 MiaCode `sensorMarkers` -> Border2 / Border3）
    pub touch_pad_overlap: Vec<u8>,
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
                        total_score_notes +=
                            note.slides.iter().filter(|s| !s.is_mine).count() as u32;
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

        // 统计同一时刻在相同触控垫位上的叠加数
        let mut touch_pad_overlap = vec![1u8; chart.notes.len()];
        for (slot, note_i) in touch_pad_overlap.iter_mut().zip(chart.notes.iter()) {
            if note_i.kind != NoteKind::Touch {
                continue;
            }
            let ti = note_i.time_sec;
            let pi = note_i.touch_pad;
            let mut cnt = 0u8;
            for n in &chart.notes {
                if n.kind == NoteKind::Touch && n.touch_pad == pi && (n.time_sec - ti).abs() < 0.45
                {
                    cnt = cnt.saturating_add(1);
                }
            }
            *slot = cnt.max(1);
        }

        Self {
            chart,
            slide_paths,
            touch_pad_overlap,
            total_score_notes,
        }
    }

    /// 零分配快速计算任意时刻的中心 HUD 快照（供 UI 叠加层高频刷新）。
    pub fn hud_at(&self, time_sec: f64) -> HudSnapshot {
        let mut combo = 0u32;
        for note in &self.chart.notes {
            if !note.counts_for_score() {
                continue;
            }
            match note.kind {
                NoteKind::Slide => {
                    if !note.is_slide_no_head && note.time_sec <= time_sec {
                        combo += 1;
                    }
                    for tr in &note.slides {
                        if !tr.is_mine && tr.end_time(note.time_sec) <= time_sec {
                            combo += 1;
                        }
                    }
                }
                NoteKind::Hold | NoteKind::TouchHold => {
                    if note.end_time_sec() <= time_sec {
                        combo += 1;
                    }
                }
                NoteKind::Tap | NoteKind::Touch => {
                    if note.time_sec <= time_sec {
                        combo += 1;
                    }
                }
                NoteKind::NoiseZone => {}
            }
        }
        let achievement_pct = if self.total_score_notes == 0 {
            101.0
        } else {
            (combo as f64 / self.total_score_notes as f64) * 101.0
        };
        let current_bpm = self
            .chart
            .bpm_changes
            .iter()
            .rev()
            .find(|b| b.time_sec <= time_sec)
            .map(|b| b.bpm)
            .or_else(|| self.chart.bpm_changes.first().map(|b| b.bpm))
            .unwrap_or(120.0);
        let current_hs = self
            .chart
            .hs_changes
            .iter()
            .rev()
            .find(|h| h.time_sec <= time_sec)
            .map(|h| h.hs)
            .unwrap_or(1.0);
        HudSnapshot {
            time_sec,
            combo,
            total_notes: self.total_score_notes,
            achievement_pct,
            dx_score: combo * 3,
            current_bpm,
            current_hs,
        }
    }
}

/// 单个纹理精灵绘制指令（归一化盘面坐标：圆心 `(0,0)`，判定圈半径 `1.0`，Y 向下）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteDraw {
    pub sprite: SpriteId,
    pub pos: [f32; 2],
    pub half_size: [f32; 2],
    pub rotation: f32,
    pub uv_sub: [f32; 4],
    /// sRGB 空间颜色与不透明度（GPU 管线按目标格式自动线性化，零色偏）
    pub tint: [f32; 4],
    pub extra: [f32; 4],
    pub flags: u32,
}

impl SpriteDraw {
    pub fn new(
        sprite: SpriteId,
        pos: [f32; 2],
        half_size: [f32; 2],
        rotation: f32,
        tint: [f32; 4],
    ) -> Self {
        Self {
            sprite,
            pos,
            half_size,
            rotation,
            uv_sub: [0.0, 0.0, 1.0, 1.0],
            tint,
            extra: [0.0; 4],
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

/// 单帧完整求值结果（12 层真实纹理精灵批次 + Alpha 后处理状态 + 字幕 + HUD）。
#[derive(Debug, Clone)]
pub struct FrameScene {
    pub time_sec: f64,
    /// sRGB 舞台背景基色（深邃纯黑 `#06070B`）
    pub background_color: [f32; 4],
    pub background_dim: f32,
    pub sprites: Vec<SpriteDraw>,
    pub post_effects: PostEffectState,
    pub subtitles: Vec<ActiveSubtitle>,
    pub hud: HudSnapshot,
}

/// 核心纯时间帧求值入口：严格遵循 maimaiDX / MiaCode 12 层渲染顺序。
pub fn evaluate_scene(
    prepared: &PreparedChart,
    time_sec: f64,
    cfg: &PlayerConfig,
    muri: Option<&MuriReport>,
    gameplay: Option<&GameplayState>,
) -> FrameScene {
    let chart = &prepared.chart;
    let mut sprites = Vec::with_capacity(384);

    // 1. 解析 Alpha 显示状态事件
    let mut judge_ring_tint = [1.0_f32, 1.0, 1.0, 0.96];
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

    // ===== Layer 1: Backdrop（纯黑圆盘暗化遮罩 + 触控区网格 + 判定圈） =====
    let disc_alpha =
        (cfg.background_dim * 0.72 + (1.0 - inner_brightness) * 0.5).clamp(0.20, 0.92);
    let mut disc = SpriteDraw::new(
        SpriteId::WhitePixel,
        [0.0, 0.0],
        [1.006, 1.006],
        0.0,
        [0.02, 0.022, 0.032, disc_alpha],
    );
    disc.flags = FLAG_CIRCLE_MASK;
    sprites.push(disc);

    if judge_style != JudgeLineStyle::Hidden {
        if cfg.show_touch_grid || judge_style == JudgeLineStyle::SensorArea {
            sprites.push(SpriteDraw::new(
                SpriteId::JudgeArea,
                [0.0, 0.0],
                [1.022, 1.022],
                0.0,
                [1.0, 1.0, 1.0, 0.44],
            ));
        }
        let (ring_spr, ring_sz) = if judge_style == JudgeLineStyle::Magical {
            (SpriteId::JudgeLineMagical, 1.11)
        } else {
            (SpriteId::Outline, 1.022)
        };
        sprites.push(SpriteDraw::new(
            ring_spr,
            [0.0, 0.0],
            [ring_sz, ring_sz],
            0.0,
            judge_ring_tint,
        ));
        if judge_expand_deg.abs() > 0.1 {
            sprites.push(SpriteDraw::new(
                SpriteId::Outline,
                [0.0, 0.0],
                [1.052, 1.052],
                judge_expand_deg.to_radians(),
                [1.0, 1.0, 1.0, 0.65],
            ));
        }
    }

    // ===== Layer 2: Muri 垫片覆盖层 =====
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
                    [1.0, 0.16, 0.22, 0.56]
                } else {
                    [0.20, 0.82, 0.95, 0.24]
                };
                let mut pad_spr =
                    SpriteDraw::new(SpriteId::WhitePixel, [c.x as f32, c.y as f32], [r, r], 0.0, col);
                pad_spr.flags = FLAG_CIRCLE_MASK;
                sprites.push(pad_spr);
            }
        }
    }

    let note_scale = cfg.note_scale.clamp(0.6, 1.5);

    // ===== Layer 3..12 分层容器（严格按 `PreviewLayerOrder.h` 叠序） =====
    let mut noise_layer = Vec::new();
    let mut firework_layer = Vec::new();
    let mut guide_layer = Vec::new();
    let mut track_layer = Vec::new();
    let mut slide_motion_layer = Vec::new();
    let mut judge_ring_layer = Vec::new();
    let mut judge_touch_layer = Vec::new();
    let mut hold_layer = Vec::new();
    let mut tap_layer = Vec::new();
    let mut star_layer = Vec::new();
    let mut touch_layer = Vec::new();
    let mut touch_hold_layer = Vec::new();
    let mut judge_text_layer = Vec::new();

    // 同押金弧表（按毫秒时间戳聚类）
    type EachRingGroup = (i64, Vec<(u8, f32, f32)>);
    let mut each_ring_groups: Vec<EachRingGroup> = Vec::new();
    let mut record_each_ring = |time_key: i64, lane_1_8: u8, rad: f32, alpha: f32| {
        let lane0 = lane_1_8.saturating_sub(1) % 8;
        if let Some((_, list)) = each_ring_groups
            .iter_mut()
            .find(|(k, _)| (*k - time_key).abs() <= 2)
        {
            list.push((lane0, rad, alpha));
        } else {
            each_ring_groups.push((time_key, vec![(lane0, rad, alpha)]));
        }
    };

    for (ni, note) in chart.notes.iter().enumerate() {
        let is_judged = gameplay.is_some_and(|g| g.judged_notes.contains(&note.id));
        let signed_hs = note.hs * note.alpha_visual.sv;
        let eff_speed = cfg.note_speed * signed_hs;
        let tap_timing = TapTiming::for_effective_speed(eff_speed);
        let hold_timing = TapTiming::for_effective_speed(eff_speed.abs());
        let touch_timing = TouchTiming::for_effective_speed(cfg.touch_speed * signed_hs.abs());
        let slide_track_timing = SlideTrackTiming::for_effective_speed(eff_speed.abs());

        let alpha_mul = note.alpha_visual.alpha;
        let scale_mul =
            note_scale * 0.5 * (note.alpha_visual.scale[0] + note.alpha_visual.scale[1]);
        let tint_rgb = note.alpha_visual.color.unwrap_or([1.0, 1.0, 1.0, 1.0]);
        let break_flag = if note.is_break { FLAG_BREAK_SHEEN } else { 0 };

        // delta_sec = current_time - hit_time（与 MiaCode 符号约定完全一致：负=命中前，正=命中后）
        let delta_sec = time_sec - note.time_sec;

        match note.kind {
            NoteKind::NoiseZone => {
                if !cfg.enable_alpha_effects || !chart.alpha_enabled {
                    continue;
                }
                let Some(pad) = note.touch_pad else { continue };
                let active_end = note.hold_sec.max(0.10);
                if delta_sec < -touch_timing.duration_sec || delta_sec > active_end + 0.14 {
                    continue;
                }
                let c = pad_center(pad);
                let r = pad_radius(pad) as f32 * scale_mul * 1.15;
                let is_active = delta_sec >= 0.0;
                let pulse = 0.78 + 0.22 * ((time_sec * 18.0).sin() as f32);
                let col = note.alpha_visual.color.unwrap_or(if is_active {
                    [1.0, 0.18, 0.28, 0.85]
                } else {
                    [0.95, 0.34, 0.26, 0.40]
                });
                let mut spr = SpriteDraw::new(
                    SpriteId::TouchHover,
                    [c.x as f32, c.y as f32],
                    [r, r],
                    (time_sec * 1.8) as f32,
                    [col[0], col[1], col[2], col[3] * pulse * alpha_mul],
                );
                spr.flags = FLAG_ADDITIVE_GLOW;
                noise_layer.push(spr);
            }

            NoteKind::Tap => {
                let lane_ang = if note.is_d_lane {
                    de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                let hit_pos = Vec2::from_polar(1.0, lane_ang);

                // 命中判定特效
                let max_fx = if note.is_break {
                    BREAK_FX_DURATION
                } else {
                    JUDGE_FX_DURATION
                };
                if !note.is_mine && delta_sec >= 0.0 && delta_sec <= max_fx {
                    emit_ring_judge_effect(
                        &mut judge_ring_layer,
                        &mut judge_text_layer,
                        hit_pos,
                        lane_ang,
                        delta_sec,
                        note.is_break,
                        scale_mul,
                        note.id,
                    );
                }

                if is_judged || delta_sec > 0.0 {
                    continue;
                }
                let spawn_r = note
                    .alpha_visual
                    .spawn_radius
                    .map(|r| r / 4.8)
                    .unwrap_or(SPAWN_RADIUS);
                let dest_r = note
                    .alpha_visual
                    .destroy_radius
                    .map(|r| r / 4.8)
                    .unwrap_or(1.0);
                let app = sample_tap_approach(delta_sec, tap_timing, spawn_r, dest_r);
                if app.scale <= 0.0 {
                    continue;
                }

                let pos = Vec2::from_polar(app.radius, lane_ang);
                let half_r = 0.1271 * scale_mul * app.scale;
                let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha_mul];

                if note.is_each && !note.is_d_lane {
                    record_each_ring(
                        (note.time_sec * 1000.0).round() as i64,
                        note.lane,
                        app.radius as f32,
                        alpha_mul * app.scale.min(1.0),
                    );
                }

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
                    let star_r = 0.1373 * scale_mul * app.scale;
                    let fall_elapsed = (delta_sec + tap_timing.lifecycle_sec).max(0.0);
                    let rot = (lane_ang + FRAC_PI_2 - fall_elapsed * TAU) as f32;
                    if note.is_ex {
                        let mut ex = SpriteDraw::new(
                            SpriteId::StarEx,
                            [pos.x as f32, pos.y as f32],
                            [star_r * 1.08, star_r * 1.08],
                            rot,
                            ex_tint(note.is_break, note.is_each, true, alpha_mul),
                        );
                        ex.flags = FLAG_ADDITIVE_GLOW;
                        star_layer.push(ex);
                    }
                    let mut st = SpriteDraw::new(
                        spr,
                        [pos.x as f32, pos.y as f32],
                        [star_r, star_r],
                        rot,
                        tint,
                    );
                    st.flags = break_flag;
                    star_layer.push(st);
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
                    let rot =
                        (lane_ang + FRAC_PI_2) as f32 + note.alpha_visual.angle_deg.to_radians();
                    if note.is_ex {
                        let mut ex = SpriteDraw::new(
                            SpriteId::TapEx,
                            [pos.x as f32, pos.y as f32],
                            [half_r * 1.07, half_r * 1.07],
                            rot,
                            ex_tint(note.is_break, note.is_each, false, alpha_mul),
                        );
                        ex.flags = FLAG_ADDITIVE_GLOW;
                        tap_layer.push(ex);
                    }
                    let mut tp = SpriteDraw::new(
                        spr,
                        [pos.x as f32, pos.y as f32],
                        [half_r, half_r],
                        rot,
                        tint,
                    );
                    tp.flags = break_flag;
                    tap_layer.push(tp);
                }
            }

            NoteKind::Hold => {
                let end_t = note.time_sec + note.hold_sec;
                let delta_end = time_sec - end_t;
                let lane_ang = if note.is_d_lane {
                    de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                let hit_pos = Vec2::from_polar(1.0, lane_ang);

                // 长按期间柔和持续光环（对标 MiaCode `queueHoldSustain`）
                if !note.is_mine && delta_sec >= 0.0 && delta_end < 0.0 {
                    emit_hold_sustain_effect(
                        &mut judge_ring_layer,
                        hit_pos,
                        delta_sec,
                        note.is_break,
                        scale_mul,
                    );
                }
                // Hold 尾端松手判定爆炸（严格对标 MiaCode：仅在松手/结束时弹判定，不和头部重复叠字！）
                let max_fx = if note.is_break {
                    BREAK_FX_DURATION
                } else {
                    JUDGE_FX_DURATION
                };
                if !note.is_mine && delta_end >= 0.0 && delta_end <= max_fx {
                    emit_ring_judge_effect(
                        &mut judge_ring_layer,
                        &mut judge_text_layer,
                        hit_pos,
                        lane_ang,
                        delta_end,
                        note.is_break,
                        scale_mul,
                        note.id,
                    );
                }

                if delta_end >= 0.0 {
                    continue;
                }
                let head_app = sample_tap_approach(delta_sec, hold_timing, SPAWN_RADIUS, 1.0);
                if head_app.scale <= 0.0 {
                    continue;
                }
                let holding = delta_sec >= 0.0;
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

                let rot = (lane_ang + FRAC_PI_2) as f32;
                let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha_mul];

                // 严格按 MiaCode `PreviewHeadLayerState.cpp` 精确 Hold 3-slice：
                // - Phase 1 (`delta_sec < -fly`): 在 SPAWN_RADIUS 处画 body_len = 0 的闭合六边形并按 head_app.scale 放大
                // - Phase 2 (`delta_sec >= -fly`): 帽高恒定，body_len = (head_r - tail_r).max(0.0) 在中心平滑伸缩，绝不压扁抽搐！
                let (center_r, body_len, hold_scale) = if delta_sec < -hold_timing.fly_sec {
                    (SPAWN_RADIUS, 0.0_f64, head_app.scale)
                } else {
                    let tail_app = sample_tap_approach(delta_end, hold_timing, SPAWN_RADIUS, 1.0);
                    let hr = head_app.radius;
                    let tr = tail_app.radius;
                    (0.5 * (hr + tr), (hr - tr).max(0.0), 1.0_f32)
                };

                if note.is_each && !note.is_d_lane && delta_sec < 0.0 {
                    record_each_ring(
                        (note.time_sec * 1000.0).round() as i64,
                        note.lane,
                        head_app.radius as f32,
                        alpha_mul * head_app.scale.min(1.0),
                    );
                }

                push_hold_miacode_3slice(
                    &mut hold_layer,
                    spr,
                    lane_ang,
                    center_r,
                    body_len,
                    0.125 * scale_mul * hold_scale,
                    rot,
                    tint,
                    break_flag,
                );
                if note.is_ex {
                    push_hold_miacode_3slice(
                        &mut hold_layer,
                        SpriteId::HoldEx,
                        lane_ang,
                        center_r,
                        body_len,
                        0.125 * 1.05 * scale_mul * hold_scale,
                        rot,
                        ex_tint(note.is_break, note.is_each, false, alpha_mul),
                        FLAG_ADDITIVE_GLOW,
                    );
                }
            }

            NoteKind::Touch | NoteKind::TouchHold => {
                let Some(pad) = note.touch_pad else { continue };
                let center = pad_center(pad);
                let end_t = note.end_time_sec();
                let delta_end = time_sec - end_t;

                // 1. Hanabi 花火层（位于音符之下，遵循 MiaCode 渲染契约）
                let fw_elapsed = if note.kind == NoteKind::TouchHold {
                    delta_end
                } else {
                    delta_sec
                };
                if note.is_hanabi && !note.is_mine && (0.0..=FIREWORK_DURATION).contains(&fw_elapsed)
                {
                    emit_hanabi_firework(
                        &mut firework_layer,
                        center,
                        fw_elapsed,
                        scale_mul,
                        note.id,
                    );
                }

                // 2. Touch / TouchHold 命中粒子爆裂
                if !note.is_mine {
                    if note.kind == NoteKind::Touch
                        && (0.0..=TOUCH_FX_DURATION).contains(&delta_sec)
                    {
                        emit_touch_judge_effect(
                            &mut judge_touch_layer,
                            &mut judge_text_layer,
                            center,
                            delta_sec,
                            note.is_break,
                            scale_mul,
                            note.id,
                        );
                    } else if note.kind == NoteKind::TouchHold {
                        if delta_sec >= 0.0 && delta_end < 0.0 {
                            emit_hold_sustain_effect(
                                &mut judge_touch_layer,
                                center,
                                delta_sec,
                                note.is_break,
                                scale_mul * 0.80,
                            );
                        }
                        if (0.0..=TOUCH_FX_DURATION).contains(&delta_end) {
                            emit_touch_judge_effect(
                                &mut judge_touch_layer,
                                &mut judge_text_layer,
                                center,
                                delta_end,
                                note.is_break,
                                scale_mul,
                                note.id,
                            );
                        }
                    }
                }

                if delta_end >= 0.0 || delta_sec <= -touch_timing.duration_sec {
                    continue;
                }

                let alpha = touch_timing.pre_hit_alpha(delta_sec) * alpha_mul;
                let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha];
                let pt_spr = if note.is_break {
                    SpriteId::TouchBreakPoint
                } else if note.is_each {
                    SpriteId::TouchPointEach
                } else {
                    SpriteId::TouchPoint
                };

                // 112×82 @ kTouchAssetScale=0.5 on R=240 -> half=(0.1167, 0.0854)
                let petal_w = (112.0 / 960.0) * scale_mul;
                let petal_h = (82.0 / 960.0) * scale_mul;
                let pt_sz = (32.0 / 960.0) * scale_mul;

                if note.kind == NoteKind::Touch {
                    // 严格对标 MiaCode `kTouchClosedOffset = 12.0 / 240.0 = 0.050`
                    let petal_dist = touch_timing.petal_offset(delta_sec, 12.0 / 240.0) * scale_mul;

                    // 同垫重叠 2/3 重外框
                    let overlap = prepared.touch_pad_overlap.get(ni).copied().unwrap_or(1);
                    if overlap >= 2 {
                        let b_spr = match (overlap >= 3, note.is_break, note.is_each) {
                            (true, true, _) => SpriteId::TouchBreakBorder3,
                            (true, false, true) => SpriteId::TouchBorder3Each,
                            (true, false, false) => SpriteId::TouchBorder3,
                            (false, true, _) => SpriteId::TouchBreakBorder2,
                            (false, false, true) => SpriteId::TouchBorder2Each,
                            (false, false, false) => SpriteId::TouchBorder2,
                        };
                        let b_sz = (228.0 / 960.0) * 0.62 * scale_mul;
                        touch_layer.push(SpriteDraw::new(
                            b_spr,
                            [center.x as f32, center.y as f32],
                            [b_sz, b_sz],
                            0.0,
                            [tint[0], tint[1], tint[2], tint[3] * 0.85],
                        ));
                    }

                    for k in 0..4u8 {
                        let dir_ang = (k as f64) * FRAC_PI_2;
                        let pos = center.add(Vec2::from_polar(petal_dist as f64, dir_ang));
                        let rot = (dir_ang - FRAC_PI_2) as f32;
                        let spr = if note.is_mine {
                            SpriteId::TouchMine
                        } else if note.is_break {
                            SpriteId::TouchBreak
                        } else if note.is_each {
                            SpriteId::TouchEach
                        } else {
                            SpriteId::Touch
                        };
                        let mut p_draw = SpriteDraw::new(
                            spr,
                            [pos.x as f32, pos.y as f32],
                            [petal_w, petal_h],
                            rot,
                            tint,
                        );
                        p_draw.flags = break_flag;
                        touch_layer.push(p_draw);
                    }
                    touch_layer.push(SpriteDraw::new(
                        pt_spr,
                        [center.x as f32, center.y as f32],
                        [pt_sz, pt_sz],
                        0.0,
                        tint,
                    ));
                } else {
                    // TouchHold：严格对标 `PreviewTouchHoldLayerState.cpp`
                    // `kTouchHoldClosedOffset = 8.0 / 240.0 = 0.03333`
                    let off = touch_timing.petal_offset(delta_sec, 8.0 / 240.0) * scale_mul;
                    let th_tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha];
                    let layout: [(u8, f32, f32, f32); 4] = [
                        (0, -135.0_f32.to_radians(), off, -off),
                        (1, -45.0_f32.to_radians(), off, off),
                        (2, 45.0_f32.to_radians(), -off, off),
                        (3, 135.0_f32.to_radians(), -off, -off),
                    ];
                    for &(k, rot, dx, dy) in layout.iter().rev() {
                        let spr = if note.is_mine {
                            SpriteId::TouchHoldMine(k)
                        } else if note.is_break {
                            SpriteId::TouchHoldBreak(k)
                        } else {
                            SpriteId::TouchHold(k)
                        };
                        let mut f_draw = SpriteDraw::new(
                            spr,
                            [center.x as f32 + dx, center.y as f32 + dy],
                            [petal_w, petal_h],
                            rot,
                            th_tint,
                        );
                        f_draw.flags = break_flag;
                        touch_hold_layer.push(f_draw);
                    }
                    touch_hold_layer.push(SpriteDraw::new(
                        pt_spr,
                        [center.x as f32, center.y as f32],
                        [pt_sz, pt_sz],
                        0.0,
                        th_tint,
                    ));

                    // 按住期间顺时针进度边框（211×210 @ 0.5 -> half=0.2198）+ 微弱底轨提示完整菱形
                    if delta_sec >= 0.0 {
                        let progress = (delta_sec / note.hold_sec.max(0.001)).clamp(0.0, 1.0) as f32;
                        let b_spr = if note.is_mine {
                            SpriteId::TouchHoldBorderMine
                        } else if note.is_break {
                            SpriteId::TouchHoldBreakBorder
                        } else {
                            SpriteId::TouchHoldBorder
                        };
                        let b_w = (211.0 / 960.0) * scale_mul;
                        let b_h = (210.0 / 960.0) * scale_mul;
                        touch_hold_layer.push(SpriteDraw::new(
                            b_spr,
                            [center.x as f32, center.y as f32],
                            [b_w, b_h],
                            0.0,
                            [1.0, 1.0, 1.0, 0.16 * alpha_mul],
                        ));
                        let mut arc = SpriteDraw::new(
                            b_spr,
                            [center.x as f32, center.y as f32],
                            [b_w, b_h],
                            0.0,
                            [1.0, 1.0, 1.0, alpha_mul],
                        );
                        arc.flags = FLAG_CLOCKWISE_ARC;
                        arc.extra[0] = progress;
                        touch_hold_layer.push(arc);
                    }
                }
            }

            NoteKind::Slide => {
                let is_double = note.slides.len() >= 2;
                let lane_ang = if note.is_d_lane {
                    de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                let head_hit_pos = Vec2::from_polar(1.0, lane_ang);

                // 星星头命中判定光效
                let max_fx = if note.is_break {
                    BREAK_FX_DURATION
                } else {
                    JUDGE_FX_DURATION
                };
                if !note.is_slide_no_head && !note.is_mine && delta_sec >= 0.0 && delta_sec <= max_fx
                {
                    emit_ring_judge_effect(
                        &mut judge_ring_layer,
                        &mut judge_text_layer,
                        head_hit_pos,
                        lane_ang,
                        delta_sec,
                        note.is_break,
                        scale_mul,
                        note.id,
                    );
                }

                // 星星头二段式进场（`delta_sec < 0.0`）
                let head_spin_rad_s = if note.is_fake_rotate {
                    10.0
                } else {
                    let dur = note
                        .slides
                        .first()
                        .map(|s| s.duration_sec.max(0.18))
                        .unwrap_or(0.5);
                    (TAU / dur).clamp(2.5, 18.0)
                };
                let head_final_rot =
                    (lane_ang + FRAC_PI_2 - tap_timing.lifecycle_sec * head_spin_rad_s) as f32;

                if !note.is_slide_no_head && !is_judged && delta_sec < 0.0 {
                    let app = sample_tap_approach(delta_sec, tap_timing, SPAWN_RADIUS, 1.0);
                    if app.scale > 0.0 {
                        let pos = Vec2::from_polar(app.radius, lane_ang);
                        let half_r = 0.1373 * scale_mul * app.scale;
                        if note.is_each && !note.is_d_lane {
                            record_each_ring(
                                (note.time_sec * 1000.0).round() as i64,
                                note.lane,
                                app.radius as f32,
                                alpha_mul * app.scale.min(1.0),
                            );
                        }
                        let fall_elapsed = (delta_sec + tap_timing.lifecycle_sec).max(0.0);
                        let rot = (lane_ang + FRAC_PI_2 - fall_elapsed * head_spin_rad_s) as f32;
                        let spr = select_star_sprite(
                            note.is_mine,
                            note.is_break,
                            note.is_each,
                            is_double,
                        );
                        let tint = [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha_mul];

                        if note.is_ex {
                            let ex_spr = if is_double {
                                SpriteId::StarExDouble
                            } else {
                                SpriteId::StarEx
                            };
                            let mut ex = SpriteDraw::new(
                                ex_spr,
                                [pos.x as f32, pos.y as f32],
                                [half_r * 1.08, half_r * 1.08],
                                rot,
                                ex_tint(note.is_break, note.is_each, true, alpha_mul),
                            );
                            ex.flags = FLAG_ADDITIVE_GLOW;
                            star_layer.push(ex);
                        }
                        let mut st = SpriteDraw::new(
                            spr,
                            [pos.x as f32, pos.y as f32],
                            [half_r, half_r],
                            rot,
                            tint,
                        );
                        st.flags = break_flag;
                        star_layer.push(st);
                    }
                }

                // 真实 Slide 箭头 / 精确 8w4 标准 Wifi + 平滑衔接引导星 + 完成 JUST 横幅
                let tracks_paths = &prepared.slide_paths[ni];
                for (ti, track) in note.slides.iter().enumerate() {
                    let t_start = track.start_time(note.time_sec);
                    let t_end = track.end_time(note.time_sec);
                    let Some(paths) = tracks_paths.get(ti) else {
                        continue;
                    };

                    // 完成时弹出 JUST 横幅
                    if !track.is_mine
                        && !note.is_mine
                        && time_sec >= t_end
                        && (time_sec - t_end) <= SLIDE_JUST_DURATION
                    {
                        emit_slide_just_banner(
                            &mut judge_text_layer,
                            track,
                            paths,
                            time_sec - t_end,
                            scale_mul,
                        );
                    }

                    let pre_op = if note.is_slide_sudden {
                        if time_sec >= note.time_sec { 1.0 } else { -1.0 }
                    } else {
                        slide_track_timing.pre_trace_opacity(note.time_sec, time_sec)
                    };
                    if pre_op < 0.0 || time_sec >= t_end {
                        continue;
                    }

                    let slide_prog = if time_sec <= t_start {
                        0.0
                    } else if track.duration_sec > 1e-4 {
                        ((time_sec - t_start) / track.duration_sec).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };

                    let bright_ready =
                        time_sec >= note.time_sec - slide_track_timing.full_bright_lead_in_sec;
                    let track_break_flag = if track.is_break && bright_ready {
                        FLAG_BREAK_SHEEN
                    } else {
                        0
                    };
                    let track_tint = [
                        tint_rgb[0],
                        tint_rgb[1],
                        tint_rgb[2],
                        pre_op * alpha_mul,
                    ];

                    if track.is_wifi() {
                        // 精确数学推导的官机 Wifi 布局：
                        // wifi_0..10.png 原图以 8w4 为 0° 基准绘制，按 ((start_lane % 8) * 45°) 顺时针旋转即 100% 零歪斜！
                        // 中心点沿 p0 -> p1 轴线等距排布：u(k) = 0.06015 + k * 0.075185，精确贴合 3 个终点键位。
                        let center_path = &paths[0];
                        let (p0, _) = center_path.sample(0.0);
                        let (p1, _) = center_path.sample(1.0);
                        let start_lane = track
                            .segments
                            .first()
                            .and_then(|s| s.start.as_button())
                            .unwrap_or(note.lane);
                        let wifi_rot = ((start_lane % 8) as f32) * FRAC_PI_4 as f32;

                        for k in 0..=10u8 {
                            let u = 0.06015 + (k as f64) * 0.075185;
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
                            let (pw, ph) = WIFI_SRC_SIZES[k as usize];
                            // kSlideTrackScale = 0.5 on R=240 -> half = px / 960.0
                            let hw = (pw / 960.0) * scale_mul;
                            let hh = (ph / 960.0) * scale_mul;
                            let mut wf = SpriteDraw::new(
                                spr,
                                [pos.x as f32, pos.y as f32],
                                [hw, hh],
                                wifi_rot,
                                track_tint,
                            );
                            wf.flags = track_break_flag;
                            track_layer.push(wf);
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
                        let spacing = 0.120_f64;
                        let count = ((path.total_len / spacing).ceil() as usize).clamp(4, 42);
                        for k in 1..count {
                            let u = k as f64 / count as f64;
                            if u < slide_prog {
                                continue;
                            }
                            let (pos, dir) = path.sample(u);
                            // 70×94 @ 0.5 on R=240 -> half=(0.0729, 0.0979); 箭头原图朝 -X -> +PI
                            let mut ar = SpriteDraw::new(
                                arrow_spr,
                                [pos.x as f32, pos.y as f32],
                                [(70.0 / 960.0) * scale_mul, (94.0 / 960.0) * scale_mul],
                                (dir.angle() + PI) as f32,
                                track_tint,
                            );
                            ar.flags = track_break_flag;
                            track_layer.push(ar);
                        }
                    }

                    // 沿轨运动引导星（对标 MiaCode `PreviewSlideMotionLayerState.cpp`：
                    // 等待态平滑从 0.72->1.0 生长、透明度 0.5->1.0，绝不缩到 0.05 抽搐跳变！）
                    if time_sec >= note.time_sec {
                        let (star_scale, star_op) = if time_sec < t_start && track.wait_sec > 1e-4 {
                            let wt = ((time_sec - note.time_sec) / track.wait_sec).clamp(0.0, 1.0)
                                as f32;
                            (0.76 + 0.24 * wt, 0.55 + 0.45 * wt)
                        } else {
                            (1.0_f32, 1.0_f32)
                        };
                        let star_spr = select_star_sprite(
                            track.is_mine || note.is_mine,
                            track.is_break,
                            note.is_each || is_double,
                            false,
                        );
                        // 126 * (90/126) / 2 / 240 = 0.1875? 注意 MiaCode 引导星 kStarAssetScale 相对于逻辑 540 画布为 90/540 -> half = 0.137
                        let half_r = 0.1373 * scale_mul * star_scale;
                        for path in paths {
                            let (sp, dir) = path.sample(slide_prog);
                            let rot = if time_sec < t_start {
                                head_final_rot
                            } else {
                                (dir.angle() + FRAC_PI_2) as f32
                            };
                            let mut ms = SpriteDraw::new(
                                star_spr,
                                [sp.x as f32, sp.y as f32],
                                [half_r, half_r],
                                rot,
                                [tint_rgb[0], tint_rgb[1], tint_rgb[2], alpha_mul * star_op],
                            );
                            ms.flags = track_break_flag;
                            slide_motion_layer.push(ms);
                        }
                    }
                }
            }
        }
    }

    // 真实同押连接金弧（EachLine1~4.png）
    for (_, entries) in each_ring_groups {
        if entries.len() < 2 {
            continue;
        }
        for i in 0..entries.len() {
            for j in (i + 1)..entries.len() {
                let (la, ra, aa) = entries[i];
                let (lb, rb, ab) = entries[j];
                if la == lb {
                    continue;
                }
                let cw = (lb + 8 - la) % 8;
                let (start_lane, span) = if cw <= 4 { (la, cw) } else { (lb, 8 - cw) };
                let spr = match span {
                    1 => SpriteId::EachLine1,
                    2 => SpriteId::EachLine2,
                    3 => SpriteId::EachLine3,
                    _ => SpriteId::EachLine4,
                };
                let avg_r = 0.5 * (ra + rb);
                let sz = avg_r * 1.022;
                let rot = (start_lane as f32) * FRAC_PI_4 as f32;
                guide_layer.push(SpriteDraw::new(
                    spr,
                    [0.0, 0.0],
                    [sz, sz],
                    rot,
                    [1.0, 1.0, 1.0, aa.min(ab) * 0.94],
                ));
            }
        }
    }

    if !cfg.legacy_star_order {
        star_layer.reverse();
    }

    // 严格按 MiaCode `PreviewLayerOrder.h` 12 层合批输出
    sprites.extend(noise_layer);
    sprites.extend(firework_layer);
    sprites.extend(guide_layer);
    sprites.extend(track_layer);
    sprites.extend(slide_motion_layer);
    sprites.extend(judge_ring_layer);
    sprites.extend(judge_touch_layer);
    sprites.extend(hold_layer);
    sprites.extend(tap_layer);
    sprites.extend(star_layer);
    sprites.extend(touch_layer);
    sprites.extend(touch_hold_layer);
    sprites.extend(judge_text_layer);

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

    let mut hud = prepared.hud_at(time_sec);
    if let Some(gp) = gameplay {
        if let Some(c) = gp.live_combo {
            hud.combo = c;
            hud.dx_score = c * 3;
        }
        if let Some(a) = gp.live_achievement {
            hud.achievement_pct = a;
        }
    }

    FrameScene {
        time_sec,
        background_color: [0.024, 0.027, 0.043, 1.0],
        background_dim: cfg.background_dim,
        sprites,
        post_effects,
        subtitles,
        hud,
    }
}

/// 严格对齐 MiaCode `appendHoldStripSlices` 的 3-slice Hold 绘制：
/// - `cap_h = (71 / 122) * full_w`（头尾帽永不挤压变形）
/// - `body_len == 0` 时头尾帽无缝背靠背贴合为完整闭合六边形（出生放大阶段完美还原官机）
/// - `body_len > 0` 时中段取 `hold.png` 中心 1px 切片均匀拉伸，零接缝零拉伸畸变！
#[allow(clippy::too_many_arguments)]
fn push_hold_miacode_3slice(
    out: &mut Vec<SpriteDraw>,
    sprite: SpriteId,
    lane_ang: f64,
    center_r: f64,
    body_len: f64,
    half_w: f32,
    rotation: f32,
    tint: [f32; 4],
    flags: u32,
) {
    // 源图 122×200，kHoldCapSliceRatio = 71 / 200 -> 像素等比帽高 = (71 / 122) * (2 * half_w)
    let cap_h = (71.0 / 122.0) * (2.0 * half_w);
    let cap_uv = 71.0_f32 / 200.0;
    let body_f = body_len.max(0.0) as f32;
    let cap_offset = ((body_f + cap_h) * 0.5) as f64;

    // 1. 中段机身（仅当 body_len > 0 时绘制，采样正中行 0.495..0.505）
    if body_f > 0.001 {
        let cp = Vec2::from_polar(center_r, lane_ang);
        out.push(SpriteDraw {
            sprite,
            pos: [cp.x as f32, cp.y as f32],
            half_size: [half_w, body_f * 0.5 + 0.0015],
            rotation,
            uv_sub: [0.0, 0.495, 1.0, 0.505],
            tint,
            extra: [0.0; 4],
            flags,
        });
    }

    // 2. 外端头帽（uv 0.0..0.355）
    let hp = Vec2::from_polar(center_r + cap_offset, lane_ang);
    out.push(SpriteDraw {
        sprite,
        pos: [hp.x as f32, hp.y as f32],
        half_size: [half_w, cap_h * 0.5],
        rotation,
        uv_sub: [0.0, 0.0, 1.0, cap_uv],
        tint,
        extra: [0.0; 4],
        flags,
    });

    // 3. 内端尾帽（uv 0.645..1.0）
    let tp = Vec2::from_polar(center_r - cap_offset, lane_ang);
    out.push(SpriteDraw {
        sprite,
        pos: [tp.x as f32, tp.y as f32],
        half_size: [half_w, cap_h * 0.5],
        rotation,
        uv_sub: [0.0, 1.0 - cap_uv, 1.0, 1.0],
        tint,
        extra: [0.0; 4],
        flags,
    });
}

fn ex_tint(is_break: bool, is_each: bool, is_star: bool, alpha: f32) -> [f32; 4] {
    if is_break {
        [0.96, 0.62, 0.04, alpha]
    } else if is_each {
        [1.0, 0.94, 0.36, alpha]
    } else if is_star {
        [0.45, 0.90, 1.0, alpha]
    } else {
        [1.0, 0.62, 0.84, alpha]
    }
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
                let freq = if ev.secondary > 0.1 {
                    ev.secondary
                } else {
                    18.0
                };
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
