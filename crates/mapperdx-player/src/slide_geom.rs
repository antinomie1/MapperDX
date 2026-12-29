//! 街机精确 Slide / Wifi 几何查找库（覆盖 608 种 Slide + 8 种 Wifi）。
//!
//! 通过 8 重旋转对称性，仅嵌入 76.5 KB 的 `assets/slide_geom.bin`（76 个 `lane-1` 规范 Slide + `1w5` Wifi），
//! 运行时 0ms 加载、0.00007px 精度还原全部 608 种 Slide 箭头坐标/角度/分区与星星轨迹。

use std::collections::HashMap;
use std::sync::OnceLock;

use mapperdx_simai::{SlideEndpoint, SlideSegment, SlideShape};

use crate::timing::{rotate_vec_deg, wrapped_lane};

static SLIDE_GEOM_BYTES: &[u8] = include_bytes!("../../../assets/slide_geom.bin");

#[derive(Debug, Clone, Copy)]
pub struct StarSample {
    /// 相对盘面中心的逻辑坐标（540 画布，中心 0,0，Y 向下）
    pub x: f32,
    pub y: f32,
    /// 原始星星角度（绘制时使用 `360.0 - angle`）
    pub angle_deg: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct TrackArrow {
    /// 相对盘面中心的逻辑坐标（540 画布，中心 0,0，Y 向下）
    pub x: f32,
    pub y: f32,
    /// 原始箭头旋转角（绘制时使用 `-rotation_deg`）
    pub rotation_deg: f32,
    /// Wifi 专用纹理序号 `0..=10`（普通 Slide 为 0）
    pub image_index: u8,
}

#[derive(Debug, Clone)]
pub struct TrackArea {
    pub threshold: f32,
    pub arrows: Vec<TrackArrow>,
}

#[derive(Debug, Clone)]
pub struct CanonicalSlide {
    pub end_lane: u8,
    pub critical_proportion: f32,
    pub samples: Vec<StarSample>,
    pub areas: Vec<TrackArea>,
}

#[derive(Debug, Clone)]
pub struct CanonicalWifi {
    pub critical_proportion: f32,
    pub lane_samples: [Vec<StarSample>; 3],
    pub areas: Vec<TrackArea>,
}

pub struct SlideGeomTable {
    pub slides: HashMap<String, CanonicalSlide>,
    pub wifi_1w5: CanonicalWifi,
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn read_u8(&mut self) -> u8 {
        let v = self.data[self.pos];
        self.pos += 1;
        v
    }
    fn read_u16(&mut self) -> u16 {
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        v
    }
    fn read_f32(&mut self) -> f32 {
        let v = f32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        v
    }
    fn read_str(&mut self, len: usize) -> String {
        let s = std::str::from_utf8(&self.data[self.pos..self.pos + len])
            .unwrap_or("")
            .to_owned();
        self.pos += len;
        s
    }
}

pub fn slide_geom_table() -> &'static SlideGeomTable {
    static TABLE: OnceLock<SlideGeomTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut r = BinReader::new(SLIDE_GEOM_BYTES);
        assert_eq!(&r.data[0..4], b"MDSG", "invalid slide_geom.bin magic");
        r.pos = 4;
        let slide_count = r.read_u16() as usize;
        let _ver = r.read_u16();
        let mut slides = HashMap::with_capacity(slide_count);

        for _ in 0..slide_count {
            let klen = r.read_u8() as usize;
            let key = r.read_str(klen);
            let end_lane = r.read_u8();
            let critical_proportion = r.read_f32();
            let sample_count = r.read_u16() as usize;
            let mut samples = Vec::with_capacity(sample_count);
            for _ in 0..sample_count {
                samples.push(StarSample {
                    x: r.read_f32(),
                    y: r.read_f32(),
                    angle_deg: r.read_f32(),
                });
            }
            let area_count = r.read_u8() as usize;
            let mut areas = Vec::with_capacity(area_count);
            for _ in 0..area_count {
                let threshold = r.read_f32();
                let arrow_count = r.read_u16() as usize;
                let mut arrows = Vec::with_capacity(arrow_count);
                for _ in 0..arrow_count {
                    arrows.push(TrackArrow {
                        x: r.read_f32(),
                        y: r.read_f32(),
                        rotation_deg: r.read_f32(),
                        image_index: 0,
                    });
                }
                areas.push(TrackArea { threshold, arrows });
            }
            slides.insert(
                key,
                CanonicalSlide {
                    end_lane,
                    critical_proportion,
                    samples,
                    areas,
                },
            );
        }

        let w_crit = r.read_f32();
        let lane_cnt = r.read_u8() as usize;
        let mut lane_samples_vec: Vec<Vec<StarSample>> = Vec::with_capacity(lane_cnt);
        for _ in 0..lane_cnt {
            let sc = r.read_u16() as usize;
            let mut ls = Vec::with_capacity(sc);
            for _ in 0..sc {
                ls.push(StarSample {
                    x: r.read_f32(),
                    y: r.read_f32(),
                    angle_deg: r.read_f32(),
                });
            }
            lane_samples_vec.push(ls);
        }
        let w_area_cnt = r.read_u8() as usize;
        let mut w_areas = Vec::with_capacity(w_area_cnt);
        for _ in 0..w_area_cnt {
            let threshold = r.read_f32();
            let ac = r.read_u16() as usize;
            let mut arrows = Vec::with_capacity(ac);
            for _ in 0..ac {
                arrows.push(TrackArrow {
                    x: r.read_f32(),
                    y: r.read_f32(),
                    rotation_deg: r.read_f32(),
                    image_index: r.read_u8(),
                });
            }
            w_areas.push(TrackArea { threshold, arrows });
        }

        let l0 = lane_samples_vec.first().cloned().unwrap_or_default();
        let l1 = lane_samples_vec.get(1).cloned().unwrap_or_default();
        let l2 = lane_samples_vec.get(2).cloned().unwrap_or_default();

        SlideGeomTable {
            slides,
            wifi_1w5: CanonicalWifi {
                critical_proportion: w_crit,
                lane_samples: [l0, l1, l2],
                areas: w_areas,
            },
        }
    })
}

/// 烘焙后的单段 Slide 轨道几何（已旋转到实际起止键位）。
#[derive(Debug, Clone)]
pub struct BakedSlideSegment {
    pub samples: Vec<StarSample>,
    pub areas: Vec<TrackArea>,
    pub total_arrows: usize,
    pub end_lane: u8,
    pub judge_kind: SlideJudgeKind,
    pub native_track_len: f64,
}

/// 烘焙后的 Wifi 轨道几何（已旋转到实际起始键位）。
#[derive(Debug, Clone)]
pub struct BakedWifi {
    pub lane_samples: [Vec<StarSample>; 3],
    pub areas: Vec<TrackArea>,
    pub total_arrows: usize,
    pub end_lane: u8,
    pub native_track_len: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlideJudgeKind {
    Straight,
    CircleCcw,
    CircleCw,
    Wifi,
}

/// 判断给定 `(start_lane, shape, end_lane)` 在街机上的 Slide-OK 判定贴图类型（直/逆时针弧/顺时针弧/Wifi）。
pub fn classify_slide_judge_kind(start_lane: u8, shape: &SlideShape, end_lane: u8) -> SlideJudgeKind {
    let s = wrapped_lane(start_lane as i32);
    let e = wrapped_lane(end_lane as i32);
    match shape {
        SlideShape::Wifi => SlideJudgeKind::Wifi,
        SlideShape::ArcLeft => {
            if matches!(s, 1 | 2 | 7 | 8) {
                SlideJudgeKind::CircleCcw
            } else {
                SlideJudgeKind::CircleCw
            }
        }
        SlideShape::ArcRight => {
            if matches!(s, 1 | 2 | 7 | 8) {
                SlideJudgeKind::CircleCw
            } else {
                SlideJudgeKind::CircleCcw
            }
        }
        SlideShape::ShortArc => {
            let cw_steps = ((e as i32 - s as i32).rem_euclid(8)) as u8;
            if cw_steps <= 4 {
                SlideJudgeKind::CircleCw
            } else {
                SlideJudgeKind::CircleCcw
            }
        }
        SlideShape::SlideCode { code } => {
            // 末段以 P9K / Q9K 沿外圈收尾时使用圆形判定贴图
            if let Some(before_k) = code.strip_suffix('K')
                && before_k.ends_with('9')
            {
                let prefix = before_k.trim_end_matches(|c: char| c.is_ascii_digit());
                if prefix.ends_with('P') {
                    return SlideJudgeKind::CircleCcw;
                }
                if prefix.ends_with('Q') {
                    return SlideJudgeKind::CircleCw;
                }
            }
            SlideJudgeKind::Straight
        }
        _ => SlideJudgeKind::Straight,
    }
}

/// 把任意标准 `SlideSegment` 烘焙成精确街机坐标与旋转角（优先命中 `slide_geom.bin`，非常规回退解析采样）。
pub fn bake_slide_segment(seg: &SlideSegment) -> BakedSlideSegment {
    if let (Some(s_raw), Some(e_raw)) = (seg.start.as_button(), seg.end.as_button()) {
        let s = wrapped_lane(s_raw as i32);
        let e = wrapped_lane(e_raw as i32);
        let step = (s - 1) as i32;
        let rot_deg = 45.0 * step as f32;
        let canon_end = wrapped_lane(e as i32 - step);

        let canon_key = match &seg.shape {
            SlideShape::Straight => Some(format!("1-{canon_end}")),
            SlideShape::ShortArc => Some(format!("1^{canon_end}")),
            SlideShape::ArcLeft => {
                // 1,2,7,8: '<' 是 CCW -> 规范键 1<
                // 3,4,5,6: '<' 是 CW  -> 规范键 1>
                if matches!(s, 1 | 2 | 7 | 8) {
                    Some(format!("1<{canon_end}"))
                } else {
                    Some(format!("1>{canon_end}"))
                }
            }
            SlideShape::ArcRight => {
                if matches!(s, 1 | 2 | 7 | 8) {
                    Some(format!("1>{canon_end}"))
                } else {
                    Some(format!("1<{canon_end}"))
                }
            }
            SlideShape::CenterV => Some(format!("1v{canon_end}")),
            SlideShape::LoopP => Some(format!("1p{canon_end}")),
            SlideShape::LoopQ => Some(format!("1q{canon_end}")),
            SlideShape::BigLoopP => Some(format!("1pp{canon_end}")),
            SlideShape::BigLoopQ => Some(format!("1qq{canon_end}")),
            SlideShape::ThunderS => Some(format!("1s{canon_end}")),
            SlideShape::ThunderZ => Some(format!("1z{canon_end}")),
            SlideShape::GrandV { mid } => {
                if let Some(mid_lane) = mid.as_button() {
                    let cm = wrapped_lane(mid_lane as i32 - step);
                    Some(format!("1V{cm}{canon_end}"))
                } else {
                    None
                }
            }
            _ => None,
        };

        let table = slide_geom_table();
        if let Some(key) = canon_key
            && let Some(canon) = table.slides.get(&key)
        {
            let samples: Vec<StarSample> = canon
                .samples
                .iter()
                .map(|p| {
                    let (rx, ry) = rotate_vec_deg(p.x, p.y, rot_deg);
                    StarSample {
                        x: rx,
                        y: ry,
                        angle_deg: p.angle_deg - rot_deg,
                    }
                })
                .collect();
            let mut total_arrows = 0usize;
            let areas: Vec<TrackArea> = canon
                .areas
                .iter()
                .map(|a| {
                    total_arrows += a.arrows.len();
                    TrackArea {
                        threshold: a.threshold,
                        arrows: a
                            .arrows
                            .iter()
                            .map(|ar| {
                                let (rx, ry) = rotate_vec_deg(ar.x, ar.y, rot_deg);
                                TrackArrow {
                                    x: rx,
                                    y: ry,
                                    rotation_deg: ar.rotation_deg - rot_deg,
                                    image_index: 0,
                                }
                            })
                            .collect(),
                    }
                })
                .collect();

            return BakedSlideSegment {
                samples,
                areas,
                total_arrows,
                end_lane: e,
                judge_kind: classify_slide_judge_kind(s, &seg.shape, e),
                native_track_len: (total_arrows + 1) as f64,
            };
        }
    }

    // 非常规/Alpha 端点回退解析采样（保证任意 Slide / TouchSlide / DButton 均能平滑渲染）
    bake_fallback_segment(seg)
}

/// 烘焙 Wifi（100% 精确旋转 `1w5`，并支持 Alpha D 区起终点偏移）。
pub fn bake_wifi(start_lane: u8) -> BakedWifi {
    bake_wifi_ex(start_lane, false, false)
}

/// 烘焙支持 D 区起终点旋转偏移的 Wifi 轨道。
pub fn bake_wifi_ex(start_lane: u8, start_d_zone: bool, end_d_zone: bool) -> BakedWifi {
    let s = wrapped_lane(start_lane as i32);
    let step = (s - 1) as i32;
    let base_rot = 45.0 * step as f32;
    let start_turn = if start_d_zone { -22.5_f32 } else { 0.0 };
    let end_turn = if end_d_zone { -22.5_f32 } else { 0.0 };
    let end_lane = wrapped_lane(s as i32 + 4);
    let w = &slide_geom_table().wifi_1w5;

    let rot_samples = |src: &[StarSample]| -> Vec<StarSample> {
        if src.len() < 2 {
            return Vec::new();
        }
        let first = src[0];
        let last = src[src.len() - 1];
        let (sx, sy) = rotate_vec_deg(first.x, first.y, base_rot + start_turn);
        let (ex, ey) = rotate_vec_deg(last.x, last.y, base_rot + end_turn);
        let n = (src.len() - 1) as f32;
        src.iter()
            .enumerate()
            .map(|(i, p)| {
                let t = i as f32 / n;
                StarSample {
                    x: sx + (ex - sx) * t,
                    y: sy + (ey - sy) * t,
                    angle_deg: p.angle_deg - (base_rot + start_turn),
                }
            })
            .collect()
    };

    let lane_samples = [
        rot_samples(&w.lane_samples[0]),
        rot_samples(&w.lane_samples[1]),
        rot_samples(&w.lane_samples[2]),
    ];

    let mut total_arrows = 0usize;
    let areas: Vec<TrackArea> = w
        .areas
        .iter()
        .map(|a| {
            total_arrows += a.arrows.len();
            TrackArea {
                threshold: a.threshold,
                arrows: a
                    .arrows
                    .iter()
                    .map(|ar| {
                        let (rx, ry) = rotate_vec_deg(ar.x, ar.y, base_rot + start_turn);
                        TrackArrow {
                            x: rx,
                            y: ry,
                            rotation_deg: ar.rotation_deg - (base_rot + start_turn),
                            image_index: ar.image_index,
                        }
                    })
                    .collect(),
            }
        })
        .collect();

    BakedWifi {
        lane_samples,
        areas,
        total_arrows,
        end_lane,
        native_track_len: 20.0,
    }
}

// ============================================================================
// Alpha 扩展路径解析几何求解器（世界坐标 Y-up，判定圈半径 4.8，映射到 540 逻辑画布 ×50）
// ============================================================================

const WORLD_JUDGE_RADIUS: f64 = 4.8;
const WORLD_TO_LOGICAL: f64 = 50.0;
const CODE_STEP: f64 = 0.055;

#[derive(Debug, Clone, Copy)]
struct WPt {
    x: f64,
    y: f64,
}

impl WPt {
    const ZERO: Self = Self { x: 0.0, y: 0.0 };
    fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }
    fn scale(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s)
    }
    fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    fn angle(self) -> f64 {
        self.y.atan2(self.x)
    }
    fn polar(r: f64, rad: f64) -> Self {
        Self::new(r * rad.cos(), r * rad.sin())
    }
    fn rotate(self, rad: f64) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(c * self.x - s * self.y, s * self.x + c * self.y)
    }
}

#[derive(Debug, Clone, Copy)]
struct WCircle {
    center: WPt,
    radius: f64,
}

impl WCircle {
    fn at(self, rad: f64) -> WPt {
        self.center.add(WPt::polar(self.radius, rad))
    }
}

struct WPath {
    pts: Vec<WPt>,
    dists: Vec<f64>,
    len: f64,
}

impl WPath {
    fn new() -> Self {
        Self {
            pts: Vec::new(),
            dists: Vec::new(),
            len: 0.0,
        }
    }

    fn push(&mut self, p: WPt) {
        if let Some(&last) = self.pts.last() {
            let d = p.sub(last).len();
            if d < 1e-7 {
                return;
            }
            self.len += d;
        }
        self.pts.push(p);
        self.dists.push(self.len);
    }

    fn sample(&self, frac: f64) -> (WPt, f64) {
        if self.pts.len() < 2 || self.len <= 1e-7 {
            let p = self.pts.first().copied().unwrap_or(WPt::ZERO);
            return (p, 0.0);
        }
        let target = frac.clamp(0.0, 1.0) * self.len;
        let idx = self.dists.partition_point(|&d| d < target);
        let hi = idx.clamp(1, self.pts.len() - 1);
        let lo = hi - 1;
        let delta = self.pts[hi].sub(self.pts[lo]);
        let seg = (self.dists[hi] - self.dists[lo]).max(1e-9);
        let t = ((target - self.dists[lo]) / seg).clamp(0.0, 1.0);
        let pos = self.pts[lo].add(delta.scale(t));
        // 世界坐标 Y-up 切向角 -> 逻辑画布 Y-down 顺时针角
        let logical_dx = delta.x;
        let logical_dy = -delta.y;
        let cw_deg = logical_dy.atan2(logical_dx).to_degrees();
        (pos, cw_deg)
    }
}

fn world_lane_angle(lane: u8, shifted: bool) -> f64 {
    let base = if shifted { 135.0 } else { 112.5 };
    (base - 45.0 * wrapped_lane(lane as i32) as f64).to_radians()
}

fn world_endpoint(ep: SlideEndpoint) -> WPt {
    match ep {
        SlideEndpoint::Button(b) => WPt::polar(WORLD_JUDGE_RADIUS, world_lane_angle(b, false)),
        SlideEndpoint::DButton(b) => WPt::polar(WORLD_JUDGE_RADIUS, world_lane_angle(b, true)),
        SlideEndpoint::Touch(pad) => match pad.ring.to_ascii_uppercase() {
            'C' => WPt::ZERO,
            'A' => WPt::polar(4.1, world_lane_angle(pad.index, false)),
            'B' => WPt::polar(2.3, world_lane_angle(pad.index, false)),
            'D' => WPt::polar(4.1, world_lane_angle(pad.index, true)),
            'E' => WPt::polar(3.0, world_lane_angle(pad.index, true)),
            _ => WPt::ZERO,
        },
    }
}

fn world_sweep(from: f64, to: f64, dir: f64, full: bool) -> f64 {
    let tau = std::f64::consts::TAU;
    let mut delta = ((to - from) * dir).rem_euclid(tau);
    if delta < 1e-6 || tau - delta < 1e-6 {
        delta = if full { tau } else { 0.0 };
    }
    delta * dir
}

fn world_orbit(index: u8) -> WCircle {
    let pi = std::f64::consts::PI;
    if index == 0 {
        return WCircle {
            center: WPt::ZERO,
            radius: WORLD_JUDGE_RADIUS * (3.0 * pi / 8.0).cos(),
        };
    }
    if index == 9 {
        return WCircle {
            center: WPt::ZERO,
            radius: WORLD_JUDGE_RADIUS,
        };
    }
    let r = WORLD_JUDGE_RADIUS * (pi / 8.0).cos() * 0.5;
    WCircle {
        center: WPt::polar(r, world_lane_angle(index, true)),
        radius: r,
    }
}

fn world_tangent_angle(pt: WPt, circle: WCircle, sign: f64) -> Option<f64> {
    let v = pt.sub(circle.center);
    let dist = v.len();
    if dist < circle.radius - 1e-6 {
        return None;
    }
    let mut out = v.angle();
    if dist > circle.radius + 1e-6 {
        out += sign * (circle.radius / dist).clamp(-1.0, 1.0).acos();
    }
    Some(out)
}

fn append_world_arc(path: &mut WPath, circle: WCircle, from: f64, delta: f64, spacing: f64) {
    let count = ((circle.radius * delta.abs() / spacing).ceil() as usize).max(1);
    for i in 1..=count {
        path.push(circle.at(from + delta * (i as f64) / (count as f64)));
    }
}

fn append_world_orbit(
    path: &mut WPath,
    circle: WCircle,
    from: f64,
    to: f64,
    dir: f64,
    full: bool,
) {
    append_world_arc(path, circle, from, world_sweep(from, to, dir, full), CODE_STEP);
}

fn join_outer_orbit(path: &mut WPath, current: u8, next: u8, entry: f64, dir: f64) -> f64 {
    let pi = std::f64::consts::PI;
    let sector = pi * 0.25;
    let b = (pi / 8.0).cos() * 0.5;
    let a = 1.0 - b;
    let c = sector.cos();
    let s = (a * a + b * b - 2.0 * a * b * c) / (2.0 * a - 2.0 * b * c);
    let transfer = ((s * s + b * b - (a - s) * (a - s)) / (2.0 * b * s))
        .clamp(-1.0, 1.0)
        .acos();
    let axis = world_lane_angle(if current == 9 { next } else { current }, true);
    let sign = if current == 9 { -dir } else { dir };
    let inner_ang = axis - sign * transfer;
    let outer_ang = axis + sign * sector;
    let connector = WCircle {
        center: WPt::polar(WORLD_JUDGE_RADIUS * (a - s), outer_ang),
        radius: WORLD_JUDGE_RADIUS * (b + s),
    };
    if current == 9 {
        append_world_orbit(path, world_orbit(current), entry, outer_ang, dir, true);
        append_world_orbit(path, connector, outer_ang, inner_ang, dir, false);
        inner_ang
    } else {
        append_world_orbit(path, world_orbit(current), entry, inner_ang, dir, false);
        append_world_orbit(path, connector, inner_ang, outer_ang, dir, false);
        outer_ang
    }
}

fn join_world_orbits(path: &mut WPath, current: u8, next: u8, entry: f64, dir: f64) -> f64 {
    let first = world_orbit(current);
    if current == next {
        append_world_arc(path, first, entry, std::f64::consts::TAU * dir, CODE_STEP);
        return entry;
    }
    if current == 9 || next == 9 {
        return join_outer_orbit(path, current, next, entry, dir);
    }
    let second = world_orbit(next);
    let delta = second.center.sub(first.center);
    let ratio = ((first.radius - second.radius) / delta.len().max(1e-9)).clamp(-1.0, 1.0);
    let tangent = delta.angle() - dir * ratio.acos();
    append_world_orbit(path, first, entry, tangent, dir, false);
    path.push(second.at(tangent));
    tangent
}

fn append_slidecode_world(path: &mut WPath, code: &str, end_pt: WPt) {
    let bytes = code.as_bytes();
    let mut instrs: Vec<(u8, u8)> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'K' {
            break;
        }
        if ch == b'C' {
            instrs.push((b'C', 0));
            i += 1;
            continue;
        }
        if matches!(ch, b'A' | b'B' | b'P' | b'Q') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                instrs.push((ch, bytes[i] - b'0'));
                i += 1;
            }
            continue;
        }
        i += 1;
    }

    let pi = std::f64::consts::PI;
    let mut current: Option<u8> = None;
    let mut dir = 1.0_f64;
    let mut entry = 0.0_f64;

    for idx in 0..=instrs.len() {
        let is_end = idx == instrs.len();
        let (cmd, arg) = if is_end { (b'K', 0) } else { instrs[idx] };
        if cmd == b'P' || cmd == b'Q' {
            dir = if cmd == b'P' { 1.0 } else { -1.0 };
            if let Some(cur_orb) = current {
                entry = join_world_orbits(path, cur_orb, arg, entry, dir);
            } else {
                let circle = world_orbit(arg);
                let last = path.pts.last().copied().unwrap_or(WPt::ZERO);
                if let Some(ent) = world_tangent_angle(last, circle, dir) {
                    entry = ent;
                    path.push(circle.at(entry));
                } else {
                    continue;
                }
            }
            current = Some(arg);
            continue;
        }

        let node = if is_end {
            end_pt
        } else if cmd == b'A' {
            WPt::polar(WORLD_JUDGE_RADIUS, world_lane_angle(arg, false))
        } else if cmd == b'B' {
            WPt::polar(
                WORLD_JUDGE_RADIUS * (3.0 * pi / 8.0).cos() / (pi / 8.0).cos(),
                world_lane_angle(arg, false),
            )
        } else {
            WPt::ZERO
        };

        if let Some(cur_orb) = current {
            let circle = world_orbit(cur_orb);
            if let Some(exit) = world_tangent_angle(node, circle, -dir) {
                append_world_orbit(path, circle, entry, exit, dir, false);
            }
            current = None;
        }
        path.push(node);
    }
}

const CENTER_ARCS: [(f64, f64); 8] = [
    (1.838071, 234.899),
    (1.835047, 176.608),
    (1.839500, 117.343),
    (1.833354, 88.723),
    (1.840490, 44.323),
    (1.835815, 367.726),
    (1.838364, 308.570),
    (1.841620, 278.842),
];
const SIDE_ARCS: [(f64, f64, f64, f64); 8] = [
    (2.198681, -0.037657, 2.232679, 217.610),
    (2.195864, -0.036920, 2.235783, 193.597),
    (2.172137, -0.046464, 2.212219, 109.608),
    (2.207704, -0.046003, 2.229669, 399.017),
    (2.196000, -0.037147, 2.237107, 350.515),
    (2.194730, -0.031351, 2.231205, 326.508),
    (2.191934, -0.024720, 2.233136, 289.912),
    (2.189307, -0.037509, 2.227629, 266.743),
];

fn append_detour_world(path: &mut WPath, seg: &SlideSegment) {
    let pi = std::f64::consts::PI;
    let sector = pi * 0.25;
    let start = world_endpoint(seg.start);
    let end = world_endpoint(seg.end);
    let (mirrored, reverse, center_arc, orbit_opt) = match seg.shape {
        SlideShape::LoopP => (false, false, true, None),
        SlideShape::LoopQ => (true, false, true, None),
        SlideShape::BigLoopP => (false, false, false, None),
        SlideShape::BigLoopQ => (true, false, false, None),
        SlideShape::RevLoopP => (false, true, false, None),
        SlideShape::RevLoopQ => (true, true, false, None),
        SlideShape::OrbitP { orbit } => (false, false, false, Some(orbit)),
        SlideShape::OrbitQ { orbit } => (true, false, false, Some(orbit)),
        _ => (false, false, true, None),
    };
    let dir = if mirrored != reverse { -1.0 } else { 1.0 };
    let mut a = wrapped_lane(if reverse {
        seg.end.lane_or_zero()
    } else {
        seg.start.lane_or_zero()
    } as i32) as i32;
    let mut b = wrapped_lane(if reverse {
        seg.start.lane_or_zero()
    } else {
        seg.end.lane_or_zero()
    } as i32) as i32;

    let (circle, orig_sweep) = if matches!(orbit_opt, Some(0 | 9)) {
        (world_orbit(orbit_opt.unwrap()), 0.0)
    } else {
        if let Some(orb) = orbit_opt
            && orb > 0
        {
            a = if mirrored {
                (orb as i32) % 8 + 1
            } else {
                (orb as i32 + 5) % 8 + 1
            };
            b = (a + 3) % 8 + 1;
        }
        let rel = (if mirrored { a - b } else { b - a }).rem_euclid(8) as usize;
        let (mut center, radius, sweep_deg) = if center_arc {
            let (r, sw) = CENTER_ARCS[rel];
            (WPt::ZERO, r, sw)
        } else {
            let (cx, cy, r, sw) = SIDE_ARCS[rel];
            (WPt::new(cx, cy), r, sw)
        };
        if mirrored {
            center.x = -center.x;
        }
        let rot = -sector * (if mirrored { a } else { a - 1 }) as f64;
        (
            WCircle {
                center: center.rotate(rot),
                radius,
            },
            sweep_deg.to_radians(),
        )
    };

    let (Some(entry), Some(exit)) = (
        world_tangent_angle(start, circle, dir),
        world_tangent_angle(end, circle, -dir),
    ) else {
        path.push(end);
        return;
    };
    let mut delta = world_sweep(entry, exit, dir, false);
    while delta.abs() + pi < orig_sweep {
        delta += dir * std::f64::consts::TAU;
    }
    path.push(circle.at(entry));
    append_world_arc(
        path,
        circle,
        entry,
        delta,
        if orig_sweep > 0.0 { 0.08 } else { CODE_STEP },
    );
    path.push(end);
}

fn append_spiral_world(path: &mut WPath, seg: &SlideSegment) {
    let from = world_endpoint(seg.start);
    let to = world_endpoint(seg.end);
    let (is_short, is_right, loops) = match seg.shape {
        SlideShape::ShortArc => (true, false, 1usize),
        SlideShape::ArcLeft => (false, false, 1usize),
        SlideShape::ArcRight => (false, true, 1usize),
        SlideShape::SpiralLeft { loops } => (false, false, (loops as usize).max(1)),
        SlideShape::SpiralRight { loops } => (false, true, (loops as usize).max(1)),
        _ => (false, false, 1usize),
    };
    let start_is_c = matches!(seg.start, SlideEndpoint::Touch(p) if p.ring.eq_ignore_ascii_case(&'C'));
    let end_is_c = matches!(seg.end, SlideEndpoint::Touch(p) if p.ring.eq_ignore_ascii_case(&'C'));
    if loops == 1 && (start_is_c || end_is_c) {
        let chord = to.sub(from);
        let perp = WPt::new(-chord.y, chord.x).scale(if is_right { 0.35 } else { -0.35 });
        let ctrl = to.add(from).scale(0.5).add(perp);
        for i in 1..=128 {
            let t = i as f64 / 128.0;
            let mt = 1.0 - t;
            let p = from
                .scale(mt * mt)
                .add(ctrl.scale(2.0 * t * mt))
                .add(to.scale(t * t));
            path.push(p);
        }
        return;
    }

    let start_ang = from.angle();
    let lane = wrapped_lane(seg.start.lane_or_zero() as i32);
    let lower = (3..=6).contains(&lane);
    let dir = if is_right == lower { 1.0 } else { -1.0 };
    let mut delta = if is_short {
        let mut d = world_sweep(start_ang, to.angle(), 1.0, false);
        if d > std::f64::consts::PI + 1e-8 {
            d -= std::f64::consts::TAU;
        }
        d
    } else {
        world_sweep(start_ang, to.angle(), dir, true)
    };
    delta += ((loops - 1) as f64) * dir * std::f64::consts::TAU;
    let r0 = from.len();
    let r1 = to.len();
    let steps_per_lap = 96usize;
    let total_steps = loops * steps_per_lap;
    for i in 1..=total_steps {
        let t = i as f64 / total_steps as f64;
        path.push(WPt::polar(r0 + (r1 - r0) * t, start_ang + delta * t));
    }
}

fn append_lightning_world(path: &mut WPath, seg: &SlideSegment) {
    let mirror = matches!(seg.shape, SlideShape::ThunderZ);
    let lane = wrapped_lane(seg.start.lane_or_zero() as i32) as i32;
    let sector = std::f64::consts::PI * 0.25;
    let rot = -sector * (if mirror { lane } else { lane - 1 }) as f64;
    for mut corner in [WPt::new(-1.642, 0.955), WPt::new(1.66, -0.933)] {
        if mirror {
            corner.x = -corner.x;
        }
        path.push(corner.rotate(rot));
    }
    path.push(world_endpoint(seg.end));
}

fn bake_fallback_segment(seg: &SlideSegment) -> BakedSlideSegment {
    let mut wpath = WPath::new();
    wpath.push(world_endpoint(seg.start));
    let end_pt = world_endpoint(seg.end);

    match &seg.shape {
        SlideShape::Straight | SlideShape::Wifi => {
            wpath.push(end_pt);
        }
        SlideShape::CenterV => {
            wpath.push(WPt::ZERO);
            wpath.push(end_pt);
        }
        SlideShape::GrandV { mid } => {
            wpath.push(world_endpoint(*mid));
            wpath.push(end_pt);
        }
        SlideShape::ThunderS | SlideShape::ThunderZ => {
            append_lightning_world(&mut wpath, seg);
        }
        SlideShape::ShortArc
        | SlideShape::ArcLeft
        | SlideShape::ArcRight
        | SlideShape::SpiralLeft { .. }
        | SlideShape::SpiralRight { .. } => {
            append_spiral_world(&mut wpath, seg);
        }
        SlideShape::LoopP
        | SlideShape::LoopQ
        | SlideShape::BigLoopP
        | SlideShape::BigLoopQ
        | SlideShape::RevLoopP
        | SlideShape::RevLoopQ
        | SlideShape::OrbitP { .. }
        | SlideShape::OrbitQ { .. } => {
            append_detour_world(&mut wpath, seg);
        }
        SlideShape::SlideCode { code } => {
            append_slidecode_world(&mut wpath, code, end_pt);
        }
    }

    let end_lane = match seg.end {
        SlideEndpoint::Button(b) | SlideEndpoint::DButton(b) => wrapped_lane(b as i32),
        SlideEndpoint::Touch(p) => {
            if p.ring.eq_ignore_ascii_case(&'C') {
                1
            } else {
                wrapped_lane(p.index as i32)
            }
        }
    };

    let sample_count = ((wpath.len * 18.0).ceil() as usize).clamp(32, 320);
    let mut samples = Vec::with_capacity(sample_count + 1);
    for i in 0..=sample_count {
        let frac = i as f64 / sample_count as f64;
        let (pt, cw_deg) = wpath.sample(frac);
        let star_cw = cw_deg + 90.0;
        samples.push(StarSample {
            x: (pt.x * WORLD_TO_LOGICAL) as f32,
            y: (-pt.y * WORLD_TO_LOGICAL) as f32,
            angle_deg: (360.0 - star_cw) as f32,
        });
    }

    // 按约 0.42 世界单位（21 逻辑像素）均匀布置滑条箭头，起止内缩 0.50 世界单位
    let total_world = wpath.len.max(0.05);
    let margin = 0.50_f64.min(total_world * 0.18);
    let usable = (total_world - 2.0 * margin).max(0.02);
    let arrow_count = ((usable / 0.42).round() as usize).clamp(2, 96);
    let mut arrows = Vec::with_capacity(arrow_count);
    for i in 0..arrow_count {
        let f = if arrow_count <= 1 {
            0.5
        } else {
            i as f64 / (arrow_count - 1) as f64
        };
        let frac = (margin + f * usable) / total_world;
        let (pt, cw_deg) = wpath.sample(frac);
        arrows.push(TrackArrow {
            x: (pt.x * WORLD_TO_LOGICAL) as f32,
            y: (-pt.y * WORLD_TO_LOGICAL) as f32,
            rotation_deg: -cw_deg as f32,
            image_index: 0,
        });
    }

    let total_arrows = arrows.len();
    let judge_kind = classify_slide_judge_kind(seg.start.lane_or_zero(), &seg.shape, end_lane);
    BakedSlideSegment {
        samples,
        areas: vec![TrackArea {
            threshold: 0.0,
            arrows,
        }],
        total_arrows,
        end_lane,
        judge_kind,
        native_track_len: (total_arrows + 1) as f64,
    }
}

/// 沿 `samples` 线性插值位置与最短角路径。
pub fn sample_star_along(samples: &[StarSample], proportion: f32) -> StarSample {
    if samples.is_empty() {
        return StarSample {
            x: 0.0,
            y: 0.0,
            angle_deg: 0.0,
        };
    }
    if samples.len() == 1 || proportion <= 0.0 {
        return samples[0];
    }
    if proportion >= 1.0 {
        return samples[samples.len() - 1];
    }
    let scaled = proportion.clamp(0.0, 1.0) * (samples.len() - 1) as f32;
    let i0 = scaled.floor() as usize;
    let i1 = (i0 + 1).min(samples.len() - 1);
    let t = scaled - i0 as f32;
    let a0 = samples[i0].angle_deg;
    let a1 = samples[i1].angle_deg;
    let delta = ((a1 - a0 + 540.0).rem_euclid(360.0)) - 180.0;
    StarSample {
        x: samples[i0].x + (samples[i1].x - samples[i0].x) * t,
        y: samples[i0].y + (samples[i1].y - samples[i0].y) * t,
        angle_deg: a0 + delta * t,
    }
}
