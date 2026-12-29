//! Alpha 动态音符运动与视觉求值器。
//!
//! 覆盖：
//! - 24 种缓动函数（`linear`/`ease*`/`sine*`/`expo*`/`circ*`/`smoothstep`/`smootherstep`/`back*`/`elastic*`/`bounce*`）
//! - 分段线性变速 `Scroll` 积分器（128 步曲线烘焙 + 零点拆分 + `appearance` / `first_crossing`）
//! - 外圈接近公式（`ring_speed`、`SPAWN`、`DESTROY`、`BOUNCE` 抛物线、`SPAWNMODE Once`）
//! - Slide 独立 `SV*slide` 分段归一化时间映射与 `slide_cuts` 隐藏箭头数
//! - Base（判定时刻锁定、按 appearance 起算）与 Live `V`（实时时刻、按事件时刻起算）双通道视觉解析

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

use mapperdx_simai::{
    AlphaCurve, AlphaEvent, AlphaKind, AlphaTarget, AlphaValue, Chart, Note, NoteKind, SlideShape,
    SlideTrack,
};

use crate::scene::{BakedTrack, SpriteDraw, SpriteEffect};
use crate::timing::{
    LOGICAL_DISTANCE_EDGE, SlideTrackTiming, TapApproachSample, sample_slide_track_pre_trace_opacity,
    touch_timing,
};

const EPSILON: f64 = 1e-7;
const SCALE_DISTANCE: f64 = 2.5;
const PIXELS_PER_UNIT: f64 = LOGICAL_DISTANCE_EDGE as f64 / 4.8;

#[derive(Debug, Clone, Copy)]
pub struct AlphaVisual {
    pub color: Option<[f32; 3]>,
    pub size_x: f32,
    pub size_y: f32,
    pub opacity: f32,
    pub angle: f32,
}

impl Default for AlphaVisual {
    fn default() -> Self {
        Self {
            color: None,
            size_x: 1.0,
            size_y: 1.0,
            opacity: 1.0,
            angle: 0.0,
        }
    }
}

/// 将 `AlphaVisual` 应用到单个精灵（注意 `rot_deg -= visual.angle`）。
#[inline]
pub fn apply_alpha_visual(sprite: &mut SpriteDraw, visual: AlphaVisual) {
    sprite.width *= visual.size_x;
    sprite.height *= visual.size_y;
    sprite.opacity *= visual.opacity;
    sprite.rot_deg -= visual.angle;
    if let Some(rgb) = visual.color {
        sprite.tint = rgb;
        sprite.effect = SpriteEffect::NoteColorTint;
    }
}

fn bounce_out(mut t: f64) -> f64 {
    if t < 1.0 / 2.75 {
        7.5625 * t * t
    } else if t < 2.0 / 2.75 {
        t -= 1.5 / 2.75;
        7.5625 * t * t + 0.75
    } else if t < 2.5 / 2.75 {
        t -= 2.25 / 2.75;
        7.5625 * t * t + 0.9375
    } else {
        t -= 2.625 / 2.75;
        7.5625 * t * t + 0.984375
    }
}

/// 缓动曲线进度求值（支持 back/elastic 超调）。
pub fn curve_progress(curve: &AlphaCurve, elapsed: f64) -> f64 {
    if curve.duration <= 0.0 || elapsed >= curve.duration {
        return 1.0;
    }
    if elapsed <= 0.0 {
        return 0.0;
    }
    let t = elapsed / curve.duration;
    let f = curve.easing.as_str();
    match f {
        "" | "linear" => return t,
        "smoothstep" => return t * t * (3.0 - 2.0 * t),
        "smootherstep" => return t * t * t * (t * (6.0 * t - 15.0) + 10.0),
        "sineinout" => return (1.0 - (PI * t).cos()) * 0.5,
        "elasticinout" => {
            let wave = ((20.0 * t - 11.125) * 2.0 * PI / 4.5).sin() * 0.5;
            return if t < 0.5 {
                -(20.0 * t - 10.0).exp2() * wave
            } else {
                1.0 + (10.0 - 20.0 * t).exp2() * wave
            };
        }
        _ => {}
    }
    let both = f.ends_with("inout");
    let ease_in = |x: f64| -> f64 {
        if f.starts_with("ease") {
            x.powf(curve.power)
        } else if f.starts_with("sine") {
            1.0 - (PI * x * 0.5).cos()
        } else if f.starts_with("expo") {
            (10.0 * x - 10.0).exp2()
        } else if f.starts_with("circ") {
            1.0 - (1.0 - x * x).max(0.0).sqrt()
        } else if f.starts_with("bounce") {
            1.0 - bounce_out(1.0 - x)
        } else if f.starts_with("elastic") {
            -(10.0 * x - 10.0).exp2() * ((10.0 * (1.0 - x) - 0.75) * 2.0 * PI / 3.0).sin()
        } else {
            let back = if both { 2.5949095 } else { 1.70158 };
            x * x * ((back + 1.0) * x - back)
        }
    };
    if both {
        if t < 0.5 {
            ease_in(2.0 * t) * 0.5
        } else {
            1.0 - ease_in(2.0 - 2.0 * t) * 0.5
        }
    } else if f.ends_with("in") {
        ease_in(t)
    } else {
        1.0 - ease_in(1.0 - t)
    }
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn scalar_at(event: Option<&AlphaEvent>, time: f64, fallback: f64) -> f64 {
    let Some(e) = event else {
        return fallback;
    };
    let c = &e.curve;
    lerp(c.from.x, c.to.x, curve_progress(c, time - e.second))
}

#[derive(Debug, Clone, Copy)]
struct NoteKey {
    stream: i32,
    kind: AlphaTarget,
    is_each: bool,
    is_break: bool,
    is_mine: bool,
}

fn note_key(note: &Note, component: AlphaTarget) -> NoteKey {
    let kind = if component != AlphaTarget::Global {
        component
    } else {
        match note.kind {
            NoteKind::Tap => {
                if note.is_force_star {
                    AlphaTarget::Star
                } else {
                    AlphaTarget::Tap
                }
            }
            NoteKind::Hold => AlphaTarget::Hold,
            NoteKind::Slide => AlphaTarget::Star,
            NoteKind::Touch => AlphaTarget::Touch,
            NoteKind::TouchHold => AlphaTarget::TouchHold,
            NoteKind::NoiseZone => AlphaTarget::BlockArea,
        }
    };
    NoteKey {
        stream: note.stream,
        kind,
        is_each: note.is_each,
        is_break: note.is_break,
        is_mine: note.is_mine,
    }
}

fn note_key_for_slide_track(note: &Note, track: &SlideTrack, component: AlphaTarget) -> NoteKey {
    NoteKey {
        stream: note.stream,
        kind: component,
        is_each: note.is_each,
        is_break: track.is_break,
        is_mine: track.is_mine,
    }
}

type TrackMap = HashMap<u64, Vec<usize>>;

#[inline]
fn track_id(stream: i32, kind: AlphaKind, target: AlphaTarget) -> u64 {
    ((stream as u64) << 16) | ((kind as u64) << 8) | (target as u64)
}

fn lookup<'a>(
    events: &'a [AlphaEvent],
    tracks: &TrackMap,
    stream: i32,
    kind: AlphaKind,
    target: AlphaTarget,
    second: f64,
) -> Option<&'a AlphaEvent> {
    let entries = tracks.get(&track_id(stream, kind, target))?;
    let pos = entries.partition_point(|&idx| events[idx].second <= second + EPSILON);
    if pos == 0 {
        return None;
    }
    let ev = &events[entries[pos - 1]];
    if ev.reset { None } else { Some(ev) }
}

fn resolve<'a>(
    events: &'a [AlphaEvent],
    tracks: &TrackMap,
    note: NoteKey,
    kind: AlphaKind,
    second: f64,
    global: bool,
) -> Option<&'a AlphaEvent> {
    let at = |t: AlphaTarget| lookup(events, tracks, note.stream, kind, t, second);
    let is_color = matches!(kind, AlphaKind::Color | AlphaKind::ColorV);
    if global {
        if note.is_mine && is_color {
            return None;
        }
        if note.kind == AlphaTarget::BlockArea && kind != AlphaKind::Hs {
            return None;
        }
        if note.kind == AlphaTarget::Slide
            && matches!(kind, AlphaKind::Hs | AlphaKind::Size | AlphaKind::SizeV)
        {
            return None;
        }
        if matches!(note.kind, AlphaTarget::Slide | AlphaTarget::SlideStar)
            && matches!(kind, AlphaKind::Angle | AlphaKind::AngleV)
        {
            return None;
        }
        return at(AlphaTarget::Global);
    }
    if note.is_mine {
        let ev = at(AlphaTarget::Mine);
        if ev.is_some() || is_color {
            return ev;
        }
    }
    if note.is_break
        && let Some(ev) = at(AlphaTarget::Break)
    {
        return Some(ev);
    }
    if note.is_each
        && let Some(ev) = at(AlphaTarget::Each)
    {
        return Some(ev);
    }
    if let Some(ev) = at(note.kind) {
        return Some(ev);
    }
    if is_color && note.kind == AlphaTarget::Star {
        at(AlphaTarget::Tap)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy)]
struct Knot {
    time: f64,
    speed: f64,
    slope: f64,
    area: f64,
}

#[derive(Debug, Clone)]
struct Scroll {
    points: Vec<Knot>,
}

impl Scroll {
    fn constant_one() -> Self {
        Self {
            points: vec![Knot {
                time: 0.0,
                speed: 1.0,
                slope: 0.0,
                area: 0.0,
            }],
        }
    }

    fn at(&self, time: f64) -> &Knot {
        let pos = self.points.partition_point(|p| p.time <= time);
        if pos == 0 {
            &self.points[0]
        } else {
            &self.points[pos - 1]
        }
    }

    fn integral(&self, time: f64) -> f64 {
        let p = self.at(time);
        let dt = time - p.time;
        p.area + dt * (p.speed + 0.5 * p.slope * dt.max(0.0))
    }

    fn velocity(&self, time: f64) -> f64 {
        let p = self.at(time);
        p.speed + p.slope * (time - p.time).max(0.0)
    }

    fn direction(&self, time: f64) -> f64 {
        let s = self.velocity(time);
        if s.abs() > EPSILON {
            return s.signum();
        }
        for p in self.points.iter().rev() {
            if p.time < time && p.speed.abs() > EPSILON {
                return p.speed.signum();
            }
        }
        1.0
    }

    fn bake<F: Fn(f64, f64) -> f64>(mut boundaries: Vec<f64>, value: F) -> Self {
        boundaries.sort_by(|a, b| a.total_cmp(b));
        boundaries.dedup();
        let mut s = Self {
            points: Vec::with_capacity(boundaries.len() + 8),
        };
        for i in 0..boundaries.len() {
            let time = boundaries[i];
            let end = boundaries.get(i + 1).copied().unwrap_or(time);
            let v = value(time, time);
            let slope = if end > time {
                (value(time, end) - v) / (end - time)
            } else {
                0.0
            };
            let area = if s.points.is_empty() {
                0.0
            } else {
                s.integral(time)
            };
            s.points.push(Knot {
                time,
                speed: v,
                slope,
                area,
            });
            if slope == 0.0 {
                continue;
            }
            let zero = time - v / slope;
            if zero > time + EPSILON && zero < end - EPSILON {
                let za = s.integral(zero);
                s.points.push(Knot {
                    time: zero,
                    speed: 0.0,
                    slope,
                    area: za,
                });
            }
        }
        s
    }

    fn last_time(&self, judge: f64, threshold: f64) -> f64 {
        let mut end = judge;
        let mut idx = self.points.partition_point(|p| p.time <= judge);
        while idx > 0 {
            idx -= 1;
            let point = &self.points[idx];
            let value = self.integral(end);
            if (value - threshold).abs() <= EPSILON {
                return end;
            }
            if threshold >= point.area.min(value) && threshold <= point.area.max(value) {
                let mut lo = point.time;
                let mut hi = end;
                let inc = value > point.area;
                for _ in 0..36 {
                    let mid = (lo + hi) * 0.5;
                    if (self.integral(mid) < threshold) == inc {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                return (lo + hi) * 0.5;
            }
            end = point.time;
        }
        let first = &self.points[0];
        if first.speed.abs() > EPSILON {
            let t = first.time + (threshold - first.area) / first.speed;
            if t <= end + EPSILON {
                return t.min(end);
            }
        }
        f64::NEG_INFINITY
    }

    fn appearance(&self, judge: f64, distance: f64, speed: f64, touch: bool) -> f64 {
        if speed.abs() < EPSILON {
            return judge;
        }
        let at_judge = self.integral(judge);
        let before = self.last_time(judge, at_judge - distance / speed);
        let latest = if touch {
            before.max(self.last_time(judge, at_judge + distance / speed))
        } else {
            before
        };
        if latest.is_finite() { latest } else { judge }
    }

    fn first_crossing(&self, judge: f64, distance: f64, speed: f64, mut start: f64) -> f64 {
        start = start.min(judge);
        if speed.abs() < EPSILON {
            return start;
        }
        let threshold = self.integral(judge) - distance / speed;
        let reached = |t: f64| (self.integral(t) - threshold) * speed >= -EPSILON;
        if reached(start) {
            return start;
        }
        let next = self.points.partition_point(|p| p.time <= start);
        for i in next..=self.points.len() {
            let end = if i < self.points.len() {
                judge.min(self.points[i].time)
            } else {
                judge
            };
            if end <= start {
                continue;
            }
            if reached(end) {
                let mut lo = start;
                let mut hi = end;
                for _ in 0..36 {
                    let mid = (lo + hi) * 0.5;
                    if reached(mid) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                return hi;
            }
            if end >= judge {
                break;
            }
            start = end;
        }
        judge
    }
}

fn make_scroll(events: &[AlphaEvent], tracks: &TrackMap, stream: i32, target: AlphaTarget) -> Scroll {
    let mut times = vec![0.0];
    for t in [AlphaTarget::Global, target] {
        if t == AlphaTarget::Global && target == AlphaTarget::Slide {
            continue;
        }
        if let Some(list) = tracks.get(&track_id(stream, AlphaKind::Sv, t)) {
            for &idx in list {
                let ev = &events[idx];
                times.push(ev.second);
                let steps = if ev.curve.easing == "linear" || ev.curve.easing.is_empty() {
                    1
                } else {
                    128
                };
                if ev.curve.duration > 0.0 {
                    for i in 1..=steps {
                        times.push(ev.second + ev.curve.duration * (i as f64) / (steps as f64));
                    }
                }
            }
        }
    }
    Scroll::bake(times, |at, t| {
        let mut ev = lookup(events, tracks, stream, AlphaKind::Sv, target, at);
        if ev.is_none() && target != AlphaTarget::Slide {
            ev = lookup(events, tracks, stream, AlphaKind::Sv, AlphaTarget::Global, at);
        }
        scalar_at(ev, t, 1.0)
    })
}

fn birth_curve(
    source: &Scroll,
    judge: f64,
    end_sec: f64,
    hs: &AlphaCurve,
    distance: f64,
    appearance: &mut f64,
) -> Arc<Scroll> {
    let value = |elapsed: f64| lerp(hs.from.x, hs.to.x, curve_progress(hs, elapsed));
    let integral = |start: f64| {
        let dt = (judge - start) / 64.0;
        let mut sum = 0.0;
        for i in 0..64 {
            let at = start + (i as f64 + 0.5) * dt;
            sum += source.velocity(at) * value(at - start) * dt;
        }
        sum
    };
    let s0 = if hs.from.x == 0.0 { hs.to.x } else { hs.from.x };
    let sign = s0.signum() * source.direction(judge);
    let reached = |t: f64| integral(t) * sign >= distance;
    let mut lo = judge - (judge - *appearance).max(0.01);
    for _ in 0..24 {
        if reached(lo) {
            break;
        }
        lo = judge - 2.0 * (judge - lo);
    }
    if reached(lo) {
        let mut hi = judge;
        for _ in 0..28 {
            let mid = (hi + lo) * 0.5;
            if reached(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        *appearance = (hi + lo) * 0.5;
    }
    let start = *appearance;
    let end = judge.max(end_sec) + 0.15;
    let mut times = vec![start, judge, end];
    for p in &source.points {
        if p.time > start && p.time < end {
            times.push(p.time);
        }
    }
    for i in 1..=128 {
        let t = start + hs.duration * (i as f64) / 128.0;
        if t < end {
            times.push(t);
        }
    }
    Arc::new(Scroll::bake(times, |at, t| {
        let sample_t = if (at - t).abs() == 0.0 {
            t
        } else if t > at {
            t - 1e-12
        } else {
            t + 1e-12
        };
        source.velocity(sample_t) * value(t - start)
    }))
}

/// Slide 区域累计擦除箭头数查找表。
fn slide_cuts(shape: &SlideShape, start: u8, end: u8) -> &'static [u8] {
    if !(1..=8).contains(&start) || !(1..=8).contains(&end) {
        return &[];
    }
    let span = ((end as i32 - start as i32).rem_euclid(8)) as usize;
    let mirror = (8 - span) % 8;
    match shape {
        SlideShape::Straight => match span {
            2 | 6 => &[2, 8, 13],
            3 | 5 => &[3, 8, 12, 18],
            _ => &[3, 6, 11, 15, 19],
        },
        SlideShape::CenterV => &[3, 6, 11, 15, 19],
        SlideShape::ThunderS | SlideShape::ThunderZ => &[3, 8, 11, 17, 21, 24, 30],
        SlideShape::GrandV { mid } => {
            const TURNS: [&[u8]; 5] = [
                &[],
                &[2, 7, 15, 21, 26, 32],
                &[2, 8, 17, 20, 26, 29, 34],
                &[2, 8, 17, 22, 26, 32],
                &[2, 8, 16, 22, 28],
            ];
            let Some(mid_lane) = mid.as_button() else {
                return &[];
            };
            let leg = ((mid_lane as i32 - start as i32).rem_euclid(8)) as usize;
            let idx = if leg == 6 { span } else { mirror };
            TURNS[idx.min(4)]
        }
        SlideShape::ShortArc | SlideShape::ArcLeft | SlideShape::ArcRight => {
            const ARCS: [&[u8]; 8] = [
                &[3, 11, 19, 27, 35, 43, 50, 58, 63],
                &[3, 7],
                &[3, 11, 15],
                &[3, 11, 19, 23],
                &[3, 11, 19, 27, 31],
                &[3, 11, 19, 27, 35, 39],
                &[3, 11, 19, 27, 35, 43, 47],
                &[3, 11, 19, 27, 35, 43, 50, 55],
            ];
            let upper = start <= 2 || start >= 7;
            if matches!(shape, SlideShape::ShortArc) {
                ARCS[span.min(mirror)]
            } else {
                let is_right = matches!(shape, SlideShape::ArcRight);
                ARCS[if is_right == upper { span } else { mirror }]
            }
        }
        SlideShape::LoopP | SlideShape::LoopQ => {
            const SINGLES: [&[u8]; 8] = [
                &[3, 8, 11, 14, 17, 21, 24, 27, 33],
                &[3, 8, 11, 14, 18, 21, 24, 30],
                &[3, 9, 12, 16, 19, 23, 27],
                &[3, 9, 13, 16, 20, 24],
                &[3, 9, 13, 17, 21],
                &[3, 8, 11, 15, 18, 21, 25, 28, 31, 35, 38, 42],
                &[3, 8, 12, 15, 18, 22, 25, 28, 32, 35, 39],
                &[3, 8, 11, 14, 17, 21, 24, 27, 30, 36],
            ];
            let idx = if matches!(shape, SlideShape::LoopP) {
                span
            } else {
                mirror
            };
            SINGLES[idx]
        }
        SlideShape::BigLoopP | SlideShape::BigLoopQ => {
            const DOUBLES: [&[u8]; 8] = [
                &[3, 7, 13, 17, 26, 32, 35],
                &[3, 7, 12, 16, 25, 28],
                &[3, 6, 12, 15, 22],
                &[3, 7, 12, 16, 25, 29, 35, 40, 44, 49],
                &[3, 7, 12, 16, 25, 29, 35, 40, 44, 49],
                &[3, 7, 12, 16, 25, 28, 34, 38, 41, 48],
                &[3, 7, 13, 17, 27, 31, 37, 41, 46],
                &[3, 7, 12, 16, 25, 29, 35, 41],
            ];
            let idx = if matches!(shape, SlideShape::BigLoopP) {
                span
            } else {
                mirror
            };
            DOUBLES[idx]
        }
        _ => &[],
    }
}

#[derive(Debug, Clone)]
struct SlideTrackMotion {
    slide: Option<Arc<Scroll>>,
    slide_fade: Option<Arc<Scroll>>,
    segment_starts: Vec<f64>,
    timing: SlideTrackTiming,
}

#[derive(Debug, Clone)]
struct NoteMotion {
    scroll: Arc<Scroll>,
    hs: f64,
    spawn: f64,
    destroy: f64,
    bounce: f64,
    direction: f64,
    once: bool,
    bounce_hs: f64,
    visible: f64,
    appearance: f64,
    crossed: f64,
    tail_crossed: f64,
    touch_duration: f64,
    touch_just_second: f64,
    slide_tracks: Vec<SlideTrackMotion>,
}

/// 针对指定 `(tap_flow_speed, touch_flow_speed)` 预烘焙的完整 Alpha 场景缓存。
#[derive(Debug)]
pub struct AlphaScene {
    pub tap_flow_speed: f64,
    pub touch_flow_speed: f64,
    pub ring_speed: f64,
    events: Vec<AlphaEvent>,
    tracks: TrackMap,
    motions: Vec<NoteMotion>,
    animated_size: bool,
    animated_color: bool,
    animated_alpha: bool,
}

impl AlphaScene {
    pub fn build(
        chart: &Chart,
        baked_slides: &HashMap<(usize, usize), BakedTrack>,
        tap_flow_speed: f64,
        touch_flow_speed: f64,
    ) -> Self {
        let events = chart.alpha_events.clone();
        let ring_speed =
            107.25 / (71.4184491 * (tap_flow_speed + 0.9975).powf(-0.985558604));
        let mut tracks: TrackMap = HashMap::new();
        let mut animated_size = false;
        let mut animated_color = false;
        let mut animated_alpha = false;

        for (idx, ev) in events.iter().enumerate() {
            if ev.kind <= AlphaKind::AngleV {
                tracks
                    .entry(track_id(ev.stream, ev.kind, ev.target))
                    .or_default()
                    .push(idx);
            }
            if !ev.curve.easing.is_empty() {
                animated_size |= matches!(ev.kind, AlphaKind::Size | AlphaKind::SizeV);
                animated_color |= matches!(ev.kind, AlphaKind::Color | AlphaKind::ColorV);
                animated_alpha |= matches!(ev.kind, AlphaKind::Alpha | AlphaKind::AlphaV);
            }
        }

        let mut curves: HashMap<u64, Arc<Scroll>> = HashMap::new();
        let mut curve_for = |stream: i32, target: AlphaTarget| -> Arc<Scroll> {
            let id = track_id(stream, AlphaKind::Sv, target);
            curves
                .entry(id)
                .or_insert_with(|| Arc::new(make_scroll(&events, &tracks, stream, target)))
                .clone()
        };

        let mut motions = Vec::with_capacity(chart.notes.len());
        for (ni, note) in chart.notes.iter().enumerate() {
            let nk = note_key(note, AlphaTarget::Global);
            let is_touch = matches!(
                nk.kind,
                AlphaTarget::Touch | AlphaTarget::TouchHold | AlphaTarget::BlockArea
            );
            let find = |kind: AlphaKind, target: NoteKey| -> Option<&AlphaEvent> {
                resolve(&events, &tracks, target, kind, note.time_sec, false)
                    .or_else(|| resolve(&events, &tracks, target, kind, note.time_sec, true))
            };
            let attr = |kind: AlphaKind, fallback: f64| -> f64 {
                find(kind, nk).map_or(fallback, |e| e.curve.to.x)
            };
            let has_sv = |t: AlphaTarget| tracks.contains_key(&track_id(nk.stream, AlphaKind::Sv, t));
            let sv_type = if nk.is_mine && has_sv(AlphaTarget::Mine) {
                AlphaTarget::Mine
            } else if nk.is_break && has_sv(AlphaTarget::Break) {
                AlphaTarget::Break
            } else if nk.is_each && has_sv(AlphaTarget::Each) {
                AlphaTarget::Each
            } else {
                nk.kind
            };

            let mut scroll = curve_for(nk.stream, sv_type);
            let judge = note.time_sec;
            let mut hs = find(AlphaKind::Hs, nk).map_or(1.0, |e| e.curve.from.x);

            let mut spawn = 1.225;
            let mut destroy = 4.8;
            let mut once = false;
            let mut bounce = 0.0;
            let mut bounce_hs = 1.0;
            let mut direction = 1.0;
            let mut touch_duration = 0.0;
            let mut visible;
            let mut appearance;

            let phys_dist = |sp: f64, ds: f64| {
                if is_touch {
                    3.209385682 * touch_flow_speed.powf(-0.9549621752)
                } else {
                    ((ds - sp).abs() + SCALE_DISTANCE) / ring_speed
                }
            };

            if is_touch {
                let speed = (hs * touch_flow_speed).abs();
                touch_duration = 3.209385682 * speed.max(0.0001).powf(-0.9549621752);
                let initial = scroll.integral(judge.min(-2.0));
                let far_edge = scroll.integral(judge) + touch_duration;
                visible = scroll.first_crossing(
                    judge,
                    touch_duration,
                    if initial > far_edge { -1.0 } else { 1.0 },
                    -2.0,
                );
                appearance = scroll.appearance(
                    judge,
                    touch_duration,
                    if speed <= EPSILON { 0.0 } else { 1.0 },
                    true,
                );
            } else {
                spawn = attr(AlphaKind::Spawn, 1.225);
                destroy = attr(AlphaKind::Destroy, 4.8);
                once = attr(AlphaKind::SpawnMode, 0.0) != 0.0;
                bounce = attr(AlphaKind::Bounce, 0.0);
                let dist = phys_dist(spawn, destroy);
                visible = scroll.first_crossing(judge, dist, hs, -2.0);
                appearance = scroll.appearance(judge, dist, hs, false);
            }

            let mut takeoff = judge;
            if bounce > 0.0 && hs.abs() > EPSILON {
                bounce_hs = hs;
                direction = scroll.direction(judge) * hs.signum();
                takeoff = scroll.first_crossing(judge, bounce, hs * direction, -2.0);
            }

            if let Some(hs_ev) = find(AlphaKind::Hs, nk)
                && !hs_ev.curve.easing.is_empty()
            {
                let dist = phys_dist(spawn, destroy);
                scroll = birth_curve(
                    &scroll,
                    judge,
                    note.end_time_sec(),
                    &hs_ev.curve,
                    dist,
                    &mut appearance,
                );
                hs = 1.0;
                visible = appearance;
                if is_touch {
                    touch_duration = dist;
                }
            }

            let mut touch_just_second = f64::INFINITY;
            if nk.kind == AlphaTarget::Touch {
                let initial = scroll.integral(visible) - scroll.integral(judge);
                let just_window = 0.02 - 2.0 * EPSILON;
                touch_just_second = if hs.abs() <= EPSILON {
                    visible
                } else {
                    scroll.first_crossing(
                        judge,
                        just_window,
                        if initial > 0.0 { -1.0 } else { 1.0 },
                        visible,
                    )
                };
            }

            let mut crossed = 0.0;
            let mut tail_crossed = 0.0;
            if once {
                let length = (destroy - spawn).abs();
                crossed = scroll.first_crossing(judge, length, ring_speed * hs, -2.0);
                tail_crossed =
                    scroll.first_crossing(note.end_time_sec(), length, ring_speed * hs, -2.0);
            }
            if bounce > 0.0 {
                visible = takeoff;
            }
            if note.borrowed_track.is_some() {
                visible = judge;
                appearance = judge;
            }

            // 每条 Slide 轨迹（或借用轨迹载体）的独立 fade 与 SV*slide 曲线
            let mut slide_tracks = Vec::new();
            if let Some(bt) = &note.borrowed_track {
                let trace_start = judge;
                let trace_end = judge + bt.duration_sec.max(0.01);
                let uses_sv =
                    uses_slide_scroll(&events, &tracks, nk.stream, trace_start, trace_end);
                slide_tracks.push(SlideTrackMotion {
                    slide: if uses_sv {
                        Some(curve_for(nk.stream, AlphaTarget::Slide))
                    } else {
                        None
                    },
                    slide_fade: None,
                    segment_starts: Vec::new(),
                    timing: SlideTrackTiming {
                        appear_lead_in_sec: 0.0,
                        full_bright_lead_in_sec: 0.0,
                    },
                });
            } else if note.kind == NoteKind::Slide {
                for (si, st) in note.slides.iter().enumerate() {
                    let hs_slide =
                        lookup(&events, &tracks, nk.stream, AlphaKind::Hs, AlphaTarget::Slide, judge);
                    let speed = ring_speed * hs_slide.map_or(1.0, |e| e.curve.from.x).abs();
                    let dist = if note.is_slide_sudden {
                        0.0
                    } else if st.is_wifi() {
                        3.0
                    } else {
                        3.926913
                    };
                    let mut lead = if speed <= 0.0001 { 0.0 } else { dist / speed };
                    let mut slide_fade = None;
                    let sk = note_key_for_slide_track(note, st, AlphaTarget::Slide);
                    if dist > 0.0
                        && let Some(anim) = find(AlphaKind::Hs, sk)
                        && !anim.curve.easing.is_empty()
                    {
                        let steady = Scroll::constant_one();
                        let mut app = judge - lead;
                        slide_fade = Some(birth_curve(
                            &steady,
                            judge,
                            st.end_time(judge),
                            &anim.curve,
                            dist / ring_speed,
                            &mut app,
                        ));
                        lead = judge - app;
                    }
                    let timing = SlideTrackTiming {
                        appear_lead_in_sec: lead,
                        full_bright_lead_in_sec: 0.0,
                    };

                    let trace_start = st.start_time(judge);
                    let trace_end = st.end_time(judge);
                    let uses_sv = uses_slide_scroll(&events, &tracks, nk.stream, trace_start, trace_end);
                    let (slide_curve, seg_starts) = if uses_sv {
                        let sc = curve_for(nk.stream, AlphaTarget::Slide);
                        let starts = connected_starts(
                            baked_slides.get(&(ni, si)),
                            trace_start,
                            trace_end,
                        );
                        (Some(sc), starts)
                    } else {
                        (None, Vec::new())
                    };

                    slide_tracks.push(SlideTrackMotion {
                        slide: slide_curve,
                        slide_fade,
                        segment_starts: seg_starts,
                        timing,
                    });
                }
            }

            motions.push(NoteMotion {
                scroll,
                hs,
                spawn,
                destroy,
                bounce,
                direction,
                once,
                bounce_hs,
                visible,
                appearance,
                crossed,
                tail_crossed,
                touch_duration,
                touch_just_second,
                slide_tracks,
            });
        }

        Self {
            tap_flow_speed,
            touch_flow_speed,
            ring_speed,
            events,
            tracks,
            motions,
            animated_size,
            animated_color,
            animated_alpha,
        }
    }

    pub fn appearance(&self, note_idx: usize) -> f64 {
        self.motions.get(note_idx).map_or(0.0, |m| m.appearance)
    }

    pub fn visible_start(&self, note_idx: usize) -> f64 {
        self.motions.get(note_idx).map_or(0.0, |m| m.visible)
    }

    pub fn bounce_lead(&self, note: &Note, note_idx: usize) -> f64 {
        let Some(m) = self.motions.get(note_idx) else {
            return 0.0;
        };
        if m.bounce <= 0.0 {
            return 0.0;
        }
        if note.kind == NoteKind::Slide && note.is_slide_no_head {
            return 0.0;
        }
        (note.time_sec - m.visible).max(0.0)
    }

    pub fn destroy_distance(&self, note_idx: usize) -> f32 {
        self.motions
            .get(note_idx)
            .map_or(LOGICAL_DISTANCE_EDGE, |m| (m.destroy * PIXELS_PER_UNIT) as f32)
    }

    /// 外圈音符接近/反弹/拉伸位置与缩放采样。
    pub fn ring(&self, note: &Note, note_idx: usize, now: f64, tail: bool) -> TapApproachSample {
        let Some(m) = self.motions.get(note_idx) else {
            return TapApproachSample {
                distance: 0.0,
                scale: 0.0,
            };
        };
        let target = if tail {
            note.end_time_sec()
        } else {
            note.time_sec
        };
        if now >= target && (!note.is_fake || note.kind == NoteKind::Hold) {
            return TapApproachSample {
                distance: (m.destroy * PIXELS_PER_UNIT) as f32,
                scale: 1.0,
            };
        }
        let delta = m.scroll.integral(now) - m.scroll.integral(target);
        let sign = if m.destroy < m.spawn { -1.0 } else { 1.0 };

        if m.bounce > 0.0 && tail {
            let head = self.ring(note, note_idx, now, false);
            if head.scale <= 0.0 {
                return TapApproachSample {
                    distance: 0.0,
                    scale: 0.0,
                };
            }
            let remaining = m.scroll.integral(target) - m.scroll.integral(now.max(note.time_sec));
            let limit = (m.destroy - m.spawn).abs();
            let body = (sign * self.ring_speed * m.hs * remaining).clamp(-limit, limit);
            return TapApproachSample {
                distance: head.distance - (body * PIXELS_PER_UNIT) as f32,
                scale: if body.abs() > 0.001 { 1.0 } else { 0.0 },
            };
        }

        if m.bounce > 0.0 && now < target {
            let t = 1.0 + m.direction * m.bounce_hs * delta / m.bounce;
            if now < m.visible || (t < -EPSILON && !m.once) {
                return TapApproachSample {
                    distance: 0.0,
                    scale: 0.0,
                };
            }
            let radius = m.destroy - m.direction * (m.destroy - m.spawn) * 4.0 * t * (1.0 - t);
            return TapApproachSample {
                distance: (radius * PIXELS_PER_UNIT) as f32,
                scale: 1.0,
            };
        }

        let radius = m.destroy + sign * self.ring_speed * m.hs * delta;
        let distance = (radius - m.spawn) * sign;
        if distance >= 0.0 || (m.once && now >= if tail { m.tail_crossed } else { m.crossed }) {
            return TapApproachSample {
                distance: (radius * PIXELS_PER_UNIT) as f32,
                scale: 1.0,
            };
        }
        TapApproachSample {
            distance: (m.spawn * PIXELS_PER_UNIT) as f32,
            scale: if tail {
                0.0
            } else {
                (1.0 + distance / SCALE_DISTANCE).clamp(0.0, 1.0) as f32
            },
        }
    }

    pub fn touch_warning_progress(&self, note: &Note, note_idx: usize, now: f64) -> f64 {
        let Some(m) = self.motions.get(note_idx) else {
            return -1.0;
        };
        if m.touch_duration <= 0.0 {
            return -1.0;
        }
        if m.hs.abs() <= EPSILON {
            return 1.0;
        }
        let dist = (m.scroll.integral(now) - m.scroll.integral(note.time_sec)).abs();
        1.0 - dist / m.touch_duration
    }

    /// 借用轨迹载体 Hold 的瞬时可视化长度（逻辑像素）。
    pub fn carrier_hold_length(&self, note: &Note, note_idx: usize) -> f32 {
        let Some(m) = self.motions.get(note_idx) else {
            return 0.0;
        };
        let delta = m.scroll.integral(note.time_sec + note.hold_sec.max(0.0))
            - m.scroll.integral(note.time_sec);
        (delta * m.hs * self.ring_speed * PIXELS_PER_UNIT).abs() as f32
    }

    /// 借用轨迹载体或滑条当前是否处于反向倒退速度（`SV*slide < 0`）。
    pub fn slide_is_backward(&self, note_idx: usize, slide_idx: usize, now: f64) -> bool {
        self.motions
            .get(note_idx)
            .and_then(|m| m.slide_tracks.get(slide_idx))
            .and_then(|s| s.slide.as_deref())
            .is_some_and(|c| c.velocity(now) < 0.0)
    }

    pub fn touch_delta(&self, note: &Note, note_idx: usize, now: f64) -> f64 {
        if now >= note.time_sec {
            if note.is_fake && note.kind == NoteKind::Touch && now <= note.time_sec + 0.316667 {
                return -EPSILON;
            }
            return now - note.time_sec;
        }
        let t = self.touch_warning_progress(note, note_idx, now);
        let timing = touch_timing(self.touch_flow_speed);
        if t <= 0.0 {
            return -timing.duration_sec;
        }
        ((t - 1.0) * timing.duration_sec).min(-EPSILON)
    }

    pub fn touch_just_visible(&self, note: &Note, note_idx: usize, now: f64) -> bool {
        if note.borrowed_track.is_some() {
            return false;
        }
        let Some(m) = self.motions.get(note_idx) else {
            return false;
        };
        if now < m.touch_just_second {
            return false;
        }
        let end = if note.is_fake {
            note.time_sec + 0.316667
        } else {
            note.time_sec
        };
        if note.is_fake {
            now <= end
        } else {
            now < end
        }
    }

    pub fn touch_hold_elapsed(&self, note: &Note, note_idx: usize, now: f64) -> f64 {
        let Some(m) = self.motions.get(note_idx) else {
            return now - note.time_sec;
        };
        if m.hs.abs() < EPSILON {
            return 0.0;
        }
        let delta = m.scroll.integral(now) - m.scroll.integral(note.time_sec);
        if m.hs < 0.0 { -delta } else { delta }
    }

    pub fn track_timing(&self, note_idx: usize, slide_idx: usize) -> Option<SlideTrackTiming> {
        self.motions
            .get(note_idx)
            .and_then(|m| m.slide_tracks.get(slide_idx))
            .map(|s| s.timing)
    }

    pub fn track_opacity(
        &self,
        note: &Note,
        note_idx: usize,
        slide_idx: usize,
        now: f64,
        timing: SlideTrackTiming,
    ) -> f32 {
        let Some(sm) = self
            .motions
            .get(note_idx)
            .and_then(|m| m.slide_tracks.get(slide_idx))
        else {
            return sample_slide_track_pre_trace_opacity(note.time_sec, now, timing);
        };
        let Some(curve) = sm.slide_fade.as_deref() else {
            return sample_slide_track_pre_trace_opacity(note.time_sec, now, timing);
        };
        if now >= note.time_sec {
            return 1.0;
        }
        let appearance = note.time_sec - timing.appear_lead_in_sec;
        if now <= appearance {
            return 0.0;
        }
        let origin = curve.integral(appearance);
        let dist = curve.integral(note.time_sec) - origin;
        if dist.abs() <= 1e-6 {
            return 0.0;
        }
        ((curve.integral(now) - origin) / dist).clamp(0.0, 1.0) as f32
    }

    /// Slide 动态进度时间映射（支持 `SV*slide` 分段归一化滚动）。
    pub fn slide_second_at(
        &self,
        note: &Note,
        note_idx: usize,
        slide_idx: usize,
        track: &SlideTrack,
        baked: Option<&BakedTrack>,
        now: f64,
    ) -> f64 {
        let mut start = track.start_time(note.time_sec);
        let mut end = track.end_time(note.time_sec);
        let Some(sm) = self
            .motions
            .get(note_idx)
            .and_then(|m| m.slide_tracks.get(slide_idx))
        else {
            return now;
        };
        let Some(curve) = sm.slide.as_deref() else {
            return now;
        };
        if now <= start || now >= end {
            return now;
        }
        let mut mapped_start = start;
        let mut mapped_dur = end - start;
        if !sm.segment_starts.is_empty()
            && let Some(BakedTrack::Slide { seg_fracs, .. }) = baked
        {
            let next = sm.segment_starts.partition_point(|&t| t <= now);
            let i = next.saturating_sub(1).min(sm.segment_starts.len() - 1);
            start = sm.segment_starts[i];
            end = sm.segment_starts.get(i + 1).copied().unwrap_or(end);
            if let Some(&(f0, df)) = seg_fracs.get(i) {
                let total_dur = track.duration_sec.max(1e-6);
                mapped_start = track.start_time(note.time_sec) + f0 * total_dur;
                mapped_dur = df * total_dur;
            }
        }
        let dur = end - start;
        if dur <= 1e-6 {
            return end;
        }
        let first = curve.integral(start);
        let total = curve.integral(end) - first;
        let elapsed = curve.integral(now) - first;
        let denom = if total > 1e-6 { total } else { dur };
        mapped_start + mapped_dur * (elapsed / denom).clamp(0.0, 1.0)
    }

    pub fn has_slide_sv(&self, note_idx: usize, slide_idx: usize) -> bool {
        self.motions
            .get(note_idx)
            .and_then(|m| m.slide_tracks.get(slide_idx))
            .is_some_and(|s| s.slide.is_some())
    }

    /// 收集 Slide 滚动单调区间边界点（供 150ms 箭头收缩二分使用）。
    pub fn slide_time_boundaries(
        &self,
        note: &Note,
        note_idx: usize,
        slide_idx: usize,
        track: &SlideTrack,
        from: f64,
        to: f64,
    ) -> Vec<f64> {
        let mut times = Vec::new();
        let Some(sm) = self
            .motions
            .get(note_idx)
            .and_then(|m| m.slide_tracks.get(slide_idx))
        else {
            return times;
        };
        let Some(curve) = sm.slide.as_deref() else {
            return times;
        };
        let start_idx = curve.points.partition_point(|p| p.time <= from);
        for p in &curve.points[start_idx..] {
            if p.time >= to {
                break;
            }
            times.push(p.time);
        }
        let mut append_join = |t: f64| {
            if t > from && t <= to {
                times.push(t - 1e-9);
                times.push(t);
            }
        };
        let s_idx = sm.segment_starts.partition_point(|&t| t <= from);
        for &t in &sm.segment_starts[s_idx..] {
            if t > to {
                break;
            }
            append_join(t);
        }
        append_join(track.end_time(note.time_sec));
        times.sort_by(|a, b| a.total_cmp(b));
        times.dedup();
        times
    }

    /// 计算 `SV*slide` 开启或假滑条轨时的精确区域擦除箭头数。
    pub fn hidden_arrows(
        &self,
        note: &Note,
        note_idx: usize,
        slide_idx: usize,
        track: &SlideTrack,
        baked: &BakedTrack,
        slide_second: f64,
    ) -> Option<usize> {
        if track.is_fake {
            return Some(0);
        }
        if !self.has_slide_sv(note_idx, slide_idx) {
            return None;
        }
        let trace_start = track.start_time(note.time_sec);
        let trace_end = track.end_time(note.time_sec);
        if slide_second <= trace_start {
            return Some(0);
        }
        match baked {
            BakedTrack::Wifi(_) => {
                const ROWS: [usize; 5] = [1, 2, 5, 7, 11];
                let dur = (trace_end - trace_start).max(EPSILON);
                let frac = ((slide_second - trace_start) / dur).clamp(0.0, 1.0);
                Some(ROWS[((frac * 4.0) as usize).min(4)])
            }
            BakedTrack::Slide {
                segments,
                seg_fracs,
                ..
            } => {
                let dur = (trace_end - trace_start).max(EPSILON);
                let u = ((slide_second - trace_start) / dur).clamp(0.0, 1.0);
                let mut seg_idx = 0usize;
                let mut seg_u = 1.0;
                for (si, &(f0, df)) in seg_fracs.iter().enumerate() {
                    if u <= f0 + df + 1e-9 || si + 1 == seg_fracs.len() {
                        seg_idx = si;
                        seg_u = if df > 1e-9 {
                            ((u - f0) / df).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        break;
                    }
                }
                let raw_seg = track.segments.get(seg_idx)?;
                let start_b = raw_seg.start.as_button()?;
                let end_b = raw_seg.end.as_button()?;
                let cuts = slide_cuts(&raw_seg.shape, start_b, end_b);
                if cuts.is_empty() {
                    return None;
                }
                let crossed = ((seg_u * cuts.len() as f64) as usize).min(cuts.len());
                let mut hidden = if crossed > 0 {
                    cuts[crossed - 1] as usize
                } else {
                    0
                };
                for seg in segments.iter().take(seg_idx) {
                    hidden += seg.total_arrows;
                }
                Some(hidden)
            }
        }
    }

    /// 解析音符 Color/Size/Alpha/Angle 的 Base 与 Live V 动态视觉曲线。
    pub fn visual(
        &self,
        note: &Note,
        note_idx: usize,
        now: f64,
        component: AlphaTarget,
        slide_track: Option<(usize, &SlideTrack)>,
    ) -> AlphaVisual {
        let mut out = AlphaVisual::default();
        let Some(motion) = self.motions.get(note_idx) else {
            return out;
        };
        let nk = if let Some((_, st)) = slide_track {
            note_key_for_slide_track(note, st, component)
        } else {
            note_key(note, component)
        };
        let is_track = matches!(component, AlphaTarget::Slide | AlphaTarget::SlideStar);
        let appearance = if is_track {
            let lead = slide_track
                .and_then(|(si, _)| motion.slide_tracks.get(si))
                .map_or(0.0, |s| s.timing.appear_lead_in_sec);
            note.time_sec - lead
        } else {
            motion.appearance
        };

        let sample = |base: AlphaKind, live: AlphaKind, fallback: AlphaValue| -> AlphaValue {
            let mut e = resolve(&self.events, &self.tracks, nk, live, now, false);
            let animated = base == AlphaKind::Angle
                || (base == AlphaKind::Color && self.animated_color)
                || (base == AlphaKind::Size && self.animated_size)
                || (base == AlphaKind::Alpha && self.animated_alpha);
            if e.is_none() && !animated {
                e = resolve(&self.events, &self.tracks, nk, live, now, true);
            }
            if e.is_none() {
                e = resolve(&self.events, &self.tracks, nk, base, note.time_sec, false);
            }
            if e.is_none() && animated {
                e = resolve(&self.events, &self.tracks, nk, live, now, true);
            }
            if e.is_none() {
                e = resolve(&self.events, &self.tracks, nk, base, note.time_sec, true);
            }
            let Some(ev) = e else {
                return fallback;
            };
            let origin = if ev.kind == live { ev.second } else { appearance };
            let t = curve_progress(&ev.curve, now - origin);
            AlphaValue {
                x: lerp(ev.curve.from.x, ev.curve.to.x, t),
                y: lerp(ev.curve.from.y, ev.curve.to.y, t),
                z: lerp(ev.curve.from.z, ev.curve.to.z, t),
            }
        };

        let size = sample(
            AlphaKind::Size,
            AlphaKind::SizeV,
            AlphaValue {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
        );
        out.size_x = size.x as f32;
        out.size_y = size.y as f32;
        out.opacity = sample(
            AlphaKind::Alpha,
            AlphaKind::AlphaV,
            AlphaValue {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
        )
        .x
        .clamp(0.0, 1.0) as f32;
        out.angle = sample(AlphaKind::Angle, AlphaKind::AngleV, AlphaValue::default()).x as f32;
        let color = sample(
            AlphaKind::Color,
            AlphaKind::ColorV,
            AlphaValue {
                x: -1.0,
                y: -1.0,
                z: -1.0,
            },
        );
        if color.x != -1.0 || color.y != -1.0 || color.z != -1.0 {
            let ch = |c: f64| c.clamp(0.0, 255.0).round() as f32 / 255.0;
            out.color = Some([ch(color.x), ch(color.y), ch(color.z)]);
        }
        out
    }
}

fn uses_slide_scroll(
    events: &[AlphaEvent],
    tracks: &TrackMap,
    stream: i32,
    trace_start: f64,
    trace_end: f64,
) -> bool {
    let Some(changes) = tracks.get(&track_id(stream, AlphaKind::Sv, AlphaTarget::Slide)) else {
        return false;
    };
    let pos = changes.partition_point(|&idx| events[idx].second <= trace_start + EPSILON);
    if pos > 0 && !events[changes[pos - 1]].reset {
        return true;
    }
    for &idx in &changes[pos..] {
        if events[idx].second >= trace_end - EPSILON {
            break;
        }
        if !events[idx].reset {
            return true;
        }
    }
    false
}

fn connected_starts(
    baked: Option<&BakedTrack>,
    trace_start: f64,
    trace_end: f64,
) -> Vec<f64> {
    let Some(BakedTrack::Slide { segments, .. }) = baked else {
        return Vec::new();
    };
    if segments.len() < 2 {
        return Vec::new();
    }
    let mut starts = Vec::with_capacity(segments.len());
    let mut total_len = 0.0;
    for seg in segments {
        if seg.samples.is_empty() {
            return Vec::new();
        }
        starts.push(total_len);
        let mut prev = (seg.samples[0].x as f64, seg.samples[0].y as f64);
        let mut seg_len = 0.0;
        for area in &seg.areas {
            if area.arrows.is_empty() {
                continue;
            }
            let first = area.arrows[0];
            let last = area.arrows[area.arrows.len() - 1];
            let d_first = (first.x as f64 - prev.0).hypot(first.y as f64 - prev.1);
            let d_last = (last.x as f64 - prev.0).hypot(last.y as f64 - prev.1);
            let reverse = d_last < d_first;
            for j in 0..area.arrows.len() {
                let a = area.arrows[if reverse { area.arrows.len() - 1 - j } else { j }];
                let d = (a.x as f64 - prev.0).hypot(a.y as f64 - prev.1);
                seg_len += d;
                prev = (a.x as f64, a.y as f64);
            }
        }
        total_len += seg_len;
        if seg_len < EPSILON {
            return Vec::new();
        }
    }
    let dur = trace_end - trace_start;
    for s in &mut starts {
        *s = trace_start + dur * (*s / total_len);
    }
    starts
}
