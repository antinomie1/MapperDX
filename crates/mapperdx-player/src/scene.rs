//! 22 层谱面场景评估器。
//!
//! 严格按 22 层层级从底到顶输出：
//! - `under_outline`: Alpha 噪声区（位于背景之上、中央 HUD 之下）
//! - `hud`: 中央 COMBO / ACHIEVEMENT / DX SCORE（位于 Layer 3，花火与 `outline.png` 之下）
//! - `firework`: Modern Firework GPU 参数（位于 Layer 4，`outline.png` 之下）
//! - `sprites`: 严格顺序：
//!   5. `backdrop` (`outline.png` 1080×1080 / `outline_area_labeled.png` / `JudgeLine_Magical.png`)
//!   6-7. `muri_pad` & `muri_action`
//!   8. `guide` (每颗单键同心 `NoteGuide` + Hold 尾 `Hold_End` + 同时押 `EachLine1..4`)
//!   9. `touch_hover` (Alpha 噪域)
//!   10. `track` (Slide & Wifi 轨道，使用 `slide_geom.bin` 街机精确坐标，倒序绘制！)
//!   11. `slide_motion` (Slide 等待星平滑放大与移动星、Wifi 3 移动星)
//!   12. `slide_shape` (Slide-OK `just_str` / `just_curv` / `just_wifi`，在音符之下！)
//!   13. `touch_judge` (Touch 金色光环 + 2×8 交错星芒，在 Touch 音符之下！)
//!   14. `head` (Tap / Hold 3-slice / Slide Head Star，含 EX 保护套精确叠层)
//!   15. `touch` (Touch 4 花瓣 + `border_2`/`border_3` 重叠框 + 中心点 + Alpha `touch_just`)
//!   16. `touch_hold` (4 扇叶 `fan3..fan0` + 中心点 + 顺时针 360° 扇形进度框)
//!   17. `judge_effect` (Hold 5 粒子持续光环 + Tap/Break 5 六边形集群爆发)
//!   18. `judge_text` (单键 `judge_text_normal` / `judge_text_break` 弹跳判定字)

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mapperdx_muri::{MuriAlertLevel, MuriReport};
use mapperdx_simai::{AlphaTarget, Chart, Note, NoteKind, SlideTrack};

use crate::alpha_filter::{
    ActiveCaption, AlphaFilterFrame, AlphaFilterTimeline, evaluate_alpha_captions,
    evaluate_alpha_display,
};
use crate::alpha_noise::{AlphaNoiseFrame, evaluate_alpha_noise};
use crate::alpha_visual::{AlphaScene, apply_alpha_visual as apply_alpha_vis};
use crate::config::{CenterDisplayMode, FireworkStyle, JudgeLineStyle, PlayerConfig};
use crate::effects::{
    ModernFireworkState, emit_judge_effects_layer, emit_judge_text_layer, emit_slide_judge_shape,
    emit_touch_judge_layer, evaluate_modern_firework,
};
use crate::skin::SpriteId;
use crate::slide_geom::{
    BakedSlideSegment, BakedWifi, SlideJudgeKind, bake_slide_segment, bake_wifi_ex,
    sample_star_along,
};
use crate::standard_firework::{StandardFireworkState, evaluate_standard_firework};
use crate::timing::{
    EACH_LINE_SOURCE_RADII, HOLD_CAP_RATIO_DEN, HOLD_CAP_RATIO_NUM, HOLD_TARGET_WIDTH,
    LOGICAL_CANVAS_CENTER, LOGICAL_CANVAS_SIZE, LOGICAL_DISTANCE_EDGE, LOGICAL_DISTANCE_TAP,
    NOTE_GUIDE_SOURCE_RADIUS, SKIN_ASSET_SCALE, SLIDE_SHRINK_DURATION_SEC,
    SLIDE_SPAWN_STAR_RELATIVE_SCALE, SLIDE_TRACK_SCALE, STAR_ASSET_SCALE, TOUCH_ASSET_SCALE,
    TOUCH_CLOSED_OFFSET, TOUCH_HOLD_CLOSED_OFFSET, TOUCH_HOLD_START_OFFSET, TOUCH_START_OFFSET,
    animated_sprite_wave, display_touch_offset, lane_rotation_degrees_ex,
    lane_rotation_degrees_for_index, lane_unit_vector_ex, sample_hold_tail_guide_approach,
    sample_slide_track_pre_trace_opacity, sample_tap_approach,
    slide_head_rotate_speed_deg_per_sec, slide_track_timing, tap_timing, touch_logical_offset,
    touch_pad_logical_point_for_mode, touch_pre_hit_alpha, touch_timing, wrapped_lane,
};

/// 精灵材质效果类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteEffect {
    None,
    /// Hold 按下期间高光呼吸：`brightness = 0.95 + abs(wave) * 0.5`
    HoldShine,
    /// Break 闪光：`brightness = 0.95 + max(wave * 0.65, 0)`，`contrast = 1 + min(wave * -0.55, 0)`
    BreakAnimate,
    /// 地雷灰度：`dot(c, 0.299/0.587/0.114)`
    MineGray,
    /// Alpha 保留白边与暗廓的染色（`tintNote`）
    NoteColorTint,
    /// EX 保护套精确叠色（对齐 `composeOverlayImage(mix=0.82/0.85, lighten=0.18/0.20)`）
    ExOverlay,
    /// TouchHold 12 点钟方向顺时针扇形裁切进度（`arc_progress` ∈ `0..=1`）
    ArcClip,
}

/// 单个待渲染精灵（坐标、尺寸均以 `540.0` 逻辑空间为准，中心 `(0, 0)`，Y 向下，顺时针角 `rot_deg`）。
#[derive(Debug, Clone, Copy)]
pub struct SpriteDraw {
    pub sprite: SpriteId,
    /// 相对盘面中心的逻辑坐标（`[-270, +270]`，Y 向下）
    pub cx: f32,
    pub cy: f32,
    /// 逻辑宽度（540 空间）
    pub width: f32,
    /// 逻辑高度（540 空间；若为 `<= 0.0`，渲染器自动按 `width / entry.aspect()` 计算！）
    pub height: f32,
    /// 顺时针旋转角度（度）
    pub rot_deg: f32,
    /// 局部子纹理裁剪矩形（归一化 `[0, 1]`）
    pub sub_uv: [f32; 4],
    /// 不透明度 `0..=1`
    pub opacity: f32,
    /// 附加着色 RGB（用于 `NoteColorTint`、`ExOverlay` 或 `WhitePixel` 染色）
    pub tint: [f32; 3],
    /// 精灵材质效果
    pub effect: SpriteEffect,
    /// 额外参数：`ArcClip` 时为进度 `0..=1`；`ExOverlay` 时为 `mix`（0.82 或 0.85）
    pub extra: f32,
    /// 可选自定义图片索引（指向 `FrameScene::custom_images`，用于 `~[img.png]`）
    pub custom_image_idx: Option<u32>,
}

impl SpriteDraw {
    #[inline]
    pub fn logical(
        sprite: SpriteId,
        cx: f32,
        cy: f32,
        width: f32,
        height: f32,
        rot_deg: f32,
        opacity: f32,
    ) -> Self {
        Self {
            sprite,
            cx,
            cy,
            width,
            height,
            rot_deg,
            sub_uv: [0.0, 0.0, 1.0, 1.0],
            opacity,
            tint: [1.0, 1.0, 1.0],
            effect: SpriteEffect::None,
            extra: 0.0,
            custom_image_idx: None,
        }
    }
}

/// 可选外部实时游玩判定状态（供游戏前端接入）。
#[derive(Debug, Clone, Default)]
pub struct GameplayState {
    pub judged_notes: HashMap<usize, f64>,
    pub live_combo: Option<u32>,
    pub live_achievement_pct: Option<f64>,
    pub live_dx_score: Option<u32>,
}

/// HUD 统计快照。
#[derive(Debug, Clone, Default)]
pub struct HudSnapshot {
    pub combo: u32,
    pub total_judgements: u32,
    pub achievement_pct: f64,
    pub dx_score: u32,
    pub max_dx_score: u32,
    pub current_bpm: f64,
    pub time_sec: f64,
}

/// 单帧评估结果（可直接喂给 `WgpuChartRenderer` 或 `CpuChartRenderer`）。
#[derive(Debug, Clone)]
pub struct FrameScene {
    pub time_sec: f64,
    /// `layout_square_scale`（默认 `0.95`，盘面正方形占视口短边比例）
    pub layout_square_scale: f32,
    /// 有背景媒体时的圆盘内/外亮度（无背景时内圆自动纯黑）
    pub bg_brightness_inner: f32,
    pub bg_brightness_outer: f32,
    /// Alpha 模式下延迟外圈压暗遮罩至音符层之上（将圆外飞入音符一并压暗，不遮挡 Layer 17/18 判定特效）
    pub defer_outer_cover: bool,
    /// `sprites` 中 Layer 17/18（按键判定爆发特效与判定文字）开始的索引
    pub judge_effect_start: usize,
    /// 动画闪光正弦波 `sin(t * 12.5)`
    pub anim_wave: f32,
    /// Layer 1-2: Alpha 33 区 Voronoi 噪域网格
    pub noise: AlphaNoiseFrame,
    /// Layer 2: 中央 HUD 模式（渲染在花火与外圈之下，仅跟随 MOVE 平移）
    pub center_display_mode: CenterDisplayMode,
    /// 中央 HUD 不透明度（响应 `<COMBODISPLAY*(...)>` 过渡）
    pub center_display_opacity: f32,
    /// Layer 4: Modern Firework GPU 状态（渲染在 `outline.png` 之下！）
    pub firework: Option<ModernFireworkState>,
    /// Layer 4: 官机标准烟花 GPU 状态（渲染在 `outline.png` 之下）
    pub standard_firework: Option<StandardFireworkState>,
    /// Layer 5: 判定圈底图精灵（仅跟随 MOVE 平移，不随 ROTATE/FLIP 旋转翻转）
    pub backdrop_sprites: Vec<SpriteDraw>,
    /// Layer 6..18: 按层级顺序排列的全部音符与判定特效精灵（跟随完整 MOVE + ROTATE + FLIP）
    pub sprites: Vec<SpriteDraw>,
    /// 本帧引用的相对自定义贴图路径表（由 `SpriteDraw::custom_image_idx` 索引）
    pub custom_images: Vec<String>,
    /// 活跃 Alpha `<TEXT*(...)>` 字幕列表（叠加于最顶层，不被滤镜模糊）
    pub captions: Vec<ActiveCaption>,
    /// 完整 Alpha 全屏滤镜帧（29 种滤镜与镜头变换）
    pub alpha_filter: AlphaFilterFrame,
    pub hud: HudSnapshot,
}

/// 预烘焙后的整条 Slide / Wifi 轨道。
#[derive(Debug, Clone)]
pub enum BakedTrack {
    Slide {
        segments: Vec<BakedSlideSegment>,
        /// 各段按箭头数/长度比例分配的 `(start_t, duration)` 归一化权重
        seg_fracs: Vec<(f64, f64)>,
        total_arrows: usize,
        end_lane: u8,
        end_judge_kind: SlideJudgeKind,
        native_track_len: f64,
    },
    Wifi(BakedWifi),
}

impl BakedTrack {
    pub fn native_track_len(&self) -> f64 {
        match self {
            Self::Slide { native_track_len, .. } => *native_track_len,
            Self::Wifi(w) => w.native_track_len,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct JudgementEvent {
    time_sec: f64,
    base_weight: f64,
    is_break: bool,
}

/// 预烘焙谱面缓存（单次加载烘焙所有 Slide/Wifi 精确街机几何、借用轨迹与判定事件表）。
#[derive(Debug, Clone)]
pub struct PreparedChart {
    pub chart: Chart,
    pub baked_slides: HashMap<(usize, usize), BakedTrack>,
    /// 借用轨迹载体（`~[1-5[4:1]]`）预烘焙轨迹表（按 note_idx 索引）
    pub baked_carriers: HashMap<usize, BakedTrack>,
    /// 同一 `(note.time_sec_ms, lane, is_d_lane)` 下最大旋转角速度的 Slide 代表索引
    pub slide_head_reps: HashSet<usize>,
    pub alpha_filter_timeline: AlphaFilterTimeline,
    alpha_scene_cache: Arc<Mutex<Option<Arc<AlphaScene>>>>,
    judgements: Vec<JudgementEvent>,
    total_base_weight: f64,
    total_breaks: u32,
}

impl PreparedChart {
    pub fn new(chart: Chart) -> Self {
        let mut baked_slides = HashMap::new();
        let mut baked_carriers = HashMap::new();
        let mut judgements = Vec::with_capacity(chart.notes.len() * 2);
        let mut total_base_weight = 0.0;
        let mut total_breaks = 0u32;

        // 挑选同头多滑条的代表星
        let mut rep_map: HashMap<(u64, u8, bool), (usize, f64)> = HashMap::new();

        for (ni, note) in chart.notes.iter().enumerate() {
            if note.borrowed_track.is_none() && !note.is_mine {
                match note.kind {
                    NoteKind::Tap | NoteKind::Touch => {
                        if !note.is_fake {
                            let w = if note.is_break { 5.0 } else { 1.0 };
                            total_base_weight += w;
                            if note.is_break {
                                total_breaks += 1;
                            }
                            judgements.push(JudgementEvent {
                                time_sec: note.time_sec,
                                base_weight: w,
                                is_break: note.is_break,
                            });
                        }
                    }
                    NoteKind::Hold | NoteKind::TouchHold => {
                        if !note.is_fake {
                            let w = if note.is_break { 5.0 } else { 2.0 };
                            total_base_weight += w;
                            if note.is_break {
                                total_breaks += 1;
                            }
                            judgements.push(JudgementEvent {
                                time_sec: note.time_sec + note.hold_sec.max(0.0),
                                base_weight: w,
                                is_break: note.is_break,
                            });
                        }
                    }
                    NoteKind::Slide => {
                        if !note.is_slide_no_head && !note.is_fake {
                            let w = if note.is_break { 5.0 } else { 1.0 };
                            total_base_weight += w;
                            if note.is_break {
                                total_breaks += 1;
                            }
                            judgements.push(JudgementEvent {
                                time_sec: note.time_sec,
                                base_weight: w,
                                is_break: note.is_break,
                            });
                        }
                        for tr in &note.slides {
                            if !tr.is_mine && !tr.is_fake {
                                let w = if tr.is_break { 5.0 } else { 3.0 };
                                total_base_weight += w;
                                if tr.is_break {
                                    total_breaks += 1;
                                }
                                judgements.push(JudgementEvent {
                                    time_sec: tr.end_time(note.time_sec),
                                    base_weight: w,
                                    is_break: tr.is_break,
                                });
                            }
                        }
                    }
                    NoteKind::NoiseZone => {}
                }
            }

            if let Some(bt) = &note.borrowed_track {
                baked_carriers.insert(ni, bake_track(bt, note.lane));
            }

            if note.kind == NoteKind::Slide {
                let mut fastest_rot = 0.0_f64;
                for (ti, tr) in note.slides.iter().enumerate() {
                    let baked = bake_track(tr, note.lane);
                    let rot_spd = slide_head_rotate_speed_deg_per_sec(
                        baked.native_track_len(),
                        tr.duration_sec.max(0.05),
                    );
                    if rot_spd < fastest_rot {
                        fastest_rot = rot_spd;
                    }
                    baked_slides.insert((ni, ti), baked);
                }
                if !note.is_slide_no_head {
                    let key = (
                        (note.time_sec * 1000.0).round() as u64,
                        note.lane,
                        note.is_d_lane,
                    );
                    rep_map
                        .entry(key)
                        .and_modify(|e| {
                            if fastest_rot < e.1 {
                                *e = (ni, fastest_rot);
                            }
                        })
                        .or_insert((ni, fastest_rot));
                }
            }
        }

        let slide_head_reps: HashSet<usize> = rep_map.values().map(|v| v.0).collect();
        judgements.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));

        let alpha_filter_timeline = AlphaFilterTimeline::compile(&chart.alpha_events);
        Self {
            chart,
            baked_slides,
            baked_carriers,
            slide_head_reps,
            alpha_filter_timeline,
            alpha_scene_cache: Arc::new(Mutex::new(None)),
            judgements,
            total_base_weight,
            total_breaks,
        }
    }

    /// 获取或按当前 `(note_speed, touch_speed)` 懒构建缓存的 `AlphaScene`。
    pub fn alpha_scene(&self, cfg: &PlayerConfig) -> Option<Arc<AlphaScene>> {
        if !cfg.enable_alpha_effects
            || (!self.chart.alpha_enabled && self.chart.alpha_events.is_empty())
        {
            return None;
        }
        let mut guard = self.alpha_scene_cache.lock().unwrap();
        if let Some(existing) = guard.as_ref()
            && (existing.tap_flow_speed - cfg.note_speed).abs() < 1e-9
            && (existing.touch_flow_speed - cfg.touch_speed).abs() < 1e-9
        {
            return Some(Arc::clone(existing));
        }
        let built = Arc::new(AlphaScene::build(
            &self.chart,
            &self.baked_slides,
            cfg.note_speed,
            cfg.touch_speed,
        ));
        *guard = Some(Arc::clone(&built));
        Some(built)
    }

    /// 零分配快速查询任意时刻的 HUD 快照（`O(log N)` 二分查找）。
    pub fn hud_at(&self, time_sec: f64) -> HudSnapshot {
        let count = self.judgements.partition_point(|e| e.time_sec <= time_sec + 1e-6);
        let mut gained_weight = 0.0;
        let mut gained_breaks = 0u32;
        for ev in &self.judgements[..count] {
            gained_weight += ev.base_weight;
            if ev.is_break {
                gained_breaks += 1;
            }
        }
        let base_pct = if self.total_base_weight > 0.0 {
            (gained_weight / self.total_base_weight) * 100.0
        } else {
            0.0
        };
        let break_bonus = if self.total_breaks > 0 {
            gained_breaks as f64 / self.total_breaks as f64
        } else {
            0.0
        };
        let total = self.judgements.len() as u32;
        let current_bpm = self
            .chart
            .bpm_changes
            .iter()
            .rev()
            .find(|b| b.time_sec <= time_sec + 1e-6)
            .or_else(|| self.chart.bpm_changes.first())
            .map(|b| b.bpm)
            .unwrap_or(120.0);
        HudSnapshot {
            combo: count as u32,
            total_judgements: total,
            achievement_pct: base_pct + break_bonus,
            dx_score: (count as u32) * 3,
            max_dx_score: total * 3,
            current_bpm,
            time_sec,
        }
    }
}

fn bake_track(tr: &SlideTrack, fallback_lane: u8) -> BakedTrack {
    if tr.is_wifi() {
        let first = tr.segments.first();
        let start = first
            .map(|s| s.start.lane_or_zero())
            .filter(|&l| (1..=8).contains(&l))
            .unwrap_or(fallback_lane);
        let start_d = first.is_some_and(|s| s.start.is_d_zone());
        let end_d = first.is_some_and(|s| s.end.is_d_zone());
        return BakedTrack::Wifi(bake_wifi_ex(start, start_d, end_d));
    }

    let mut segments = Vec::with_capacity(tr.segments.len());
    let mut total_arrows = 0usize;
    let mut seg_weights = Vec::with_capacity(tr.segments.len());
    let has_per_seg_timing = tr.segments.iter().all(|s| s.duration_sec.is_some());
    for seg in &tr.segments {
        let b = bake_slide_segment(seg);
        let weight = if has_per_seg_timing {
            seg.duration_sec.unwrap_or(0.01).max(1e-4)
        } else {
            let mut slen = 0.0_f64;
            for i in 1..b.samples.len() {
                slen += (b.samples[i].x - b.samples[i - 1].x)
                    .hypot(b.samples[i].y - b.samples[i - 1].y) as f64;
            }
            slen.max(1.0)
        };
        seg_weights.push(weight);
        total_arrows += b.total_arrows;
        segments.push(b);
    }

    let sum_w: f64 = seg_weights.iter().sum::<f64>().max(1e-6);
    let mut seg_fracs = Vec::with_capacity(segments.len());
    let mut acc = 0.0_f64;
    for w in &seg_weights {
        let f = *w / sum_w;
        seg_fracs.push((acc, f));
        acc += f;
    }

    let (end_lane, end_judge_kind) = segments
        .last()
        .map(|s| (s.end_lane, s.judge_kind))
        .unwrap_or((fallback_lane, SlideJudgeKind::Straight));

    BakedTrack::Slide {
        native_track_len: (total_arrows + segments.len()) as f64,
        segments,
        seg_fracs,
        total_arrows,
        end_lane,
        end_judge_kind,
    }
}

fn ex_tint_color(is_break: bool, is_each: bool) -> [f32; 3] {
    if is_break {
        [0xF5 as f32 / 255.0, 0x9E as f32 / 255.0, 0x0B as f32 / 255.0]
    } else if is_each {
        [1.0, 0xF0 as f32 / 255.0, 0x5C as f32 / 255.0]
    } else {
        [1.0, 0x9F as f32 / 255.0, 0xD6 as f32 / 255.0]
    }
}

fn ex_star_tint_color(is_break: bool, is_each: bool) -> [f32; 3] {
    if is_break {
        [0xF5 as f32 / 255.0, 0x9E as f32 / 255.0, 0x0B as f32 / 255.0]
    } else if is_each {
        [1.0, 0xF0 as f32 / 255.0, 0x5C as f32 / 255.0]
    } else {
        [0x6F as f32 / 255.0, 0xB6 as f32 / 255.0, 1.0]
    }
}

/// 评估单帧完整 22 层场景。
pub fn evaluate_scene(
    prepared: &PreparedChart,
    time_sec: f64,
    cfg: &PlayerConfig,
    muri: Option<&MuriReport>,
    gameplay: Option<&GameplayState>,
) -> FrameScene {
    let chart = &prepared.chart;
    let note_scale = cfg.note_scale.clamp(0.5, 1.6);

    let mut backdrop_sprites = Vec::with_capacity(4);
    let mut sprites = Vec::with_capacity(512);
    let mut custom_images: Vec<String> = Vec::new();

    let alpha_scene = prepared.alpha_scene(cfg);
    let alpha_active = alpha_scene.is_some();
    let alpha_filter = if alpha_active {
        prepared.alpha_filter_timeline.frame_at(time_sec)
    } else {
        AlphaFilterFrame {
            second: time_sec,
            ..Default::default()
        }
    };
    let alpha_display = if alpha_active {
        Some(evaluate_alpha_display(
            &chart.alpha_events,
            time_sec,
            cfg.background_brightness_inner,
            cfg.background_brightness_outer,
            cfg.center_display,
            cfg.show_judge_text,
        ))
    } else {
        None
    };

    // ------------------------------------------------------------------------
    // Alpha 全屏滤镜、显示控制与字幕评估
    // ------------------------------------------------------------------------
    let mut judge_line_alpha = 1.0_f32;
    let mut judge_area_alpha = 0.0_f32;
    let mut judge_line_color: Option<[f32; 3]> = None;
    let mut judge_line_expanded = false;
    let mut judge_line_expand_rot = 0.0_f32;
    let mut force_line_style: Option<i32> = None;
    let mut bg_inner = cfg.background_brightness_inner.clamp(0.0, 1.0);
    let mut bg_outer = cfg.background_brightness_outer.clamp(0.0, 1.0);
    let mut center_display_mode = cfg.center_display;
    let mut center_display_opacity = if cfg.center_display == CenterDisplayMode::Off {
        0.0_f32
    } else {
        1.0
    };
    let mut show_judge_text_opacity = if cfg.show_judge_text { 1.0_f32 } else { 0.0 };

    if let Some(disp) = alpha_display {
        bg_inner = disp.bg_brightness_inner;
        bg_outer = disp.bg_brightness_outer;
        center_display_mode = if disp.center_opacity > 0.01 {
            disp.center_mode
        } else {
            CenterDisplayMode::Off
        };
        center_display_opacity = disp.center_opacity;
        show_judge_text_opacity = disp.show_judge_text_opacity;
        if disp.line_override {
            judge_line_alpha = (disp.line_opacity * disp.line_color[3]).clamp(0.0, 1.0);
            judge_area_alpha = disp.area_opacity;
            if disp.line_style >= 0 {
                force_line_style = Some(disp.line_style);
            }
            if (disp.line_color[0] - 1.0).abs() > 1e-4
                || (disp.line_color[1] - 1.0).abs() > 1e-4
                || (disp.line_color[2] - 1.0).abs() > 1e-4
            {
                judge_line_color = Some([
                    disp.line_color[0],
                    disp.line_color[1],
                    disp.line_color[2],
                ]);
            }
            judge_line_expanded = disp.expanded;
            judge_line_expand_rot = disp.expand_degrees;
        }
    }

    let captions = if cfg.enable_alpha_effects {
        evaluate_alpha_captions(&chart.alpha_events, time_sec)
    } else {
        Vec::new()
    };

    // ------------------------------------------------------------------------
    // Layer 1-2: Alpha 33 区 Voronoi 噪域网格（预警轮廓 + 激活噪域）
    // ------------------------------------------------------------------------
    let noise = if cfg.enable_alpha_effects {
        evaluate_alpha_noise(chart, alpha_scene.as_deref(), time_sec)
    } else {
        AlphaNoiseFrame::default()
    };

    // ------------------------------------------------------------------------
    // Layer 4: Standard / Modern Firework（位于 outline.png 之下！）
    // ------------------------------------------------------------------------
    let (firework, standard_firework) = match cfg.firework_style {
        FireworkStyle::Standard => (
            None,
            evaluate_standard_firework(&chart.notes, time_sec, 1.0, alpha_active),
        ),
        FireworkStyle::Modern => (
            evaluate_modern_firework(&chart.notes, time_sec, alpha_active),
            None,
        ),
    };

    // ------------------------------------------------------------------------
    // Layer 5: Backdrop（仅跟随 MOVE 平移，不随 ROTATE/FLIP 旋转）
    // ------------------------------------------------------------------------
    if judge_area_alpha > 0.005 {
        backdrop_sprites.push(SpriteDraw::logical(
            SpriteId::OutlineArea,
            0.0,
            0.0,
            LOGICAL_CANVAS_SIZE,
            LOGICAL_CANVAS_SIZE,
            0.0,
            judge_area_alpha,
        ));
    }
    if judge_line_alpha > 0.005 {
        let outline_sprite = match force_line_style {
            Some(0) => None,
            Some(2) => Some(SpriteId::Outline),
            Some(3) => Some(SpriteId::JudgeLineMagical),
            Some(_) => Some(SpriteId::Outline),
            None => match cfg.judge_line_style {
                JudgeLineStyle::Default => Some(SpriteId::Outline),
                JudgeLineStyle::SensorArea => Some(SpriteId::OutlineAreaLabeled),
                JudgeLineStyle::Magical => Some(SpriteId::JudgeLineMagical),
                JudgeLineStyle::Hidden => None,
            },
        };
        if let Some(spr) = outline_sprite {
            let mut d = SpriteDraw::logical(
                spr,
                0.0,
                0.0,
                LOGICAL_CANVAS_SIZE,
                LOGICAL_CANVAS_SIZE,
                0.0,
                judge_line_alpha,
            );
            if let Some(rgb) = judge_line_color {
                d.tint = rgb;
                d.effect = SpriteEffect::NoteColorTint;
            }
            backdrop_sprites.push(d);
        }
        // JUDGELINEEXPAND：在主判定圈上叠加第二圈旋转展开白环
        if judge_line_expanded {
            backdrop_sprites.push(SpriteDraw::logical(
                SpriteId::Outline,
                0.0,
                0.0,
                LOGICAL_CANVAS_SIZE,
                LOGICAL_CANVAS_SIZE,
                judge_line_expand_rot,
                judge_line_alpha,
            ));
        }
    }
    if cfg.show_touch_grid && !matches!(cfg.judge_line_style, JudgeLineStyle::SensorArea) {
        backdrop_sprites.push(SpriteDraw::logical(
            SpriteId::OutlineAreaLabeled,
            0.0,
            0.0,
            LOGICAL_CANVAS_SIZE,
            LOGICAL_CANVAS_SIZE,
            0.0,
            0.60,
        ));
    }

    // ------------------------------------------------------------------------
    // Layer 6-7: Muri 无理传感器高亮叠层
    // ------------------------------------------------------------------------
    if cfg.show_muri_overlay
        && let Some(rep) = muri
    {
        for occ in &rep.pad_windows {
            if time_sec >= occ.start_sec && time_sec <= occ.end_sec {
                let (lx, ly) =
                    touch_pad_logical_point_for_mode(occ.pad.ring, occ.pad.index, alpha_active);
                let mut d = SpriteDraw::logical(
                    SpriteId::TouchHover,
                    lx - LOGICAL_CANVAS_CENTER,
                    ly - LOGICAL_CANVAS_CENTER,
                    58.0,
                    58.0,
                    0.0,
                    0.42,
                );
                d.tint = [0.22, 0.74, 0.97];
                d.effect = SpriteEffect::NoteColorTint;
                sprites.push(d);
            }
        }
        for diag in &rep.diagnostics {
            if (time_sec - diag.time_sec).abs() <= 0.35
                && let Some(pad) = diag.pad
            {
                let (lx, ly) = touch_pad_logical_point_for_mode(pad.ring, pad.index, alpha_active);
                let pulse = 1.0 - ((time_sec - diag.time_sec).abs() / 0.35) as f32;
                let mut d = SpriteDraw::logical(
                    SpriteId::TouchHover,
                    lx - LOGICAL_CANVAS_CENTER,
                    ly - LOGICAL_CANVAS_CENTER,
                    72.0,
                    72.0,
                    0.0,
                    0.68 * pulse,
                );
                d.tint = if diag.level == MuriAlertLevel::Muri {
                    [1.0, 0.25, 0.28]
                } else {
                    [1.0, 0.76, 0.16]
                };
                d.effect = SpriteEffect::NoteColorTint;
                sprites.push(d);
            }
        }
    }

    // ------------------------------------------------------------------------
    // Layer 8: Guide（每颗音符同心 NoteGuide + HoldEnd + 同时押 EachLine1..4）
    // ------------------------------------------------------------------------
    if cfg.show_guide_arcs {
        emit_guide_layer(prepared, alpha_scene.as_deref(), time_sec, cfg, &mut sprites);
    }

    // ------------------------------------------------------------------------
    // Layer 10: Track（Slide & Wifi 轨道，严格倒序绘制！）
    // ------------------------------------------------------------------------
    emit_track_layer(
        prepared,
        alpha_scene.as_deref(),
        time_sec,
        cfg,
        &mut custom_images,
        &mut sprites,
    );

    // ------------------------------------------------------------------------
    // Layer 11: SlideMotion（Slide 等待星 + 移动星、Wifi 3 颗同步移动星）
    // ------------------------------------------------------------------------
    emit_slide_motion_layer(prepared, alpha_scene.as_deref(), time_sec, cfg, &mut sprites);

    // ------------------------------------------------------------------------
    // Layer 12: SlideShape（Slide-OK `just_str/curv/wifi`，在轨道之上、音符之下！）
    // ------------------------------------------------------------------------
    if cfg.show_slide_judge {
        for (ni, note) in chart.notes.iter().enumerate() {
            if note.kind != NoteKind::Slide {
                continue;
            }
            for (ti, tr) in note.slides.iter().enumerate() {
                if tr.is_mine || tr.is_fake {
                    continue;
                }
                let end_sec = tr.end_time(note.time_sec);
                let Some(baked) = prepared.baked_slides.get(&(ni, ti)) else {
                    continue;
                };
                match baked {
                    BakedTrack::Wifi(w) => {
                        emit_slide_judge_shape(
                            end_sec,
                            time_sec,
                            w.end_lane,
                            SlideJudgeKind::Wifi,
                            None,
                            &mut sprites,
                        );
                    }
                    BakedTrack::Slide {
                        segments,
                        end_lane,
                        end_judge_kind,
                        ..
                    } => {
                        emit_slide_judge_shape(
                            end_sec,
                            time_sec,
                            *end_lane,
                            *end_judge_kind,
                            segments.last(),
                            &mut sprites,
                        );
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // Layer 13: TouchJudge（Touch 判定光环 + 2×8 交错星芒，在 Touch 音符之下！）
    // ------------------------------------------------------------------------
    emit_touch_judge_layer(&chart.notes, time_sec, note_scale, alpha_active, &mut sprites);

    // ------------------------------------------------------------------------
    // Layer 14: Head（Tap / Hold 3-slice / Slide Head Star + 借用轨迹载体）
    // ------------------------------------------------------------------------
    emit_head_layer(
        prepared,
        alpha_scene.as_deref(),
        time_sec,
        cfg,
        gameplay,
        &mut custom_images,
        &mut sprites,
    );
    if alpha_active {
        emit_carrier_layer(
            prepared,
            alpha_scene.as_deref(),
            time_sec,
            cfg,
            &mut custom_images,
            &mut sprites,
        );
    }

    // ------------------------------------------------------------------------
    // Layer 15: Touch（4 花瓣 + border_2/border_3 重叠队列 + 中心点 + Alpha touch_just）
    // ------------------------------------------------------------------------
    emit_touch_layer(
        prepared,
        alpha_scene.as_deref(),
        time_sec,
        cfg,
        gameplay,
        &mut custom_images,
        &mut sprites,
    );

    // ------------------------------------------------------------------------
    // Layer 16: TouchHold（fan3->fan0 + 中心点 + 顺时针 360° 进度弧）
    // ------------------------------------------------------------------------
    emit_touch_hold_layer(
        prepared,
        alpha_scene.as_deref(),
        time_sec,
        cfg,
        gameplay,
        &mut custom_images,
        &mut sprites,
    );

    // ------------------------------------------------------------------------
    // Layer 17: JudgeEffect（Hold 5 粒子光环 + Tap/Break 5 六边形爆发）
    // 记录起始索引：Alpha 外圈延迟压暗遮罩必须画在此之前，避免遮蔽按键特效与判定文字
    // ------------------------------------------------------------------------
    let judge_effect_start = sprites.len();
    emit_judge_effects_layer(&chart.notes, time_sec, note_scale, alpha_active, &mut sprites);

    // ------------------------------------------------------------------------
    // Layer 18: ChartReview JudgeTextOnly（单键判定文字，位于最顶层！）
    // ------------------------------------------------------------------------
    if show_judge_text_opacity > 0.001 {
        let jt_start = sprites.len();
        emit_judge_text_layer(&chart.notes, time_sec, alpha_active, &mut sprites);
        if show_judge_text_opacity < 0.999 {
            for sp in &mut sprites[jt_start..] {
                sp.opacity *= show_judge_text_opacity;
            }
        }
    }

    // HUD 快照
    let mut hud = prepared.hud_at(time_sec);
    if let Some(gp) = gameplay {
        if let Some(c) = gp.live_combo {
            hud.combo = c;
        }
        if let Some(a) = gp.live_achievement_pct {
            hud.achievement_pct = a;
        }
        if let Some(d) = gp.live_dx_score {
            hud.dx_score = d;
        }
    }

    FrameScene {
        time_sec,
        layout_square_scale: cfg.layout_square_scale.clamp(0.5, 1.0),
        bg_brightness_inner: bg_inner,
        bg_brightness_outer: bg_outer,
        defer_outer_cover: alpha_active,
        judge_effect_start,
        anim_wave: animated_sprite_wave(time_sec),
        noise,
        center_display_mode,
        center_display_opacity,
        firework,
        standard_firework,
        backdrop_sprites,
        sprites,
        custom_images,
        captions,
        alpha_filter,
        hud,
    }
}

fn intern_custom_image(table: &mut Vec<String>, path: Option<&str>) -> Option<u32> {
    let p = path?;
    if p.is_empty() {
        return None;
    }
    if let Some(pos) = table.iter().position(|s| s == p) {
        return Some(pos as u32);
    }
    let idx = table.len() as u32;
    table.push(p.to_owned());
    Some(idx)
}

// ============================================================================
// Layer 8: Guide（单键 NoteGuide 同心弧 + HoldEnd + 同时押 EachLine1..4）
// ============================================================================

fn emit_guide_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    out: &mut Vec<SpriteDraw>,
) {
    let mut each_groups: HashMap<i64, Vec<(usize, &Note)>> = HashMap::new();

    for (ni, note) in prepared.chart.notes.iter().enumerate() {
        if note.borrowed_track.is_some() {
            continue;
        }
        match note.kind {
            NoteKind::Tap | NoteKind::Slide => {
                if note.kind == NoteKind::Slide
                    && (note.is_slide_no_head || !prepared.slide_head_reps.contains(&ni))
                {
                    continue;
                }
                let head_end = if note.is_fake {
                    note.time_sec + 0.15
                } else {
                    note.time_sec
                };
                if time_sec > head_end {
                    continue;
                }
                let approach = if let Some(al) = alpha {
                    al.ring(note, ni, time_sec, false)
                } else {
                    let timing = tap_timing(cfg.note_speed * note.hs);
                    sample_tap_approach(time_sec - note.time_sec, timing)
                };
                if approach.scale <= 0.3 {
                    continue;
                }
                let guide_sprite = if note.is_mine {
                    SpriteId::NoteGuideMine
                } else if note.is_break {
                    SpriteId::NoteGuideBreak
                } else if note.is_each {
                    SpriteId::NoteGuideEach
                } else if note.kind == NoteKind::Slide || note.is_force_star {
                    SpriteId::NoteGuideSlide
                } else {
                    SpriteId::NoteGuideNormal
                };
                let guide_r = if alpha.is_some() {
                    approach.distance.abs()
                } else {
                    approach
                        .distance
                        .abs()
                        .clamp(LOGICAL_DISTANCE_TAP, LOGICAL_DISTANCE_EDGE)
                };
                if guide_r > 0.05 {
                    let sz = 540.0 * (guide_r / NOTE_GUIDE_SOURCE_RADIUS);
                    let opp = if approach.distance < 0.0 { 180.0 } else { 0.0 };
                    let mut d = SpriteDraw::logical(
                        guide_sprite,
                        0.0,
                        0.0,
                        sz,
                        sz,
                        lane_rotation_degrees_ex(note.lane, note.is_d_lane) + opp,
                        1.0,
                    );
                    if note.is_mine {
                        d.effect = SpriteEffect::MineGray;
                    }
                    if let Some(al) = alpha {
                        let vis = al.visual(note, ni, time_sec, AlphaTarget::Global, None);
                        d.opacity *= vis.opacity;
                        if let Some(rgb) = vis.color {
                            d.tint = rgb;
                            d.effect = SpriteEffect::NoteColorTint;
                        }
                    }
                    out.push(d);
                }

                if note.is_each && !note.is_mine {
                    let key = (note.time_sec * 1_000_000.0).round() as i64;
                    each_groups.entry(key).or_default().push((ni, note));
                }
            }
            NoteKind::Hold => {
                let end_sec = note.time_sec + note.hold_sec.max(0.0);
                let display_end = if note.is_fake { end_sec + 0.15 } else { end_sec };
                if time_sec > display_end {
                    continue;
                }
                let timing = tap_timing(cfg.note_speed * note.hs);
                let approach = if let Some(al) = alpha {
                    al.ring(note, ni, time_sec, false)
                } else {
                    sample_tap_approach(time_sec - note.time_sec, timing)
                };
                if approach.scale <= 0.3 {
                    continue;
                }
                let guide_sprite = if note.is_mine {
                    SpriteId::NoteGuideMine
                } else if note.is_break {
                    SpriteId::NoteGuideBreak
                } else if note.is_each {
                    SpriteId::NoteGuideEach
                } else {
                    SpriteId::NoteGuideNormal
                };
                let guide_r = if alpha.is_some() {
                    approach.distance.abs()
                } else {
                    approach
                        .distance
                        .abs()
                        .clamp(LOGICAL_DISTANCE_TAP, LOGICAL_DISTANCE_EDGE)
                };
                let vis_opt =
                    alpha.map(|al| al.visual(note, ni, time_sec, AlphaTarget::Global, None));
                if guide_r > 0.05 {
                    let sz = 540.0 * (guide_r / NOTE_GUIDE_SOURCE_RADIUS);
                    let opp = if approach.distance < 0.0 { 180.0 } else { 0.0 };
                    let mut d = SpriteDraw::logical(
                        guide_sprite,
                        0.0,
                        0.0,
                        sz,
                        sz,
                        lane_rotation_degrees_ex(note.lane, note.is_d_lane) + opp,
                        1.0,
                    );
                    if note.is_mine {
                        d.effect = SpriteEffect::MineGray;
                    }
                    if let Some(vis) = vis_opt {
                        d.opacity *= vis.opacity;
                        if let Some(rgb) = vis.color {
                            d.tint = rgb;
                            d.effect = SpriteEffect::NoteColorTint;
                        }
                    }
                    out.push(d);
                }

                // Hold 尾部引导线 (`Hold_End.png` 32×32 逻辑像素)
                let tail = if let Some(al) = alpha {
                    al.ring(note, ni, time_sec, true)
                } else {
                    sample_hold_tail_guide_approach(time_sec - end_sec, timing)
                };
                if tail.scale > 0.0 {
                    let end_spr = if note.is_mine {
                        SpriteId::HoldMineEnd
                    } else if note.is_break {
                        SpriteId::HoldBreakEnd
                    } else if note.is_each {
                        SpriteId::HoldEachEnd
                    } else {
                        SpriteId::HoldEnd
                    };
                    let (ux, uy) = lane_unit_vector_ex(note.lane, note.is_d_lane);
                    let w = 32.0 * tail.scale;
                    let opp = if tail.distance < 0.0 { 180.0 } else { 0.0 };
                    let mut d = SpriteDraw::logical(
                        end_spr,
                        ux * tail.distance,
                        uy * tail.distance,
                        w,
                        w,
                        lane_rotation_degrees_ex(note.lane, note.is_d_lane) + opp,
                        1.0,
                    );
                    if note.is_mine {
                        d.effect = SpriteEffect::MineGray;
                    }
                    if let Some(vis) = vis_opt {
                        d.opacity *= vis.opacity;
                        if let Some(rgb) = vis.color {
                            d.tint = rgb;
                            d.effect = SpriteEffect::NoteColorTint;
                        }
                    }
                    out.push(d);
                }

                if note.is_each && !note.is_mine {
                    let key = (note.time_sec * 1_000_000.0).round() as i64;
                    each_groups.entry(key).or_default().push((ni, note));
                }
            }
            _ => {}
        }
    }

    // 同时押金弧连接
    for group in each_groups.values() {
        if group.len() < 2 {
            continue;
        }
        let (first_idx, first) = group[0];
        let approach = if let Some(al) = alpha {
            al.ring(first, first_idx, time_sec, false)
        } else {
            let timing = tap_timing(cfg.note_speed * first.hs);
            sample_tap_approach(time_sec - first.time_sec, timing)
        };
        if approach.scale <= 0.0 {
            continue;
        }

        let (line_spr, src_r, angle_deg) = if group.len() >= 3 {
            (SpriteId::EachLine4, EACH_LINE_SOURCE_RADII[3], 0.0)
        } else {
            let a = wrapped_lane(group[0].1.lane as i32) as i32;
            let b = wrapped_lane(group[1].1.lane as i32) as i32;
            let delta = (a - b).abs();
            let dist = delta.min(8 - delta).clamp(1, 4) as usize;
            let spr = match dist {
                1 => SpriteId::EachLine1,
                2 => SpriteId::EachLine2,
                3 => SpriteId::EachLine3,
                _ => SpriteId::EachLine4,
            };
            let ang = if dist == 4 {
                0.0
            } else {
                let mut diff = (b - a) % 8;
                if diff > 4 {
                    diff -= 8;
                } else if diff < -4 {
                    diff += 8;
                }
                let mut mid = a as f32 + diff as f32 * 0.5;
                while mid <= 0.0 {
                    mid += 8.0;
                }
                while mid > 8.0 {
                    mid -= 8.0;
                }
                let src_mid = 1.0 + dist as f32 * 0.5;
                lane_rotation_degrees_for_index(mid) - lane_rotation_degrees_for_index(src_mid)
            };
            (spr, EACH_LINE_SOURCE_RADII[dist - 1], ang)
        };

        let guide_r = if alpha.is_some() {
            approach.distance.abs()
        } else {
            approach
                .distance
                .abs()
                .clamp(LOGICAL_DISTANCE_TAP, LOGICAL_DISTANCE_EDGE)
        };
        if guide_r <= 0.0 {
            continue;
        }
        let d_shift = if group.iter().all(|(_, n)| n.is_d_lane) {
            -22.5
        } else {
            0.0
        };
        let opp = if approach.distance < 0.0 { 180.0 } else { 0.0 };
        let sz = 490.0 * (guide_r / src_r);
        let mut d = SpriteDraw::logical(line_spr, 0.0, 0.0, sz, sz, angle_deg + d_shift + opp, 1.0);
        if let Some(al) = alpha {
            let vis = al.visual(first, first_idx, time_sec, AlphaTarget::Global, None);
            d.opacity *= vis.opacity;
            if let Some(rgb) = vis.color {
                d.tint = rgb;
                d.effect = SpriteEffect::NoteColorTint;
            }
        }
        out.push(d);
    }
}

// ============================================================================
// Layer 10: Track（Slide & Wifi 轨道，倒序绘制与擦除）
// ============================================================================

/// 150ms 无状态滑条箭头收缩动画求值器。
struct SlideShrink {
    hidden: usize,
    sizes: Vec<f32>,
    cursor: usize,
}

impl SlideShrink {
    fn compute<F>(
        now: f64,
        trace_start: f64,
        trace_end: f64,
        count: usize,
        uniform_time: bool,
        boundaries: &[f64],
        hidden_at: F,
    ) -> (usize, Self)
    where
        F: Fn(f64) -> usize,
    {
        let dur = SLIDE_SHRINK_DURATION_SEC;
        let sample = |t: f64| -> usize {
            if t >= trace_end {
                count
            } else {
                hidden_at(t).min(count)
            }
        };
        let hidden = sample(now);
        if hidden == 0 {
            return (
                0,
                Self {
                    hidden: 0,
                    sizes: Vec::new(),
                    cursor: count,
                },
            );
        }

        let mut sizes = Vec::with_capacity(32);
        let mut left = hidden;
        if uniform_time {
            let step = (trace_end - trace_start).max(0.001) / (count.max(1) as f64);
            while left > 0 {
                let traced = (trace_start + step * (left as f64)).min(trace_end);
                if traced <= now - dur {
                    break;
                }
                sizes.push((1.0 - (now - traced) / dur).clamp(0.0, 1.0) as f32);
                left -= 1;
            }
            return (
                left,
                Self {
                    hidden,
                    sizes,
                    cursor: count,
                },
            );
        }

        let mut end = now;
        let mut visit = |start: f64| -> bool {
            if left == 0 {
                return false;
            }
            let prev = sample(start);
            while prev < left {
                let mut lo = start;
                let mut hi = end;
                let mut before = prev;
                for _ in 0..18 {
                    let mid = (lo + hi) * 0.5;
                    let cut = sample(mid);
                    if cut < left {
                        lo = mid;
                        before = cut;
                    } else {
                        hi = mid;
                    }
                }
                let size = (1.0 - (now - hi) / dur).clamp(0.0, 1.0) as f32;
                while left > before {
                    sizes.push(size);
                    left -= 1;
                }
                end = lo;
            }
            end = start;
            left > 0
        };

        for &b in boundaries.iter().rev() {
            if !visit(b) {
                break;
            }
        }
        visit(now - dur);

        (
            left,
            Self {
                hidden,
                sizes,
                cursor: count,
            },
        )
    }

    #[inline]
    fn take_area(&mut self, count: usize) -> usize {
        self.cursor = self.cursor.saturating_sub(count);
        self.cursor
    }

    #[inline]
    fn scale(&self, ordinal: usize) -> f32 {
        if self.hidden == 0 || ordinal >= self.hidden {
            return 1.0;
        }
        let idx = self.hidden - 1 - ordinal;
        self.sizes.get(idx).copied().unwrap_or(0.0)
    }
}

fn emit_track_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    custom_images: &mut Vec<String>,
    out: &mut Vec<SpriteDraw>,
) {
    // 收集所有活动 Slide 并按时间排序（默认晚的先画、早的在上；同拍倒序）
    let mut active_indices: Vec<usize> = prepared
        .chart
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.kind == NoteKind::Slide)
        .map(|(i, _)| i)
        .collect();
    if cfg.legacy_star_order {
        active_indices.sort_by(|&a, &b| {
            prepared.chart.notes[a]
                .time_sec
                .total_cmp(&prepared.chart.notes[b].time_sec)
                .then_with(|| a.cmp(&b))
        });
    } else {
        active_indices.sort_by(|&a, &b| {
            prepared.chart.notes[b]
                .time_sec
                .total_cmp(&prepared.chart.notes[a].time_sec)
                .then_with(|| b.cmp(&a))
        });
    }

    let note_scale = cfg.note_scale.clamp(0.5, 1.6);
    let animate_shrink = cfg.slide_shrink_animation;
    let shrink_tail = if animate_shrink {
        SLIDE_SHRINK_DURATION_SEC
    } else {
        0.0
    };

    for ni in active_indices {
        let note = &prepared.chart.notes[ni];
        let default_track_timing = slide_track_timing(cfg.note_speed * note.hs.abs());
        let slide_each = note.slides.len() > 1 || note.is_each;

        // 多分支同头 Slide（如 `7-4-2*V52`）：earlier_on_top 时逆序绘制，确保分支 0 在分支 1 上方
        let branch_iter: Box<dyn Iterator<Item = usize>> = if cfg.legacy_star_order {
            Box::new(0..note.slides.len())
        } else {
            Box::new((0..note.slides.len()).rev())
        };

        for ti in branch_iter {
            let tr = &note.slides[ti];
            let track_timing = alpha
                .and_then(|al| al.track_timing(ni, ti))
                .unwrap_or(default_track_timing);
            let trace_start = tr.start_time(note.time_sec);
            let trace_end = tr.end_time(note.time_sec);
            let Some(baked) = prepared.baked_slides.get(&(ni, ti)) else {
                continue;
            };
            let slide_sec = if let Some(al) = alpha {
                al.slide_second_at(note, ni, ti, tr, Some(baked), time_sec)
            } else {
                time_sec
            };
            if slide_sec < note.time_sec - track_timing.appear_lead_in_sec
                || (trace_end > trace_start && time_sec >= trace_end + shrink_tail)
            {
                continue;
            }
            let opacity = if slide_sec < trace_start {
                let op = if let Some(al) = alpha {
                    al.track_opacity(note, ni, ti, time_sec, track_timing)
                } else {
                    sample_slide_track_pre_trace_opacity(note.time_sec, time_sec, track_timing)
                };
                if op <= 0.0 {
                    continue;
                }
                op
            } else {
                1.0
            };

            let alpha_vis = alpha.map(|al| {
                al.visual(note, ni, time_sec, AlphaTarget::Slide, Some((ti, tr)))
            });

            // Break 闪光仅在 fullBright 之后激活
            let bright_start = note.time_sec - track_timing.full_bright_lead_in_sec;
            let effect = if tr.is_mine {
                SpriteEffect::MineGray
            } else if tr.is_break && time_sec >= bright_start {
                SpriteEffect::BreakAnimate
            } else {
                SpriteEffect::None
            };

            let boundaries = if animate_shrink
                && let Some(al) = alpha
            {
                al.slide_time_boundaries(
                    note,
                    ni,
                    ti,
                    tr,
                    time_sec - SLIDE_SHRINK_DURATION_SEC,
                    time_sec,
                )
            } else {
                Vec::new()
            };

            match baked {
                BakedTrack::Slide {
                    segments,
                    total_arrows,
                    ..
                } => {
                    let sprite = if tr.is_mine {
                        SpriteId::SlideMine
                    } else if tr.is_break {
                        SpriteId::SlideBreak
                    } else if slide_each {
                        SpriteId::SlideEach
                    } else {
                        SpriteId::Slide
                    };

                    let custom_img_idx =
                        intern_custom_image(custom_images, tr.image_override.as_deref());
                    let count = *total_arrows;
                    let hidden_at = |t: f64| -> usize {
                        if tr.is_fake {
                            return 0;
                        }
                        let s_sec = if (t - time_sec).abs() < 1e-12 {
                            slide_sec
                        } else if let Some(al) = alpha {
                            al.slide_second_at(note, ni, ti, tr, Some(baked), t)
                        } else {
                            t
                        };
                        if s_sec < trace_start || count == 0 {
                            return 0;
                        }
                        if let Some(al) = alpha
                            && let Some(h) = al.hidden_arrows(note, ni, ti, tr, baked, s_sec)
                        {
                            return h.min(count);
                        }
                        let dur = (trace_end - trace_start).max(0.001);
                        let p = ((s_sec - trace_start) / dur).clamp(0.0, 1.0);
                        ((p * count as f64).floor() as usize).min(count)
                    };
                    let (removed, mut shrink) = if animate_shrink {
                        let (r, s) = SlideShrink::compute(
                            time_sec,
                            trace_start,
                            trace_end,
                            count,
                            alpha.is_none(),
                            &boundaries,
                            hidden_at,
                        );
                        (r, Some(s))
                    } else {
                        (hidden_at(time_sec), None)
                    };

                    // 定位完全擦除的起始段/区/局部偏移
                    let mut rem = removed;
                    let mut trim_seg = segments.len();
                    let mut trim_area = 0usize;
                    let mut trim_local = 0usize;
                    'find_trim: for (si, seg) in segments.iter().enumerate() {
                        for (ai, area) in seg.areas.iter().enumerate() {
                            if rem < area.arrows.len() {
                                trim_seg = si;
                                trim_area = ai;
                                trim_local = rem;
                                break 'find_trim;
                            }
                            rem -= area.arrows.len();
                        }
                    }

                    let w = 70.0 * SLIDE_TRACK_SCALE * note_scale; // 35.0
                    let h = 94.0 * SLIDE_TRACK_SCALE * note_scale; // 47.0
                    for si in (trim_seg..segments.len()).rev() {
                        let seg = &segments[si];
                        let min_ai = if si == trim_seg { trim_area } else { 0 };
                        for ai in (min_ai..seg.areas.len()).rev() {
                            let arrows = &seg.areas[ai].arrows;
                            let first = shrink.as_mut().map_or(0, |s| s.take_area(arrows.len()));
                            let local_cut = if si == trim_seg && ai == trim_area {
                                trim_local
                            } else {
                                0
                            };
                            if local_cut >= arrows.len() {
                                continue;
                            }
                            let end_idx = arrows.len() - local_cut;
                            for (point_idx, ar) in arrows[..end_idx].iter().enumerate() {
                                let sc = if let Some(s) = &shrink {
                                    let ordinal = first + (arrows.len() - 1 - point_idx);
                                    s.scale(ordinal)
                                } else {
                                    1.0
                                };
                                if sc <= 0.0 {
                                    continue;
                                }
                                let mut d = SpriteDraw::logical(
                                    sprite,
                                    ar.x,
                                    ar.y,
                                    w,
                                    h,
                                    -ar.rotation_deg,
                                    opacity,
                                );
                                d.effect = effect;
                                d.custom_image_idx = custom_img_idx;
                                if let Some(vis) = alpha_vis {
                                    apply_alpha_vis(&mut d, vis);
                                }
                                if sc < 1.0 {
                                    d.height *= sc;
                                    d.opacity *= sc.sqrt();
                                }
                                out.push(d);
                            }
                        }
                    }
                }
                BakedTrack::Wifi(w) => {
                    let count = w.total_arrows;
                    let hidden_at = |t: f64| -> usize {
                        if tr.is_fake {
                            return 0;
                        }
                        let s_sec = if (t - time_sec).abs() < 1e-12 {
                            slide_sec
                        } else if let Some(al) = alpha {
                            al.slide_second_at(note, ni, ti, tr, Some(baked), t)
                        } else {
                            t
                        };
                        if s_sec < trace_start || count == 0 {
                            return 0;
                        }
                        if let Some(al) = alpha
                            && let Some(h) = al.hidden_arrows(note, ni, ti, tr, baked, s_sec)
                        {
                            return h.min(count);
                        }
                        let dur = (trace_end - trace_start).max(0.001);
                        let p = ((s_sec - trace_start) / dur).clamp(0.0, 1.0);
                        ((p * count as f64).floor() as usize).min(count)
                    };
                    let (removed, mut shrink) = if animate_shrink {
                        let (r, s) = SlideShrink::compute(
                            time_sec,
                            trace_start,
                            trace_end,
                            count,
                            alpha.is_none(),
                            &boundaries,
                            hidden_at,
                        );
                        (r, Some(s))
                    } else {
                        (hidden_at(time_sec), None)
                    };

                    let mut rem = removed;
                    let mut trim_area = w.areas.len();
                    let mut trim_local = 0usize;
                    for (ai, area) in w.areas.iter().enumerate() {
                        if rem < area.arrows.len() {
                            trim_area = ai;
                            trim_local = rem;
                            break;
                        }
                        rem -= area.arrows.len();
                    }

                    for ai in (trim_area..w.areas.len()).rev() {
                        let arrows = &w.areas[ai].arrows;
                        let first = shrink.as_mut().map_or(0, |s| s.take_area(arrows.len()));
                        let local_cut = if ai == trim_area { trim_local } else { 0 };
                        if local_cut >= arrows.len() {
                            continue;
                        }
                        for (offset, ar) in arrows[local_cut..].iter().enumerate() {
                            let sc = if let Some(s) = &shrink {
                                let ordinal = first + local_cut + offset;
                                s.scale(ordinal)
                            } else {
                                1.0
                            };
                            if sc <= 0.0 {
                                continue;
                            }
                            let idx = ar.image_index.min(10);
                            let spr = if tr.is_mine {
                                SpriteId::WifiMine(idx)
                            } else if tr.is_break {
                                SpriteId::WifiBreak(idx)
                            } else if slide_each {
                                SpriteId::WifiEach(idx)
                            } else {
                                SpriteId::Wifi(idx)
                            };
                            let mut d = SpriteDraw::logical(
                                spr,
                                ar.x,
                                ar.y,
                                -(SLIDE_TRACK_SCALE * note_scale),
                                0.0,
                                -ar.rotation_deg,
                                opacity,
                            );
                            d.effect = effect;
                            if let Some(vis) = alpha_vis {
                                apply_alpha_vis(&mut d, vis);
                            }
                            if sc < 1.0 {
                                d.width *= sc;
                                d.height *= sc;
                                d.opacity *= sc.sqrt();
                            }
                            out.push(d);
                        }
                    }
                }
            }
        }
    }
}

// ============================================================================
// Layer 11: SlideMotion（等待星 + 移动星，位于轨道之上、音符之下）
// ============================================================================

fn emit_slide_motion_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    out: &mut Vec<SpriteDraw>,
) {
    let note_scale = cfg.note_scale.clamp(0.5, 1.6);
    let start_star_size = 122.0 * SKIN_ASSET_SCALE * SLIDE_SPAWN_STAR_RELATIVE_SCALE * note_scale;
    let moving_star_size = 126.0 * STAR_ASSET_SCALE * note_scale;

    let mut active_indices: Vec<usize> = prepared
        .chart
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.kind == NoteKind::Slide)
        .map(|(i, _)| i)
        .collect();
    if cfg.legacy_star_order {
        active_indices.sort_by(|&a, &b| {
            prepared.chart.notes[a]
                .time_sec
                .total_cmp(&prepared.chart.notes[b].time_sec)
                .then_with(|| a.cmp(&b))
        });
    } else {
        active_indices.sort_by(|&a, &b| {
            prepared.chart.notes[b]
                .time_sec
                .total_cmp(&prepared.chart.notes[a].time_sec)
                .then_with(|| b.cmp(&a))
        });
    }

    for ni in active_indices {
        let note = &prepared.chart.notes[ni];
        let slide_each = note.slides.len() > 1 || note.is_each;

        let branch_iter: Box<dyn Iterator<Item = usize>> = if cfg.legacy_star_order {
            Box::new(0..note.slides.len())
        } else {
            Box::new((0..note.slides.len()).rev())
        };
        for ti in branch_iter {
            let tr = &note.slides[ti];
            let trace_start = tr.start_time(note.time_sec);
            let trace_end = tr.end_time(note.time_sec);
            let Some(baked) = prepared.baked_slides.get(&(ni, ti)) else {
                continue;
            };
            let slide_sec = if let Some(al) = alpha {
                al.slide_second_at(note, ni, ti, tr, Some(baked), time_sec)
            } else {
                time_sec
            };
            if slide_sec < note.time_sec || slide_sec > trace_end {
                continue;
            }
            if note.is_slide_sudden && slide_sec < trace_start {
                continue;
            }
            let alpha_vis = alpha.map(|al| {
                al.visual(note, ni, time_sec, AlphaTarget::SlideStar, Some((ti, tr)))
            });

            let spr = if tr.is_mine {
                SpriteId::StarMine
            } else if tr.is_break {
                SpriteId::StarBreak
            } else if slide_each {
                SpriteId::StarEach
            } else {
                SpriteId::Star
            };
            let effect = if tr.is_mine {
                SpriteEffect::MineGray
            } else if tr.is_break {
                SpriteEffect::BreakAnimate
            } else {
                SpriteEffect::None
            };

            let (star_size, star_alpha) = if slide_sec < trace_start {
                if note.is_slide_sudden {
                    (moving_star_size, 1.0)
                } else {
                    let wait_dur = (trace_start - note.time_sec).max(0.001);
                    let wt = ((slide_sec - note.time_sec) / wait_dur).clamp(0.0, 1.0) as f32;
                    (
                        start_star_size + (moving_star_size - start_star_size) * wt,
                        0.5 + 0.5 * wt,
                    )
                }
            } else {
                (moving_star_size, 1.0)
            };

            match baked {
                BakedTrack::Slide {
                    segments,
                    seg_fracs,
                    ..
                } => {
                    if segments.is_empty() {
                        continue;
                    }
                    let sample = if slide_sec < trace_start {
                        sample_star_along(&segments[0].samples, 0.0)
                    } else {
                        let dur = (trace_end - trace_start).max(0.001);
                        let p = ((slide_sec - trace_start) / dur).clamp(0.0, 1.0);
                        let mut seg_idx = segments.len() - 1;
                        let mut local_p = 1.0_f32;
                        for (i, &(f_start, f_len)) in seg_fracs.iter().enumerate() {
                            if p <= f_start + f_len || i + 1 == segments.len() {
                                seg_idx = i;
                                local_p = ((p - f_start) / f_len.max(1e-5)).clamp(0.0, 1.0) as f32;
                                break;
                            }
                        }
                        sample_star_along(&segments[seg_idx].samples, local_p)
                    };

                    let mut d = SpriteDraw::logical(
                        spr,
                        sample.x,
                        sample.y,
                        star_size,
                        star_size,
                        360.0 - sample.angle_deg,
                        star_alpha,
                    );
                    d.effect = effect;
                    if let Some(vis) = alpha_vis {
                        apply_alpha_vis(&mut d, vis);
                    }
                    out.push(d);
                }
                BakedTrack::Wifi(w) => {
                    let prop = if slide_sec < trace_start {
                        0.0
                    } else {
                        let dur = (trace_end - trace_start).max(0.001);
                        ((slide_sec - trace_start) / dur).clamp(0.0, 1.0) as f32
                    };
                    for lane_samples in &w.lane_samples {
                        let sample = sample_star_along(lane_samples, prop);
                        let mut d = SpriteDraw::logical(
                            spr,
                            sample.x,
                            sample.y,
                            star_size,
                            star_size,
                            360.0 - sample.angle_deg,
                            star_alpha,
                        );
                        d.effect = effect;
                        if let Some(vis) = alpha_vis {
                            apply_alpha_vis(&mut d, vis);
                        }
                        out.push(d);
                    }
                }
            }
        }
    }
}

// ============================================================================
// Layer 14: Head（Tap / Hold 3-Slice / Slide Head Star）
// ============================================================================

fn emit_head_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    gameplay: Option<&GameplayState>,
    custom_images: &mut Vec<String>,
    out: &mut Vec<SpriteDraw>,
) {
    let note_scale = cfg.note_scale.clamp(0.5, 1.6);

    let mut head_indices: Vec<usize> = prepared
        .chart
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.borrowed_track.is_none()
                && matches!(n.kind, NoteKind::Tap | NoteKind::Hold | NoteKind::Slide)
        })
        .map(|(i, _)| i)
        .collect();
    head_indices.sort_by(|&a, &b| {
        prepared.chart.notes[b]
            .time_sec
            .total_cmp(&prepared.chart.notes[a].time_sec)
    });

    for ni in head_indices {
        let note = &prepared.chart.notes[ni];
        if let Some(gp) = gameplay
            && gp.judged_notes.contains_key(&note.id)
        {
            continue;
        }
        let custom_img_idx = intern_custom_image(custom_images, note.skin_override.as_deref());

        if note.kind == NoteKind::Hold {
            let delta = time_sec - note.time_sec;
            let end_sec = note.time_sec + note.hold_sec.max(0.0);
            let delta_end = time_sec - end_sec;
            let miss_tail = if note.is_fake { 0.15 } else { 0.0 };
            if delta_end > miss_tail {
                continue;
            }
            let timing = tap_timing(cfg.note_speed * note.hs);
            let head_app = if let Some(al) = alpha {
                al.ring(note, ni, time_sec, false)
            } else {
                sample_tap_approach(delta, timing)
            };
            if head_app.scale <= 0.0 {
                continue;
            }
            let hold_active = delta >= 0.0;
            let spr = if note.is_mine {
                SpriteId::HoldMine
            } else if note.is_break {
                if hold_active {
                    SpriteId::HoldBreakOn
                } else {
                    SpriteId::HoldBreak
                }
            } else if note.is_each {
                if hold_active {
                    SpriteId::HoldEachOn
                } else {
                    SpriteId::HoldEach
                }
            } else if hold_active {
                SpriteId::HoldOn
            } else {
                SpriteId::Hold
            };
            let effect = if note.is_mine {
                SpriteEffect::MineGray
            } else if note.is_break {
                SpriteEffect::BreakAnimate
            } else if hold_active {
                SpriteEffect::HoldShine
            } else {
                SpriteEffect::None
            };

            let (ux, uy) = lane_unit_vector_ex(note.lane, note.is_d_lane);
            let angle = lane_rotation_degrees_ex(note.lane, note.is_d_lane);

            let (d_head, d_tail, slice_scale) = if let Some(al) = alpha {
                let d_h = head_app.distance;
                let d_t = if head_app.scale < 1.0 {
                    d_h
                } else {
                    al.ring(note, ni, time_sec, true).distance
                };
                (d_h, d_t, head_app.scale)
            } else if delta < -timing.fly_sec {
                (head_app.distance, head_app.distance, head_app.scale)
            } else {
                let d_h = head_app.distance;
                let d_t = sample_tap_approach(delta_end, timing).distance;
                (d_h, d_t, 1.0)
            };

            let center_dist = (d_head + d_tail) * 0.5;
            let body_len = (d_head - d_tail).abs();

            let target_w = HOLD_TARGET_WIDTH * note_scale * slice_scale;
            let cap_h_base = ((71.0 * HOLD_TARGET_WIDTH) / 122.0).round();
            let target_cap_h = cap_h_base * note_scale * slice_scale;
            let target_body_h = body_len.round() * slice_scale;
            let cap_v = HOLD_CAP_RATIO_NUM / HOLD_CAP_RATIO_DEN; // 71/200 = 0.355
            let cap_offset = (target_body_h + target_cap_h) * 0.5;

            let cx = ux * center_dist;
            let cy = uy * center_dist;
            let head_cx = cx + ux * cap_offset;
            let head_cy = cy + uy * cap_offset;
            let tail_cx = cx - ux * cap_offset;
            let tail_cy = cy - uy * cap_offset;

            let first_idx = out.len();
            let emit_hold_slices = |sprite_id: SpriteId,
                                    eff: SpriteEffect,
                                    tint: [f32; 3],
                                    extra: f32,
                                    cimg: Option<u32>,
                                    out: &mut Vec<SpriteDraw>| {
                if target_body_h > 0.25 {
                    let mut mid =
                        SpriteDraw::logical(sprite_id, cx, cy, target_w, target_body_h, angle, 1.0);
                    mid.sub_uv = if cimg.is_some() {
                        [0.0, cap_v, 1.0, 1.0 - cap_v]
                    } else {
                        [0.0, 0.50, 1.0, 0.505]
                    };
                    mid.effect = eff;
                    mid.tint = tint;
                    mid.extra = extra;
                    mid.custom_image_idx = cimg;
                    out.push(mid);
                }
                let mut top = SpriteDraw::logical(
                    sprite_id,
                    head_cx,
                    head_cy,
                    target_w,
                    target_cap_h,
                    angle,
                    1.0,
                );
                top.sub_uv = [0.0, 0.0, 1.0, cap_v];
                top.effect = eff;
                top.tint = tint;
                top.extra = extra;
                top.custom_image_idx = cimg;
                out.push(top);

                let mut bot = SpriteDraw::logical(
                    sprite_id,
                    tail_cx,
                    tail_cy,
                    target_w,
                    target_cap_h,
                    angle,
                    1.0,
                );
                bot.sub_uv = [0.0, 1.0 - cap_v, 1.0, 1.0];
                bot.effect = eff;
                bot.tint = tint;
                bot.extra = extra;
                bot.custom_image_idx = cimg;
                out.push(bot);
            };

            emit_hold_slices(spr, effect, [1.0, 1.0, 1.0], 0.0, custom_img_idx, out);
            if note.is_ex && !note.is_mine {
                emit_hold_slices(
                    SpriteId::HoldEx,
                    SpriteEffect::ExOverlay,
                    ex_tint_color(note.is_break, note.is_each),
                    0.85,
                    None,
                    out,
                );
            }

            if d_tail > d_head {
                for sp in &mut out[first_idx..] {
                    sp.cx = cx * 2.0 - sp.cx;
                    sp.cy = cy * 2.0 - sp.cy;
                    sp.rot_deg += 180.0;
                }
            }

            if let Some(al) = alpha {
                // 以头部为枢轴缩放 Y 并旋转 -visual.angle
                let vis = al.visual(note, ni, time_sec, AlphaTarget::Global, None);
                let pivot_x = ux * d_head;
                let pivot_y = uy * d_head;
                let rad = (-vis.angle).to_radians();
                let (rc, rs) = (rad.cos(), rad.sin());
                for sp in &mut out[first_idx..] {
                    let dx = (sp.cx - pivot_x) * vis.size_y;
                    let dy = (sp.cy - pivot_y) * vis.size_y;
                    sp.cx = pivot_x + dx * rc - dy * rs;
                    sp.cy = pivot_y + dx * rs + dy * rc;
                    let saved_eff = sp.effect;
                    apply_alpha_vis(sp, vis);
                    if saved_eff == SpriteEffect::ExOverlay && vis.color.is_some() {
                        sp.effect = SpriteEffect::ExOverlay;
                    }
                }
            }
            continue;
        }

        // Tap 与 Slide Head Star
        let is_slide = note.kind == NoteKind::Slide;
        if is_slide && (note.is_slide_no_head || !prepared.slide_head_reps.contains(&ni)) {
            continue;
        }
        let delta = time_sec - note.time_sec;
        let miss_tail = if note.is_fake { 0.15 } else { 0.0 };
        if (is_slide && !note.is_fake && delta >= 0.0)
            || ((!is_slide || note.is_fake) && delta > miss_tail)
        {
            continue;
        }
        let timing = tap_timing(cfg.note_speed * note.hs);
        let approach = if let Some(al) = alpha {
            al.ring(note, ni, time_sec, false)
        } else {
            sample_tap_approach(delta, timing)
        };
        if approach.scale <= 0.0 {
            continue;
        }

        let star_head = is_slide || note.is_force_star;
        let double_star = is_slide && note.slides.len() > 1;
        let (ux, uy) = lane_unit_vector_ex(note.lane, note.is_d_lane);
        let cx = ux * approach.distance;
        let cy = uy * approach.distance;

        let effect = if note.is_mine {
            SpriteEffect::MineGray
        } else if note.is_break {
            SpriteEffect::BreakAnimate
        } else {
            SpriteEffect::None
        };
        let alpha_vis = alpha.map(|al| al.visual(note, ni, time_sec, AlphaTarget::Global, None));

        if star_head {
            let spr = if note.is_mine {
                if double_star {
                    SpriteId::StarMineDouble
                } else {
                    SpriteId::StarMine
                }
            } else if note.is_break {
                if double_star {
                    SpriteId::StarBreakDouble
                } else {
                    SpriteId::StarBreak
                }
            } else if note.is_each {
                if double_star {
                    SpriteId::StarEachDouble
                } else {
                    SpriteId::StarEach
                }
            } else if double_star {
                SpriteId::StarDouble
            } else {
                SpriteId::Star
            };

            let sz = 122.0
                * SKIN_ASSET_SCALE
                * SLIDE_SPAWN_STAR_RELATIVE_SCALE
                * note_scale
                * approach.scale;
            let rot = if is_slide {
                if let Some(al) = alpha {
                    let life = note.time_sec - al.appearance(ni);
                    let total_dur = note
                        .slides
                        .first()
                        .map(|s| s.duration_sec.max(0.01))
                        .unwrap_or(0.5);
                    (180.0 * (life + delta).max(0.0) / total_dur) as f32
                } else {
                    let elapsed = (delta + timing.lifecycle_sec).clamp(0.0, timing.lifecycle_sec);
                    let first_dur = note
                        .slides
                        .first()
                        .map(|s| s.duration_sec.max(0.05))
                        .unwrap_or(0.5);
                    let nat_len = prepared
                        .baked_slides
                        .get(&(ni, 0))
                        .map(BakedTrack::native_track_len)
                        .unwrap_or(18.0);
                    let fall_rot =
                        (slide_head_rotate_speed_deg_per_sec(nat_len, first_dur) * elapsed) as f32;
                    360.0 - (lane_rotation_degrees_ex(note.lane, note.is_d_lane) + fall_rot)
                }
            } else if note.is_fake_rotate {
                let life = alpha
                    .map(|al| note.time_sec - al.appearance(ni))
                    .unwrap_or(timing.lifecycle_sec);
                (-400.0 * (delta + life).max(0.0)) as f32
            } else {
                0.0
            };

            let mut d = SpriteDraw::logical(
                spr,
                cx,
                cy,
                sz,
                if custom_img_idx.is_some() { 0.0 } else { sz },
                rot,
                1.0,
            );
            d.effect = effect;
            d.custom_image_idx = custom_img_idx;
            if let Some(vis) = alpha_vis {
                apply_alpha_vis(&mut d, vis);
            }
            out.push(d);

            if note.is_ex && !note.is_mine {
                let ex_spr = if double_star {
                    SpriteId::StarExDouble
                } else {
                    SpriteId::StarEx
                };
                let mut ex = SpriteDraw::logical(ex_spr, cx, cy, sz, sz, rot, 1.0);
                ex.effect = SpriteEffect::ExOverlay;
                ex.tint = ex_star_tint_color(note.is_break, note.is_each);
                ex.extra = 0.82;
                if let Some(vis) = alpha_vis {
                    ex.width *= vis.size_x;
                    ex.height *= vis.size_y;
                    ex.opacity *= vis.opacity;
                    ex.rot_deg -= vis.angle;
                }
                out.push(ex);
            }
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
            let sz = 122.0 * SKIN_ASSET_SCALE * note_scale * approach.scale;
            // 自定义图片覆盖保持正立以利阅读，标准贴图对齐键位切角
            let rot = if custom_img_idx.is_some() {
                0.0
            } else {
                lane_rotation_degrees_ex(note.lane, note.is_d_lane)
            };
            let mut d = SpriteDraw::logical(
                spr,
                cx,
                cy,
                sz,
                if custom_img_idx.is_some() { 0.0 } else { sz },
                rot,
                1.0,
            );
            d.effect = effect;
            d.custom_image_idx = custom_img_idx;
            if let Some(vis) = alpha_vis {
                apply_alpha_vis(&mut d, vis);
            }
            out.push(d);

            if note.is_ex && !note.is_mine {
                let ex_sz = 128.0 * SKIN_ASSET_SCALE * note_scale * approach.scale;
                let mut ex = SpriteDraw::logical(SpriteId::TapEx, cx, cy, ex_sz, ex_sz, rot, 1.0);
                ex.effect = SpriteEffect::ExOverlay;
                ex.tint = ex_tint_color(note.is_break, note.is_each);
                ex.extra = 0.82;
                if let Some(vis) = alpha_vis {
                    ex.width *= vis.size_x;
                    ex.height *= vis.size_y;
                    ex.opacity *= vis.opacity;
                    ex.rot_deg -= vis.angle;
                }
                out.push(ex);
            }
        }
    }
}

// ============================================================================
// Alpha 借用轨迹载体层（`1~[1-5[4:1]]` / `1h[4:1]~[1>5[2:1]]` / `A1~[A1-A5[4:1]]`）
// ============================================================================

struct CarrierPose {
    x: f32,
    y: f32,
    tx: f32,
    ty: f32,
    start_x: f32,
    start_y: f32,
}

fn sample_carrier_pose(baked: &BakedTrack, progress: f64, reverse: bool) -> Option<CarrierPose> {
    let BakedTrack::Slide {
        segments,
        seg_fracs,
        ..
    } = baked
    else {
        return None;
    };
    if segments.is_empty() {
        return None;
    }
    let p = progress.clamp(0.0, 1.0);
    let mut seg_idx = segments.len() - 1;
    let mut local_p = 1.0_f64;
    for (i, &(f0, df)) in seg_fracs.iter().enumerate() {
        if p <= f0 + df || i + 1 == segments.len() {
            seg_idx = i;
            local_p = ((p - f0) / df.max(1e-6)).clamp(0.0, 1.0);
            break;
        }
    }
    let samples = &segments[seg_idx].samples;
    if samples.len() < 2 {
        return None;
    }
    let idx_f = local_p * (samples.len() - 1) as f64;
    let left = if reverse {
        (idx_f.ceil() as isize - 1).clamp(0, samples.len() as isize - 2) as usize
    } else {
        (idx_f.floor() as usize).min(samples.len() - 2)
    };
    let a = samples[left];
    let b = samples[left + 1];
    let t = (idx_f - left as f64) as f32;
    let px = a.x + (b.x - a.x) * t;
    let py = a.y + (b.y - a.y) * t;
    let mut dx = b.x - a.x;
    let mut dy = b.y - a.y;
    let len = dx.hypot(dy);
    if len > 1e-6 {
        let dir = if reverse { -1.0 } else { 1.0 };
        dx = dx * dir / len;
        dy = dy * dir / len;
    } else {
        dx = 0.0;
        dy = -1.0;
    }
    let first = segments[0].samples[0];
    Some(CarrierPose {
        x: px,
        y: py,
        tx: dx,
        ty: dy,
        start_x: first.x,
        start_y: first.y,
    })
}

fn emit_carrier_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    custom_images: &mut Vec<String>,
    out: &mut Vec<SpriteDraw>,
) {
    let note_scale = cfg.note_scale.clamp(0.5, 1.6);
    for (ni, note) in prepared.chart.notes.iter().enumerate() {
        let Some(bt) = &note.borrowed_track else {
            continue;
        };
        let dur = bt.duration_sec.max(0.01);
        let end_sec = note.time_sec + dur;
        if time_sec < note.time_sec || time_sec > end_sec {
            continue;
        }
        let Some(baked) = prepared.baked_carriers.get(&ni) else {
            continue;
        };
        let vis = alpha
            .map(|al| al.visual(note, ni, time_sec, AlphaTarget::Global, None))
            .unwrap_or_default();
        if vis.opacity <= 0.001 {
            continue;
        }
        let slide_sec = alpha
            .map(|al| al.slide_second_at(note, ni, 0, bt, Some(baked), time_sec))
            .unwrap_or(time_sec);
        let progress = ((slide_sec - note.time_sec) / dur).clamp(0.0, 1.0);
        let reverse = note.kind == NoteKind::Hold
            && alpha.is_some_and(|al| al.slide_is_backward(ni, 0, time_sec));
        let Some(CarrierPose {
            x: hx,
            y: hy,
            tx,
            ty,
            start_x,
            start_y,
        }) = sample_carrier_pose(baked, progress, reverse)
        else {
            continue;
        };
        let custom_img_idx = intern_custom_image(custom_images, note.skin_override.as_deref());
        let effect = if note.is_mine {
            SpriteEffect::MineGray
        } else if note.is_break {
            SpriteEffect::BreakAnimate
        } else {
            SpriteEffect::None
        };

        match note.kind {
            NoteKind::Touch | NoteKind::TouchHold => {
                let held = note.kind == NoteKind::TouchHold;
                let residual = (0.42 - (3.2 * (progress - 1.0) - 0.85).exp()).clamp(0.0, 0.4);
                let radius = if held {
                    std::f32::consts::SQRT_2 * TOUCH_HOLD_CLOSED_OFFSET
                } else {
                    ((0.226 + residual) * 50.0) as f32
                } * note_scale;
                let fan_w = 112.0 * TOUCH_ASSET_SCALE * note_scale;
                let fan_h = 82.0 * TOUCH_ASSET_SCALE * note_scale;
                for i in (0..4).rev() {
                    let ang = (i as f32) * 90.0 + if held { 45.0 } else { 0.0 };
                    let rad = ang.to_radians();
                    let ox = rad.sin() * radius * vis.size_x;
                    let oy = -rad.cos() * radius * vis.size_y;
                    let vrad = (-vis.angle).to_radians();
                    let (rc, rs) = (vrad.cos(), vrad.sin());
                    let sx = hx + ox * rc - oy * rs;
                    let sy = hy + ox * rs + oy * rc;
                    let spr = if held {
                        if note.is_mine {
                            SpriteId::TouchHoldMine(i as u8)
                        } else if note.is_break {
                            SpriteId::TouchHoldBreak(i as u8)
                        } else {
                            SpriteId::TouchHold(i as u8)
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
                    let mut d = SpriteDraw::logical(
                        spr,
                        sx,
                        sy,
                        fan_w,
                        if custom_img_idx.is_some() { 0.0 } else { fan_h },
                        ang - 180.0,
                        1.0,
                    );
                    d.effect = effect;
                    d.custom_image_idx = custom_img_idx;
                    apply_alpha_vis(&mut d, vis);
                    out.push(d);
                }
                let pt_spr = if note.is_mine {
                    SpriteId::TouchPointMine
                } else if note.is_break {
                    SpriteId::TouchBreakPoint
                } else if note.is_each {
                    SpriteId::TouchPointEach
                } else {
                    SpriteId::TouchPoint
                };
                let pt_sz = 32.0 * TOUCH_ASSET_SCALE * note_scale;
                let mut pt = SpriteDraw::logical(pt_spr, hx, hy, pt_sz, pt_sz, 0.0, 1.0);
                if note.is_mine {
                    pt.effect = SpriteEffect::MineGray;
                }
                apply_alpha_vis(&mut pt, vis);
                out.push(pt);

                if held {
                    let elapsed_frac = ((time_sec - note.time_sec) / dur).clamp(0.0, 1.0) as f32;
                    if elapsed_frac > 0.0 {
                        let border_spr = if note.is_mine {
                            SpriteId::TouchHoldBorderMine
                        } else if note.is_break {
                            SpriteId::TouchHoldBreakBorder
                        } else {
                            SpriteId::TouchHoldBorder
                        };
                        let bw = 211.0 * TOUCH_ASSET_SCALE * note_scale;
                        let bh = 210.0 * TOUCH_ASSET_SCALE * note_scale;
                        let mut arc = SpriteDraw::logical(border_spr, hx, hy, bw, bh, 0.0, 1.0);
                        arc.effect = SpriteEffect::ArcClip;
                        arc.extra = elapsed_frac;
                        arc.width *= vis.size_x;
                        arc.height *= vis.size_y;
                        arc.opacity *= vis.opacity;
                        arc.rot_deg -= vis.angle;
                        out.push(arc);
                    }
                }
            }
            NoteKind::Hold => {
                // 引导弧指向当前所在半径与方向
                let cur_r = hx.hypot(hy);
                if cfg.show_guide_arcs && cur_r > 0.05 {
                    let gspr = if note.is_mine {
                        SpriteId::NoteGuideMine
                    } else if note.is_break {
                        SpriteId::NoteGuideBreak
                    } else if note.is_each {
                        SpriteId::NoteGuideEach
                    } else {
                        SpriteId::NoteGuideNormal
                    };
                    let sz = 540.0 * (cur_r / NOTE_GUIDE_SOURCE_RADIUS);
                    let mut gd = SpriteDraw::logical(
                        gspr,
                        0.0,
                        0.0,
                        sz,
                        sz,
                        hy.atan2(hx).to_degrees() + 90.0,
                        vis.opacity,
                    );
                    if let Some(rgb) = vis.color {
                        gd.tint = rgb;
                        gd.effect = SpriteEffect::NoteColorTint;
                    }
                    out.push(gd);
                }

                let length = alpha
                    .map(|al| al.carrier_hold_length(note, ni))
                    .unwrap_or(0.0);
                let angle = ty.atan2(tx).to_degrees() + 90.0;
                let vrad = (-vis.angle).to_radians();
                let (rc, rs) = (vrad.cos(), vrad.sin());
                let ax = (tx * rc - ty * rs) * vis.size_y;
                let ay = (tx * rs + ty * rc) * vis.size_y;
                let tail_x = hx - ax * length;
                let tail_y = hy - ay * length;
                let cx = (hx + tail_x) * 0.5;
                let cy = (hy + tail_y) * 0.5;

                let width = HOLD_TARGET_WIDTH * note_scale;
                let cap_h = ((71.0 * HOLD_TARGET_WIDTH) / 122.0).round() * note_scale;
                let cap_v = HOLD_CAP_RATIO_NUM / HOLD_CAP_RATIO_DEN;
                let body = length.max(0.0);
                let ends_off = (body + cap_h) * 0.5;
                let spr = if note.is_mine {
                    SpriteId::HoldMine
                } else if note.is_break {
                    SpriteId::HoldBreak
                } else if note.is_each {
                    SpriteId::HoldEach
                } else {
                    SpriteId::Hold
                };
                if body > 0.25 {
                    let mut mid = SpriteDraw::logical(spr, cx, cy, width, body, angle, 1.0);
                    mid.sub_uv = [0.0, 0.50, 1.0, 0.505];
                    mid.effect = effect;
                    mid.custom_image_idx = custom_img_idx;
                    apply_alpha_vis(&mut mid, vis);
                    out.push(mid);
                }
                let mut top = SpriteDraw::logical(
                    spr,
                    cx + ax * ends_off,
                    cy + ay * ends_off,
                    width,
                    cap_h,
                    angle,
                    1.0,
                );
                top.sub_uv = [0.0, 0.0, 1.0, cap_v];
                top.effect = effect;
                top.custom_image_idx = custom_img_idx;
                apply_alpha_vis(&mut top, vis);
                out.push(top);

                let mut bot = SpriteDraw::logical(
                    spr,
                    cx - ax * ends_off,
                    cy - ay * ends_off,
                    width,
                    cap_h,
                    angle,
                    1.0,
                );
                bot.sub_uv = [0.0, 1.0 - cap_v, 1.0, 1.0];
                bot.effect = effect;
                bot.custom_image_idx = custom_img_idx;
                apply_alpha_vis(&mut bot, vis);
                out.push(bot);

                if length > 0.05 {
                    let end_spr = if note.is_mine {
                        SpriteId::HoldMineEnd
                    } else if note.is_break {
                        SpriteId::HoldBreakEnd
                    } else if note.is_each {
                        SpriteId::HoldEachEnd
                    } else {
                        SpriteId::HoldEnd
                    };
                    let mut ed =
                        SpriteDraw::logical(end_spr, tail_x, tail_y, 32.0, 32.0, angle, 1.0);
                    apply_alpha_vis(&mut ed, vis);
                    out.push(ed);
                }
            }
            _ => {
                // Tap / Star 借用轨迹载体
                let cur_r = hx.hypot(hy);
                if cfg.show_guide_arcs && cur_r > 0.05 {
                    let gspr = if note.is_mine {
                        SpriteId::NoteGuideMine
                    } else if note.is_break {
                        SpriteId::NoteGuideBreak
                    } else if note.is_each {
                        SpriteId::NoteGuideEach
                    } else if note.is_force_star {
                        SpriteId::NoteGuideSlide
                    } else {
                        SpriteId::NoteGuideNormal
                    };
                    let sz = 540.0 * (cur_r / NOTE_GUIDE_SOURCE_RADIUS);
                    let mut gd = SpriteDraw::logical(
                        gspr,
                        0.0,
                        0.0,
                        sz,
                        sz,
                        hy.atan2(hx).to_degrees() + 90.0,
                        vis.opacity,
                    );
                    if let Some(rgb) = vis.color {
                        gd.tint = rgb;
                        gd.effect = SpriteEffect::NoteColorTint;
                    }
                    out.push(gd);
                }
                let star = note.is_force_star;
                let spr = if star {
                    if note.is_mine {
                        SpriteId::StarMine
                    } else if note.is_break {
                        SpriteId::StarBreak
                    } else if note.is_each {
                        SpriteId::StarEach
                    } else {
                        SpriteId::Star
                    }
                } else if note.is_mine {
                    SpriteId::TapMine
                } else if note.is_break {
                    SpriteId::TapBreak
                } else if note.is_each {
                    SpriteId::TapEach
                } else {
                    SpriteId::Tap
                };
                let sz = 122.0
                    * SKIN_ASSET_SCALE
                    * if star {
                        SLIDE_SPAWN_STAR_RELATIVE_SCALE
                    } else {
                        1.0
                    }
                    * note_scale;
                let rot = if star {
                    let spin = if note.is_fake_rotate {
                        (400.0 * (time_sec - note.time_sec)) as f32
                    } else {
                        0.0
                    };
                    start_y.atan2(start_x).to_degrees() + 90.0 - spin
                } else {
                    0.0
                };
                let mut d = SpriteDraw::logical(
                    spr,
                    hx,
                    hy,
                    sz,
                    if custom_img_idx.is_some() { 0.0 } else { sz },
                    rot,
                    1.0,
                );
                d.effect = effect;
                d.custom_image_idx = custom_img_idx;
                apply_alpha_vis(&mut d, vis);
                out.push(d);
            }
        }
    }
}

// ============================================================================
// Layer 15: Touch（4 片花瓣 + border_2/border_3 重叠队列 + 中心点）
// ============================================================================

fn emit_touch_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    gameplay: Option<&GameplayState>,
    custom_images: &mut Vec<String>,
    out: &mut Vec<SpriteDraw>,
) {
    let note_scale = cfg.note_scale.clamp(0.5, 1.6);
    let alpha_layout = alpha.is_some();
    let mut sensor_queues: HashMap<(u8, u8), Vec<usize>> = HashMap::new();
    let mut just_frames: Vec<SpriteDraw> = Vec::new();

    for (ni, note) in prepared.chart.notes.iter().enumerate() {
        if note.kind != NoteKind::Touch || note.borrowed_track.is_some() {
            continue;
        }
        if let Some(gp) = gameplay
            && gp.judged_notes.contains_key(&note.id)
        {
            continue;
        }
        let timing = touch_timing(if alpha.is_some() {
            cfg.touch_speed
        } else {
            cfg.touch_speed * note.hs.abs()
        });
        let delta = if let Some(al) = alpha {
            al.touch_delta(note, ni, time_sec)
        } else {
            time_sec - note.time_sec
        };
        if delta <= -timing.duration_sec || delta >= 0.0 {
            continue;
        }
        if !note.is_fake
            && let Some(pad) = note.touch_pad
        {
            let key = (pad.ring as u8, pad.index);
            sensor_queues.entry(key).or_default().push(ni);
        }
    }
    for q in sensor_queues.values_mut() {
        q.sort_by(|&a, &b| {
            prepared.chart.notes[a]
                .time_sec
                .total_cmp(&prepared.chart.notes[b].time_sec)
        });
    }

    for (ni, note) in prepared.chart.notes.iter().enumerate() {
        if note.kind != NoteKind::Touch || note.borrowed_track.is_some() {
            continue;
        }
        if let Some(gp) = gameplay
            && gp.judged_notes.contains_key(&note.id)
        {
            continue;
        }
        let Some(pad) = note.touch_pad else {
            continue;
        };
        let (cx, cy) = display_touch_offset(pad.ring, pad.index, note.touch_radius, alpha_layout);

        // Alpha Touch JUST 反馈框：
        // 处于花瓣预警窗口之外亦可显示，仅跟随 ALPHA，不跟随 COLOR/SIZE/ANGLE，且叠于所有 Touch 之上。
        if let Some(al) = alpha
            && al.touch_just_visible(note, ni, time_sec)
        {
            let just_op = al.visual(note, ni, time_sec, AlphaTarget::Global, None).opacity;
            if just_op > 0.001 {
                let jsz = 128.0 * TOUCH_ASSET_SCALE * note_scale;
                just_frames.push(SpriteDraw::logical(
                    SpriteId::TouchJust,
                    cx,
                    cy,
                    jsz,
                    jsz,
                    0.0,
                    just_op,
                ));
            }
        }

        let timing = touch_timing(if alpha.is_some() {
            cfg.touch_speed
        } else {
            cfg.touch_speed * note.hs.abs()
        });
        let delta = if let Some(al) = alpha {
            al.touch_delta(note, ni, time_sec)
        } else {
            time_sec - note.time_sec
        };
        if delta <= -timing.duration_sec || delta >= 0.0 {
            continue;
        }

        let alpha_op = touch_pre_hit_alpha(delta, timing);
        let offset = touch_logical_offset(delta, TOUCH_START_OFFSET, TOUCH_CLOSED_OFFSET, timing)
            * note_scale;
        let alpha_vis = alpha.map(|al| al.visual(note, ni, time_sec, AlphaTarget::Global, None));
        let custom_img_idx = intern_custom_image(custom_images, note.skin_override.as_deref());

        let petal_spr = if note.is_mine {
            SpriteId::TouchMine
        } else if note.is_break {
            SpriteId::TouchBreak
        } else if note.is_each {
            SpriteId::TouchEach
        } else {
            SpriteId::Touch
        };
        let point_spr = if note.is_mine {
            SpriteId::TouchPointMine
        } else if note.is_break {
            SpriteId::TouchBreakPoint
        } else if note.is_each {
            SpriteId::TouchPointEach
        } else {
            SpriteId::TouchPoint
        };
        let effect = if note.is_mine {
            SpriteEffect::MineGray
        } else if note.is_break {
            SpriteEffect::BreakAnimate
        } else {
            SpriteEffect::None
        };

        let petal_w = 112.0 * TOUCH_ASSET_SCALE * note_scale;
        let petal_h = 82.0 * TOUCH_ASSET_SCALE * note_scale;
        let layout = [
            (0.0, -offset, 180.0_f32),
            (offset, 0.0, -90.0),
            (0.0, offset, 0.0),
            (-offset, 0.0, 90.0),
        ];
        for (dx, dy, ang) in layout {
            let mut sx = cx + dx;
            let mut sy = cy + dy;
            if let Some(vis) = alpha_vis {
                let vx = dx * vis.size_x;
                let vy = dy * vis.size_y;
                let rad = (-vis.angle).to_radians();
                let (rc, rs) = (rad.cos(), rad.sin());
                sx = cx + vx * rc - vy * rs;
                sy = cy + vx * rs + vy * rc;
            }
            let mut d = SpriteDraw::logical(
                petal_spr,
                sx,
                sy,
                petal_w,
                if custom_img_idx.is_some() { 0.0 } else { petal_h },
                ang,
                alpha_op,
            );
            d.effect = effect;
            d.custom_image_idx = custom_img_idx;
            if let Some(mut vis) = alpha_vis {
                if ((ang / 90.0).round() as i32) % 2 != 0 {
                    std::mem::swap(&mut vis.size_x, &mut vis.size_y);
                }
                apply_alpha_vis(&mut d, vis);
            }
            out.push(d);
        }

        // 重叠队列提示框（border_2 / border_3，仅在队首音符上绘制）
        let key = (pad.ring as u8, pad.index);
        if let Some(queue) = sensor_queues.get(&key)
            && queue.first() == Some(&ni)
        {
            let border_sz = 228.0 * TOUCH_ASSET_SCALE * note_scale;
            if queue.len() >= 2 {
                let q1 = queue[1];
                let m2 = &prepared.chart.notes[q1];
                let b2 = if m2.is_mine {
                    SpriteId::TouchBorder2Mine
                } else if m2.is_break {
                    SpriteId::TouchBreakBorder2
                } else if m2.is_each {
                    SpriteId::TouchBorder2Each
                } else {
                    SpriteId::TouchBorder2
                };
                let mut d = SpriteDraw::logical(b2, cx, cy, border_sz, border_sz, 0.0, 1.0);
                if let Some(al) = alpha {
                    let qd = al.touch_delta(m2, q1, time_sec);
                    d.opacity *= touch_pre_hit_alpha(qd, timing);
                    let qvis = al.visual(m2, q1, time_sec, AlphaTarget::Global, None);
                    apply_alpha_vis(&mut d, qvis);
                }
                out.push(d);
            }
            if queue.len() >= 3 {
                let q2 = queue[2];
                let m3 = &prepared.chart.notes[q2];
                let b3 = if m3.is_mine {
                    SpriteId::TouchBorder3Mine
                } else if m3.is_break {
                    SpriteId::TouchBreakBorder3
                } else if m3.is_each {
                    SpriteId::TouchBorder3Each
                } else {
                    SpriteId::TouchBorder3
                };
                let mut d = SpriteDraw::logical(b3, cx, cy, border_sz, border_sz, 0.0, 1.0);
                if let Some(al) = alpha {
                    let qd = al.touch_delta(m3, q2, time_sec);
                    d.opacity *= touch_pre_hit_alpha(qd, timing);
                    let qvis = al.visual(m3, q2, time_sec, AlphaTarget::Global, None);
                    apply_alpha_vis(&mut d, qvis);
                }
                out.push(d);
            }
        }

        let pt_sz = 32.0 * TOUCH_ASSET_SCALE * note_scale;
        let mut pt = SpriteDraw::logical(point_spr, cx, cy, pt_sz, pt_sz, 0.0, alpha_op);
        if note.is_mine {
            pt.effect = SpriteEffect::MineGray;
        }
        if let Some(vis) = alpha_vis {
            apply_alpha_vis(&mut pt, vis);
        }
        out.push(pt);
    }

    out.extend(just_frames);
}

// ============================================================================
// Layer 16: TouchHold（4 扇叶 fan3->fan0 + 中心点 + 顺时针 360° 进度弧）
// ============================================================================

fn emit_touch_hold_layer(
    prepared: &PreparedChart,
    alpha: Option<&AlphaScene>,
    time_sec: f64,
    cfg: &PlayerConfig,
    gameplay: Option<&GameplayState>,
    custom_images: &mut Vec<String>,
    out: &mut Vec<SpriteDraw>,
) {
    let note_scale = cfg.note_scale.clamp(0.5, 1.6);

    for (ni, note) in prepared.chart.notes.iter().enumerate() {
        if note.kind != NoteKind::TouchHold || note.borrowed_track.is_some() {
            continue;
        }
        if let Some(gp) = gameplay
            && gp.judged_notes.contains_key(&note.id)
        {
            continue;
        }
        let Some(pad) = note.touch_pad else {
            continue;
        };
        let hold_dur = note.hold_sec.max(0.001);
        let timing = touch_timing(if alpha.is_some() {
            cfg.touch_speed
        } else {
            cfg.touch_speed * note.hs.abs()
        });
        let delta = if let Some(al) = alpha {
            al.touch_delta(note, ni, time_sec)
        } else {
            time_sec - note.time_sec
        };
        let miss_tail = if note.is_fake { 0.15 } else { 0.0 };
        if delta <= -timing.duration_sec || delta >= hold_dur + miss_tail {
            continue;
        }

        let (cx, cy) = display_touch_offset(pad.ring, pad.index, note.touch_radius, alpha.is_some());
        let alpha_op = if delta < 0.0 {
            touch_pre_hit_alpha(delta, timing)
        } else {
            1.0
        };
        let offset = if delta < 0.0 {
            touch_logical_offset(delta, TOUCH_HOLD_START_OFFSET, TOUCH_HOLD_CLOSED_OFFSET, timing)
        } else {
            TOUCH_HOLD_CLOSED_OFFSET
        } * note_scale;
        let alpha_vis = alpha.map(|al| al.visual(note, ni, time_sec, AlphaTarget::Global, None));
        let custom_img_idx = intern_custom_image(custom_images, note.skin_override.as_deref());

        let effect = if note.is_mine {
            SpriteEffect::MineGray
        } else if note.is_break {
            SpriteEffect::BreakAnimate
        } else {
            SpriteEffect::None
        };

        let fan_w = 112.0 * TOUCH_ASSET_SCALE * note_scale;
        let fan_h = 82.0 * TOUCH_ASSET_SCALE * note_scale;
        let pieces = [
            (0u8, -135.0_f32, offset, -offset),
            (1u8, -45.0_f32, offset, offset),
            (2u8, 45.0_f32, -offset, offset),
            (3u8, 135.0_f32, -offset, -offset),
        ];
        for idx in (0..4).rev() {
            let (k, ang, dx, dy) = pieces[idx];
            let spr = if note.is_mine {
                SpriteId::TouchHoldMine(k)
            } else if note.is_break {
                SpriteId::TouchHoldBreak(k)
            } else {
                SpriteId::TouchHold(k)
            };
            let mut sx = cx + dx;
            let mut sy = cy + dy;
            if let Some(vis) = alpha_vis {
                let vx = dx * vis.size_x;
                let vy = dy * vis.size_y;
                let rad = (-vis.angle).to_radians();
                let (rc, rs) = (rad.cos(), rad.sin());
                sx = cx + vx * rc - vy * rs;
                sy = cy + vx * rs + vy * rc;
            }
            let mut d = SpriteDraw::logical(
                spr,
                sx,
                sy,
                fan_w,
                if custom_img_idx.is_some() { 0.0 } else { fan_h },
                ang,
                alpha_op,
            );
            d.effect = effect;
            d.custom_image_idx = custom_img_idx;
            if let Some(vis) = alpha_vis {
                apply_alpha_vis(&mut d, vis);
            }
            out.push(d);
        }

        let pt_spr = if note.is_mine {
            SpriteId::TouchPointMine
        } else if note.is_break {
            SpriteId::TouchBreakPoint
        } else if note.is_each {
            SpriteId::TouchPointEach
        } else {
            SpriteId::TouchPoint
        };
        let pt_sz = 32.0 * TOUCH_ASSET_SCALE * note_scale;
        let mut pt = SpriteDraw::logical(pt_spr, cx, cy, pt_sz, pt_sz, 0.0, alpha_op);
        if note.is_mine {
            pt.effect = SpriteEffect::MineGray;
        }
        if let Some(vis) = alpha_vis {
            apply_alpha_vis(&mut pt, vis);
        }
        out.push(pt);

        if delta >= 0.0 {
            let elapsed = if let Some(al) = alpha {
                al.touch_hold_elapsed(note, ni, time_sec)
            } else {
                delta
            };
            let progress = (elapsed / hold_dur).clamp(0.0, 1.0) as f32;
            if progress > 0.0 {
                let border_spr = if note.is_mine {
                    SpriteId::TouchHoldBorderMine
                } else if note.is_break {
                    SpriteId::TouchHoldBreakBorder
                } else {
                    SpriteId::TouchHoldBorder
                };
                let bw = 211.0 * TOUCH_ASSET_SCALE * note_scale;
                let bh = 210.0 * TOUCH_ASSET_SCALE * note_scale;
                let mut arc = SpriteDraw::logical(border_spr, cx, cy, bw, bh, 0.0, 1.0);
                arc.effect = SpriteEffect::ArcClip;
                arc.extra = progress;
                if let Some(vis) = alpha_vis {
                    arc.width *= vis.size_x;
                    arc.height *= vis.size_y;
                    arc.opacity *= vis.opacity;
                    arc.rot_deg -= vis.angle;
                }
                out.push(arc);
            }
        }
    }
}
