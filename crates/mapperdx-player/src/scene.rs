//! 渲染后端无关的高速谱面帧求值引擎（微秒级每帧，供 GPU/CPU/游戏多场景直接复用）。

use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use mapperdx_muri::MuriReport;
use mapperdx_simai::geometry::{
    PadId, SampledPath, Vec2, button_angle_rad, button_pos, d_button_pos, pad_center, pad_radius,
    sample_slide_track,
};
use mapperdx_simai::{
    AlphaDisplayEventKind, AlphaEffectKind, AlphaEffectMode, Chart, NoteKind, SubtitleStyle,
};

use crate::config::{JudgeLineStyle, PlayerConfig};
use crate::skin::SkinPalette;

/// 外部游戏前端（如类 AstroDX 玩法模式）可注入的实时判定状态。
#[derive(Debug, Clone, Default)]
pub struct GameplayState {
    /// 已被玩家击中并应隐藏的音符 ID 集合
    pub judged_notes: HashSet<usize>,
    /// 实时连击覆盖（None 则自动按自动播放计算）
    pub live_combo: Option<u32>,
    /// 实时达成率覆盖（None 则自动按自动播放计算）
    pub live_achievement: Option<f64>,
}

/// 预编译缓存后的谱面（预先采样全部 Slide 路径，避免渲染热路径重复分配）。
#[derive(Debug, Clone)]
pub struct PreparedChart {
    pub chart: Chart,
    /// 与 `chart.notes[i].slides[j]` 对应的预采样弧长均匀轨迹
    pub slide_paths: Vec<Vec<Vec<SampledPath>>>,
    /// 总可计分物量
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

/// 解析 SDF 图元类型编码（与 WGSL 着色器 & CPU 光栅器一一对应）。
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimKind {
    /// 空心/实心圆环（Tap 音符、判定圈、感应点）
    Ring = 0,
    /// Hold 胶囊长条（中心为中点，size.x = 宽，size.y = 长度，rotation = 方位角）
    HoldBar = 1,
    /// 五角星（星星头与引导星）
    Star = 2,
    /// Slide 轨迹箭头 `>`（rotation 指向切线方向）
    Chevron = 3,
    /// Touch 花瓣三角（四瓣聚合指示）
    TouchPetal = 4,
    /// 圆弧/扇环（Each 同步引导弧、TouchHold 扇形进度）
    Arc = 5,
    /// 命中爆发/烟花光圈
    Burst = 6,
    /// Alpha 噪域块 / 无理垫片高亮圆
    PadFill = 7,
    /// 实心圆角矩形/遮罩
    Quad = 8,
}

/// 单个渲染图元（归一化盘面坐标系：中心 `(0, 0)`，判定圈半径 `1.0`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawPrimitive {
    pub kind: PrimKind,
    pub pos: [f32; 2],
    /// 主尺寸（半径或半宽/半长）
    pub size: [f32; 2],
    /// 旋转角（弧度）
    pub rotation: f32,
    /// 辅助参数：Ring 为内径比，Arc 为起始角/扫掠角，TouchPetal 为收敛进度，Burst 为进度
    pub param0: f32,
    pub param1: f32,
    /// 是否带 EX 发光外圈或中心圆点标志（bit0: 中心点, bit1: EX 光晕）
    pub flags: u32,
    pub color: [f32; 4],
    pub accent: [f32; 4],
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

/// 当前帧活跃的 Alpha 字幕条目。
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

/// 中央 HUD 快照。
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

/// 单帧完整求值结果（渲染后端直接遍历绘制即可）。
#[derive(Debug, Clone)]
pub struct FrameScene {
    pub time_sec: f64,
    pub background_color: [f32; 4],
    pub background_dim: f32,
    pub primitives: Vec<DrawPrimitive>,
    pub post_effects: PostEffectState,
    pub subtitles: Vec<ActiveSubtitle>,
    pub hud: HudSnapshot,
}

/// 核心求值入口：给定谱面、时间点、配置、可选无理报告与玩法状态，生成完整帧场景。
pub fn evaluate_scene(
    prepared: &PreparedChart,
    time_sec: f64,
    cfg: &PlayerConfig,
    muri: Option<&MuriReport>,
    gameplay: Option<&GameplayState>,
) -> FrameScene {
    let chart = &prepared.chart;
    let palette = SkinPalette::for_preset(cfg.skin_preset);
    let mut primitives = Vec::with_capacity(256);

    // 1. 解析 Alpha 显示控制状态（判定圈颜色/样式/扩张/亮度）
    let mut judge_ring_color = palette.judge_ring;
    let mut judge_style = cfg.judge_line_style;
    let mut judge_expand_deg = 0.0_f32;
    let mut inner_brightness = 1.0_f32;

    if cfg.enable_alpha_effects && chart.alpha_enabled {
        for ev in &chart.alpha_display_events {
            if ev.time_sec > time_sec {
                break;
            }
            match &ev.kind {
                AlphaDisplayEventKind::JudgeLineColor { color, .. } => {
                    judge_ring_color = *color;
                }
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

    // 2. 绘制内圈暗化底盘、判定圈与 8 个外键感应点
    if inner_brightness < 0.99 {
        primitives.push(DrawPrimitive {
            kind: PrimKind::PadFill,
            pos: [0.0, 0.0],
            size: [1.0, 1.0],
            rotation: 0.0,
            param0: 0.0,
            param1: 0.0,
            flags: 0,
            color: [0.0, 0.0, 0.0, (1.0 - inner_brightness).clamp(0.0, 0.95)],
            accent: [0.0; 4],
        });
    }

    if judge_style != JudgeLineStyle::Hidden {
        // 判定圈主圆环
        primitives.push(DrawPrimitive {
            kind: PrimKind::Ring,
            pos: [0.0, 0.0],
            size: [1.0, 1.0],
            rotation: 0.0,
            param0: 0.985,
            param1: 0.0,
            flags: 0,
            color: judge_ring_color,
            accent: [1.0, 1.0, 1.0, 0.25],
        });

        // Alpha 判定线扩张外圈（旋转到 22.5° 接 D 区音符）
        if judge_expand_deg.abs() > 0.1 {
            primitives.push(DrawPrimitive {
                kind: PrimKind::Ring,
                pos: [0.0, 0.0],
                size: [1.03, 1.03],
                rotation: judge_expand_deg.to_radians(),
                param0: 0.990,
                param1: 0.0,
                flags: 0,
                color: [1.0, 1.0, 1.0, 0.80],
                accent: [0.0; 4],
            });
        }

        // 8 个标准外键传感器圆点
        for lane in 1..=8 {
            let p = button_pos(lane);
            primitives.push(DrawPrimitive {
                kind: PrimKind::PadFill,
                pos: [p.x as f32, p.y as f32],
                size: [0.026, 0.026],
                rotation: 0.0,
                param0: 0.0,
                param1: 0.0,
                flags: 0,
                color: palette.sensor_dot,
                accent: [0.0; 4],
            });
        }
    }

    // 可选 33 触控区辅助网格
    if cfg.show_touch_grid || judge_style == JudgeLineStyle::SensorArea {
        for pad in PadId::all() {
            let c = pad_center(pad);
            let r = pad_radius(pad) as f32 * 0.85;
            primitives.push(DrawPrimitive {
                kind: PrimKind::Ring,
                pos: [c.x as f32, c.y as f32],
                size: [r, r],
                rotation: 0.0,
                param0: 0.94,
                param1: 0.0,
                flags: 0,
                color: [0.45, 0.72, 0.92, 0.18],
                accent: [0.0; 4],
            });
        }
    }

    // 3. 可选无理触控区覆盖层
    if cfg.show_muri_overlay
        && let Some(report) = muri
    {
        for w in &report.pad_windows {
            if w.start_sec > time_sec + 0.02 {
                break;
            }
            if w.end_sec >= time_sec - 0.02 {
                let c = pad_center(w.pad);
                let r = pad_radius(w.pad) as f32 * 0.92;
                let col = if w.is_muri_conflict {
                    palette.muri_pad_conflict
                } else {
                    palette.muri_pad_normal
                };
                primitives.push(DrawPrimitive {
                    kind: PrimKind::PadFill,
                    pos: [c.x as f32, c.y as f32],
                    size: [r, r],
                    rotation: 0.0,
                    param0: 0.0,
                    param1: 0.0,
                    flags: 0,
                    color: col,
                    accent: [1.0, 1.0, 1.0, 0.4],
                });
            }
        }
    }

    let base_ring_approach = cfg.ring_approach_sec();
    let base_touch_approach = cfg.touch_approach_sec();
    let note_scale = cfg.note_scale.clamp(0.6, 1.5);
    let ring_r_spawn = 0.255_f64;

    // 4. Each 同步引导弧（同一时间槽内 >=2 个外圈音符，随最大飞行半径同步扩张）
    if cfg.show_guide_arcs {
        for tp in &chart.timing_points {
            let hs = tp.hs.abs().max(0.05);
            let approach = base_ring_approach / hs;
            let dt = tp.time_sec - time_sec;
            if dt < 0.0 || dt > approach * 1.1 {
                continue;
            }
            let ring_lanes: Vec<u8> = tp
                .note_indices
                .iter()
                .filter_map(|&ni| {
                    let n = &chart.notes[ni];
                    if matches!(n.kind, NoteKind::Tap | NoteKind::Hold | NoteKind::Slide)
                        && !n.is_slide_no_head
                        && (1..=8).contains(&n.lane)
                    {
                        Some(n.lane)
                    } else {
                        None
                    }
                })
                .collect();
            if ring_lanes.len() >= 2 {
                let progress = (1.0 - dt / approach).clamp(0.0, 1.0);
                let rad = (ring_r_spawn + (1.0 - ring_r_spawn) * progress) as f32;
                let a0 = button_angle_rad(ring_lanes[0]) as f32;
                let a1 = button_angle_rad(*ring_lanes.last().unwrap()) as f32;
                let mut sweep = (a1 - a0).rem_euclid(TAU as f32);
                if sweep > PI as f32 {
                    sweep -= TAU as f32;
                }
                let start_ang = if sweep >= 0.0 { a0 } else { a0 + sweep };
                primitives.push(DrawPrimitive {
                    kind: PrimKind::Arc,
                    pos: [0.0, 0.0],
                    size: [rad, rad],
                    rotation: 0.0,
                    param0: start_ang,
                    param1: sweep.abs(),
                    flags: 0,
                    color: [
                        palette.guide_arc[0],
                        palette.guide_arc[1],
                        palette.guide_arc[2],
                        palette.guide_arc[3] * progress as f32,
                    ],
                    accent: [0.0; 4],
                });
            }
        }
    }

    // 5. 收集各层级音符（严格保持 maimaiDX 视觉层序：Slide 轨迹 -> Touch -> Hold -> Tap -> Star -> Burst）
    let mut slide_tracks_prims = Vec::new();
    let mut touch_prims = Vec::new();
    let mut hold_prims = Vec::new();
    let mut tap_prims = Vec::new();
    let mut star_prims = Vec::new();
    let mut burst_prims = Vec::new();
    let mut noise_prims = Vec::new();

    let mut auto_combo = 0u32;

    for (ni, note) in chart.notes.iter().enumerate() {
        let is_judged = gameplay.is_some_and(|g| g.judged_notes.contains(&note.id));

        // 自动播放连击累计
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
        let scale_mul = note_scale * 0.5 * (note.alpha_visual.scale[0] + note.alpha_visual.scale[1]);

        match note.kind {
            NoteKind::NoiseZone => {
                if !cfg.enable_alpha_effects || !chart.alpha_enabled {
                    continue;
                }
                let Some(pad) = note.touch_pad else { continue };
                let warn_start = note.time_sec - touch_approach;
                let active_end = note.time_sec + note.hold_sec.max(0.10);
                if time_sec < warn_start || time_sec > active_end + 0.15 {
                    continue;
                }
                let c = pad_center(pad);
                let r = pad_radius(pad) as f32 * scale_mul;
                let base_col = note.alpha_visual.color.unwrap_or(if time_sec < note.time_sec {
                    palette.noise_warn
                } else {
                    palette.noise_active
                });
                let pulse = 0.78 + 0.22 * ((time_sec * 18.0).sin() as f32);
                noise_prims.push(DrawPrimitive {
                    kind: PrimKind::PadFill,
                    pos: [c.x as f32, c.y as f32],
                    size: [r, r],
                    rotation: 0.0,
                    param0: if time_sec >= note.time_sec { 1.0 } else { 0.0 },
                    param1: (time_sec * 12.0).fract() as f32,
                    flags: 4, // 标记为噪域 glitch 块
                    color: [base_col[0], base_col[1], base_col[2], base_col[3] * pulse * alpha_mul],
                    accent: [1.0, 0.85, 0.85, 0.85],
                });
            }

            NoteKind::Tap => {
                let dt = note.time_sec - time_sec;
                // 命中光效
                if (-0.22..=0.0).contains(&dt) {
                    let p = if note.is_d_lane {
                        d_button_pos(note.lane)
                    } else {
                        button_pos(note.lane)
                    };
                    let prog = (-dt / 0.22) as f32;
                    let col = if note.is_break {
                        palette.tap_break
                    } else if note.is_each {
                        palette.tap_each
                    } else {
                        palette.tap_normal
                    };
                    burst_prims.push(make_burst(p, 0.16 * scale_mul, prog, col));
                }
                if is_judged || dt < -0.02 || dt > ring_approach * 1.15 {
                    continue;
                }
                let raw_t = (1.0 - dt / ring_approach).clamp(0.0, 1.08);
                let appear = (raw_t / 0.22).clamp(0.0, 1.0);
                let spawn_r = note.alpha_visual.spawn_radius.map(|r| r / 4.8).unwrap_or(ring_r_spawn);
                let dest_r = note.alpha_visual.destroy_radius.map(|r| r / 4.8).unwrap_or(1.0);
                let rad = spawn_r + (dest_r - spawn_r) * raw_t;
                let ang = if note.is_d_lane {
                    mapperdx_simai::geometry::de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                let pos = Vec2::from_polar(rad, ang);
                let base_r = 0.095 * scale_mul * (0.45 + 0.55 * appear as f32);
                let col = note.alpha_visual.color.unwrap_or_else(|| {
                    if note.is_mine {
                        palette.mine_color
                    } else if note.is_break {
                        palette.tap_break
                    } else if note.is_each {
                        palette.tap_each
                    } else if note.is_force_star {
                        palette.star_normal
                    } else {
                        palette.tap_normal
                    }
                });
                let col = [col[0], col[1], col[2], col[3] * appear as f32 * alpha_mul];
                let flags = 1 | if note.is_ex { 2 } else { 0 };
                let prim = DrawPrimitive {
                    kind: if note.is_force_star {
                        PrimKind::Star
                    } else {
                        PrimKind::Ring
                    },
                    pos: [pos.x as f32, pos.y as f32],
                    size: [base_r, base_r],
                    rotation: if note.is_force_star {
                        (time_sec * 4.2) as f32
                    } else {
                        ang as f32 + note.alpha_visual.angle_deg.to_radians()
                    },
                    param0: 0.54,
                    param1: 0.0,
                    flags,
                    color: col,
                    accent: palette.tap_ex_halo,
                };
                if note.is_force_star {
                    star_prims.push(prim);
                } else {
                    tap_prims.push(prim);
                }
            }

            NoteKind::Hold => {
                let end_t = note.time_sec + note.hold_sec;
                let dt_head = note.time_sec - time_sec;
                let dt_tail = end_t - time_sec;
                if dt_tail < -0.18 || dt_head > ring_approach * 1.15 {
                    continue;
                }
                let ang = if note.is_d_lane {
                    mapperdx_simai::geometry::de_angle_rad(note.lane)
                } else {
                    button_angle_rad(note.lane)
                };
                if dt_tail <= 0.0 {
                    let p = Vec2::from_polar(1.0, ang);
                    let prog = (-dt_tail / 0.18).clamp(0.0, 1.0) as f32;
                    burst_prims.push(make_burst(p, 0.17 * scale_mul, prog, palette.hold_normal));
                    continue;
                }
                let head_prog = (1.0 - dt_head / ring_approach).clamp(0.0, 1.0);
                let tail_prog = (1.0 - dt_tail / ring_approach).clamp(0.0, 1.0);
                let head_r = ring_r_spawn + (1.0 - ring_r_spawn) * head_prog;
                let tail_r = ring_r_spawn + (1.0 - ring_r_spawn) * tail_prog;
                let mid_r = 0.5 * (head_r + tail_r);
                let half_len = (0.5 * (head_r - tail_r)).max(0.035) as f32;
                let mid_pos = Vec2::from_polar(mid_r, ang);
                let appear = (head_prog / 0.22).clamp(0.0, 1.0) as f32;

                let col = note.alpha_visual.color.unwrap_or_else(|| {
                    if note.is_mine {
                        palette.mine_color
                    } else if note.is_break {
                        palette.hold_break
                    } else if note.is_each {
                        palette.hold_each
                    } else {
                        palette.hold_normal
                    }
                });
                let col = [col[0], col[1], col[2], col[3] * appear * alpha_mul];
                let flags = if note.is_ex { 2 } else { 0 };
                hold_prims.push(DrawPrimitive {
                    kind: PrimKind::HoldBar,
                    pos: [mid_pos.x as f32, mid_pos.y as f32],
                    size: [0.072 * scale_mul, half_len],
                    rotation: (ang + FRAC_PI_2) as f32,
                    param0: if dt_head <= 0.0 { 1.0 } else { 0.0 },
                    param1: 0.0,
                    flags,
                    color: col,
                    accent: palette.tap_ex_halo,
                });
            }

            NoteKind::Touch | NoteKind::TouchHold => {
                let Some(pad) = note.touch_pad else { continue };
                let center = pad_center(pad);
                let dt_head = note.time_sec - time_sec;
                let end_t = note.end_time_sec();
                let dt_tail = end_t - time_sec;

                if dt_tail < -0.28 || dt_head > touch_approach {
                    continue;
                }
                if dt_tail <= 0.0 {
                    let dur = if note.is_hanabi { 0.28 } else { 0.18 };
                    let prog = (-dt_tail / dur).clamp(0.0, 1.0) as f32;
                    let radius = if note.is_hanabi { 0.36 } else { 0.18 } * scale_mul;
                    let col = if note.is_hanabi {
                        [1.0, 0.72, 0.96, 0.95]
                    } else {
                        palette.touch_normal
                    };
                    burst_prims.push(make_burst(center, radius, prog, col));
                    continue;
                }

                let approach_prog = (1.0 - dt_head / touch_approach).clamp(0.0, 1.0) as f32;
                let base_r = 0.115 * scale_mul;
                let col = note.alpha_visual.color.unwrap_or_else(|| {
                    if note.is_mine {
                        palette.mine_color
                    } else if note.is_break {
                        palette.touch_break
                    } else if note.is_each {
                        palette.touch_each
                    } else {
                        palette.touch_normal
                    }
                });
                let col = [col[0], col[1], col[2], col[3] * approach_prog.sqrt() * alpha_mul];

                // 四瓣聚合 Touch 指示
                touch_prims.push(DrawPrimitive {
                    kind: PrimKind::TouchPetal,
                    pos: [center.x as f32, center.y as f32],
                    size: [base_r, base_r],
                    rotation: note.alpha_visual.angle_deg.to_radians(),
                    param0: approach_prog,
                    param1: if note.kind == NoteKind::TouchHold { 1.0 } else { 0.0 },
                    flags: if note.is_hanabi { 8 } else { 0 },
                    color: col,
                    accent: [1.0, 1.0, 1.0, 0.9],
                });

                // TouchHold 四色环形进度条
                if note.kind == NoteKind::TouchHold && dt_head <= 0.0 && note.hold_sec > 1e-4 {
                    let hold_prog = ((time_sec - note.time_sec) / note.hold_sec).clamp(0.0, 1.0) as f32;
                    for q in 0..4 {
                        let q_start = -FRAC_PI_2 as f32 + (q as f32) * (FRAC_PI_2 as f32);
                        let q_fill = ((hold_prog * 4.0) - q as f32).clamp(0.0, 1.0);
                        if q_fill > 0.001 {
                            touch_prims.push(DrawPrimitive {
                                kind: PrimKind::Arc,
                                pos: [center.x as f32, center.y as f32],
                                size: [base_r * 1.15, base_r * 1.15],
                                rotation: 0.0,
                                param0: q_start,
                                param1: (FRAC_PI_2 as f32) * q_fill,
                                flags: 0,
                                color: palette.touch_hold_quads[q],
                                accent: [0.0; 4],
                            });
                        }
                    }
                }
            }

            NoteKind::Slide => {
                // 5A. 星星头（若非无头）
                let dt_head = note.time_sec - time_sec;
                if !note.is_slide_no_head && !is_judged && dt_head >= -0.02 && dt_head <= ring_approach * 1.15 {
                    let raw_t = (1.0 - dt_head / ring_approach).clamp(0.0, 1.05);
                    let appear = (raw_t / 0.22).clamp(0.0, 1.0) as f32;
                    let rad = ring_r_spawn + (1.0 - ring_r_spawn) * raw_t;
                    let ang = if note.is_d_lane {
                        mapperdx_simai::geometry::de_angle_rad(note.lane)
                    } else {
                        button_angle_rad(note.lane)
                    };
                    let pos = Vec2::from_polar(rad, ang);
                    let col = note.alpha_visual.color.unwrap_or_else(|| {
                        if note.is_break {
                            palette.star_break
                        } else if note.is_each {
                            palette.star_each
                        } else {
                            palette.star_normal
                        }
                    });
                    let base_r = 0.115 * scale_mul * (0.45 + 0.55 * appear);
                    let rot = if note.is_fake_rotate {
                        (time_sec * 8.0) as f32
                    } else {
                        let spin = note.slides.first().map(|s| 1.0 / s.duration_sec.max(0.25)).unwrap_or(2.0);
                        (time_sec * spin * 2.5) as f32
                    };
                    star_prims.push(DrawPrimitive {
                        kind: PrimKind::Star,
                        pos: [pos.x as f32, pos.y as f32],
                        size: [base_r, base_r],
                        rotation: rot,
                        param0: 0.48,
                        param1: if note.slides.len() >= 2 { 1.0 } else { 0.0 },
                        flags: if note.is_ex { 2 } else { 0 },
                        color: [col[0], col[1], col[2], col[3] * appear * alpha_mul],
                        accent: palette.tap_ex_halo,
                    });
                }

                // 5B. 各条 Slide 轨迹箭头与沿轨运动的引导星
                let tracks_paths = &prepared.slide_paths[ni];
                for (ti, track) in note.slides.iter().enumerate() {
                    let t_start = track.start_time(note.time_sec);
                    let t_end = track.end_time(note.time_sec);
                    let track_appear_t = if note.is_slide_sudden {
                        note.time_sec
                    } else {
                        note.time_sec - ring_approach * 0.85
                    };
                    if time_sec < track_appear_t || time_sec > t_end + 0.18 {
                        continue;
                    }

                    // 轨迹到达终点时的收尾光效
                    if time_sec >= t_end {
                        if let Some(paths) = tracks_paths.get(ti) {
                            let prog = ((time_sec - t_end) / 0.18).clamp(0.0, 1.0) as f32;
                            for path in paths {
                                let (end_p, _) = path.sample(1.0);
                                burst_prims.push(make_burst(end_p, 0.15 * scale_mul, prog, palette.slide_normal));
                            }
                        }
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

                    let track_col = note.alpha_visual.color.unwrap_or_else(|| {
                        if track.is_mine || note.is_mine {
                            palette.mine_color
                        } else if track.is_break {
                            palette.slide_break
                        } else if note.is_each || note.slides.len() >= 2 {
                            palette.slide_each
                        } else {
                            palette.slide_normal
                        }
                    });
                    let track_col = [track_col[0], track_col[1], track_col[2], track_col[3] * fade_in * alpha_mul];

                    if let Some(paths) = tracks_paths.get(ti) {
                        for path in paths {
                            // 沿路径均匀铺设箭头（已划过部分自动消隐）
                            let spacing = 0.115_f64;
                            let count = ((path.total_len / spacing).ceil() as usize).clamp(4, 40);
                            for k in 1..count {
                                let u = k as f64 / count as f64;
                                if u < slide_prog {
                                    continue;
                                }
                                let (pos, dir) = path.sample(u);
                                slide_tracks_prims.push(DrawPrimitive {
                                    kind: PrimKind::Chevron,
                                    pos: [pos.x as f32, pos.y as f32],
                                    size: [0.068 * scale_mul, 0.068 * scale_mul],
                                    rotation: dir.angle() as f32,
                                    param0: 0.0,
                                    param1: 0.0,
                                    flags: 0,
                                    color: track_col,
                                    accent: [1.0, 1.0, 1.0, 0.6],
                                });
                            }

                            // 引导星：等待阶段在起点由小变大，启动后沿轨迹匀速滑动
                            if time_sec >= note.time_sec {
                                let (star_p, _) = path.sample(slide_prog);
                                let grow = if time_sec < t_start && track.wait_sec > 1e-4 {
                                    0.45 + 0.55 * ((time_sec - note.time_sec) / track.wait_sec).clamp(0.0, 1.0) as f32
                                } else {
                                    1.0
                                };
                                let star_col = if track.is_break {
                                    palette.star_break
                                } else if note.is_each || note.slides.len() >= 2 {
                                    palette.star_each
                                } else {
                                    palette.star_normal
                                };
                                star_prims.push(DrawPrimitive {
                                    kind: PrimKind::Star,
                                    pos: [star_p.x as f32, star_p.y as f32],
                                    size: [0.11 * scale_mul * grow, 0.11 * scale_mul * grow],
                                    rotation: (time_sec * 7.5) as f32,
                                    param0: 0.45,
                                    param1: 0.0,
                                    flags: 0,
                                    color: [star_col[0], star_col[1], star_col[2], star_col[3] * alpha_mul],
                                    accent: [1.0, 1.0, 1.0, 0.9],
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 星星显示顺序：默认新版（先出现者在上），旧版开启则反转
    if !cfg.legacy_star_order {
        star_prims.reverse();
    }

    // 按标准层级合成图元列表
    primitives.extend(noise_prims);
    primitives.extend(slide_tracks_prims);
    primitives.extend(touch_prims);
    primitives.extend(hold_prims);
    primitives.extend(tap_prims);
    primitives.extend(star_prims);
    primitives.extend(burst_prims);

    // 6. 求值 Alpha 画面后处理滤镜
    let post_effects = if cfg.enable_alpha_effects && chart.alpha_enabled {
        evaluate_post_effects(chart, time_sec)
    } else {
        PostEffectState::default()
    };

    // 7. 求值 Alpha 字幕
    let subtitles = if cfg.enable_alpha_effects && chart.alpha_enabled {
        evaluate_subtitles(chart, time_sec)
    } else {
        Vec::new()
    };

    // 8. 组装 HUD 数据快照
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
        background_color: palette.background,
        background_dim: cfg.background_dim,
        primitives,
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

fn make_burst(pos: Vec2, max_radius: f32, progress: f32, color: [f32; 4]) -> DrawPrimitive {
    let p = progress.clamp(0.0, 1.0);
    let r = max_radius * (0.45 + 0.85 * p);
    DrawPrimitive {
        kind: PrimKind::Burst,
        pos: [pos.x as f32, pos.y as f32],
        size: [r, r],
        rotation: p * 1.4,
        param0: p,
        param1: 0.0,
        flags: 0,
        color: [color[0], color[1], color[2], (1.0 - p) * 0.92],
        accent: [1.0, 1.0, 1.0, (1.0 - p) * 0.95],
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
