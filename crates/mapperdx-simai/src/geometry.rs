//! maimaiDX 圆形盘面几何、33 触控分区与全形态 Slide 轨迹求解。
//!
//! 统一使用归一化坐标系：圆心 `(0, 0)`，判定圈半径 `1.0`，屏幕坐标系（X 向右，Y 向下）。
//! 1 号键位于 1:30 方向（`-67.5°`），顺时针每键步进 `45°`；
//! D1/E1 位于 12:00 方向（`-90°`），顺时针步进 `45°`。

use std::f64::consts::{PI, TAU};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::model::{SlideEndpoint, SlideSegment, SlideShape, SlideTrack};

/// 二维平面点/向量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn from_polar(radius: f64, angle_rad: f64) -> Self {
        Self {
            x: radius * angle_rad.cos(),
            y: radius * angle_rad.sin(),
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }

    pub fn scale(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s)
    }

    pub fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y
    }

    pub fn len_sq(self) -> f64 {
        self.x * self.x + self.y * self.y
    }

    pub fn len(self) -> f64 {
        self.len_sq().sqrt()
    }

    pub fn dist(self, rhs: Self) -> f64 {
        self.sub(rhs).len()
    }

    pub fn normalized(self) -> Self {
        let l = self.len();
        if l > 1e-9 {
            self.scale(1.0 / l)
        } else {
            Self::new(1.0, 0.0)
        }
    }

    pub fn lerp(self, rhs: Self, t: f64) -> Self {
        Self::new(self.x + (rhs.x - self.x) * t, self.y + (rhs.y - self.y) * t)
    }

    pub fn angle(self) -> f64 {
        self.y.atan2(self.x)
    }
}

/// 触控区环带分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PadRing {
    A,
    B,
    C,
    D,
    E,
}

/// maimaiDX 33 个标准触控区标识（A1-8, B1-8, C, D1-8, E1-8）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PadId {
    /// 环带字符：'A' | 'B' | 'C' | 'D' | 'E'
    pub ring: char,
    /// 方位编号：C 为 0，其余为 1..=8
    pub index: u8,
}

impl PadId {
    pub const C: Self = Self { ring: 'C', index: 0 };

    pub fn new(ring: char, index: u8) -> Option<Self> {
        let r = ring.to_ascii_uppercase();
        match r {
            'C' => Some(Self::C),
            'A' | 'B' | 'D' | 'E' if (1..=8).contains(&index) => Some(Self { ring: r, index }),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim();
        let mut chars = t.chars();
        let ring = chars.next()?.to_ascii_uppercase();
        if ring == 'C' {
            let rest = chars.as_str();
            if rest.is_empty() || rest == "1" || rest == "2" {
                return Some(Self::C);
            }
            return None;
        }
        let idx = chars.as_str().parse::<u8>().ok()?;
        Self::new(ring, idx)
    }

    /// 枚举全部 33 个触控区。
    pub fn all() -> [PadId; 33] {
        let mut out = [PadId::C; 33];
        let mut k = 0;
        for ring in ['A', 'B', 'D', 'E'] {
            for idx in 1..=8 {
                out[k] = PadId { ring, index: idx };
                k += 1;
            }
        }
        out[32] = PadId::C;
        out
    }

    /// 映射到 0..33 的紧凑数组下标，便于热路径零哈希查找。
    pub fn dense_index(self) -> usize {
        match self.ring {
            'A' => (self.index as usize).saturating_sub(1),
            'B' => 8 + (self.index as usize).saturating_sub(1),
            'D' => 16 + (self.index as usize).saturating_sub(1),
            'E' => 24 + (self.index as usize).saturating_sub(1),
            'C' => 32,
            _ => 32,
        }
    }

    pub fn from_dense_index(idx: usize) -> Option<Self> {
        match idx {
            0..=7 => Some(Self {
                ring: 'A',
                index: (idx + 1) as u8,
            }),
            8..=15 => Some(Self {
                ring: 'B',
                index: (idx - 7) as u8,
            }),
            16..=23 => Some(Self {
                ring: 'D',
                index: (idx - 15) as u8,
            }),
            24..=31 => Some(Self {
                ring: 'E',
                index: (idx - 23) as u8,
            }),
            32 => Some(Self::C),
            _ => None,
        }
    }

    pub fn ring_kind(self) -> PadRing {
        match self.ring {
            'A' => PadRing::A,
            'B' => PadRing::B,
            'D' => PadRing::D,
            'E' => PadRing::E,
            _ => PadRing::C,
        }
    }
}

impl fmt::Display for PadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ring == 'C' {
            write!(f, "C")
        } else {
            write!(f, "{}{}", self.ring, self.index)
        }
    }
}

/// 将任意键号循环归约到 1..=8。
#[inline]
pub fn wrap_lane(lane: i32) -> u8 {
    (((lane - 1).rem_euclid(8)) + 1) as u8
}

/// 外圈 1..=8 号键的弧度角（Y 向下，0 在正右，1 号键在 `-67.5°`）。
#[inline]
pub fn button_angle_rad(lane: u8) -> f64 {
    let idx = wrap_lane(lane as i32) - 1;
    (-67.5 + (idx as f64) * 45.0).to_radians()
}

/// D/E 区 1..=8 方位弧度角（D1/E1 在 `-90°` 正上方）。
#[inline]
pub fn de_angle_rad(index: u8) -> f64 {
    let idx = wrap_lane(index as i32) - 1;
    (-90.0 + (idx as f64) * 45.0).to_radians()
}

/// 外圈 1..=8 号键位于判定圈（半径 1.0）上的坐标。
#[inline]
pub fn button_pos(lane: u8) -> Vec2 {
    Vec2::from_polar(1.0, button_angle_rad(lane))
}

/// D 区外键位于判定圈（半径 1.0）上的坐标。
#[inline]
pub fn d_button_pos(lane: u8) -> Vec2 {
    Vec2::from_polar(1.0, de_angle_rad(lane))
}

/// 触控区中心坐标（归一化判定圈半径 1.0 坐标系）。
pub fn pad_center(pad: PadId) -> Vec2 {
    match pad.ring {
        'C' => Vec2::ZERO,
        'A' => Vec2::from_polar(4.1 / 4.8, button_angle_rad(pad.index)),
        'B' => Vec2::from_polar(2.25 / 4.8, button_angle_rad(pad.index)),
        'D' => Vec2::from_polar(4.2 / 4.8, de_angle_rad(pad.index)),
        'E' => Vec2::from_polar(3.18 / 4.8, de_angle_rad(pad.index)),
        _ => Vec2::ZERO,
    }
}

/// 触控区逻辑碰撞半径（归一化坐标系）。
pub fn pad_radius(pad: PadId) -> f64 {
    match pad.ring {
        'A' => 100.0 / 480.0,
        'B' => 75.0 / 480.0,
        'C' => 105.0 / 480.0,
        'D' => 65.0 / 480.0,
        'E' => 60.0 / 480.0,
        _ => 0.15,
    }
}

/// 解析 Slide 端点的归一化坐标。
pub fn endpoint_pos(ep: SlideEndpoint) -> Vec2 {
    match ep {
        SlideEndpoint::Button(b) => button_pos(b),
        SlideEndpoint::DButton(d) => d_button_pos(d),
        SlideEndpoint::Touch(pad) => pad_center(pad),
    }
}

/// 采样后的弧长均匀轨迹。
#[derive(Debug, Clone)]
pub struct SampledPath {
    pub points: Vec<Vec2>,
    /// 与 `points` 等长的累计弧长数组
    pub cumulative_len: Vec<f64>,
    pub total_len: f64,
}

impl SampledPath {
    pub fn from_points(mut points: Vec<Vec2>) -> Self {
        if points.is_empty() {
            points.push(Vec2::ZERO);
        }
        let mut cumulative_len = Vec::with_capacity(points.len());
        cumulative_len.push(0.0);
        let mut acc = 0.0;
        for w in points.windows(2) {
            acc += w[0].dist(w[1]);
            cumulative_len.push(acc);
        }
        Self {
            points,
            cumulative_len,
            total_len: acc,
        }
    }

    /// 在均匀弧长比例 `t ∈ [0.0, 1.0]` 处采样位置与切线方向单位向量。
    pub fn sample(&self, t: f64) -> (Vec2, Vec2) {
        if self.points.len() == 1 || self.total_len <= 1e-9 {
            return (self.points[0], Vec2::new(1.0, 0.0));
        }
        let target = t.clamp(0.0, 1.0) * self.total_len;
        let idx = match self
            .cumulative_len
            .binary_search_by(|v| v.partial_cmp(&target).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => i.min(self.points.len() - 2),
            Err(i) => i.saturating_sub(1).min(self.points.len() - 2),
        };
        let l0 = self.cumulative_len[idx];
        let l1 = self.cumulative_len[idx + 1];
        let seg_len = (l1 - l0).max(1e-9);
        let local_t = ((target - l0) / seg_len).clamp(0.0, 1.0);
        let p0 = self.points[idx];
        let p1 = self.points[idx + 1];
        let pos = p0.lerp(p1, local_t);
        let dir = p1.sub(p0).normalized();
        (pos, dir)
    }
}

/// 规范化有向角差（`cw = true` 为顺时针正角 `(0, 2π]`，`cw = false` 为逆时针负角 `[-2π, 0)`）。
fn directed_angle_delta(from: f64, to: f64, cw: bool) -> f64 {
    let mut d = (to - from).rem_euclid(TAU);
    if cw {
        if d <= 1e-4 {
            d = TAU;
        }
        d
    } else {
        let ccw = (from - to).rem_euclid(TAU);
        if ccw <= 1e-4 { -TAU } else { -ccw }
    }
}

/// 判断 `<` / `>` 在 maimai 规则下的真实旋转方向。
/// 标准规则：起点在 1,2,7,8（上半圆）时 `<` 为逆时针，`>` 为顺时针；
/// 起点在 3,4,5,6（下半圆）时 `<` 为顺时针，`>` 为逆时针。
pub(crate) fn arc_is_cw(start: SlideEndpoint, is_right: bool) -> bool {
    let lane = match start {
        SlideEndpoint::Button(b) | SlideEndpoint::DButton(b) => wrap_lane(b as i32),
        SlideEndpoint::Touch(p) => {
            if p.index == 0 {
                1
            } else {
                p.index
            }
        }
    };
    let lower_half = (3..=6).contains(&lane);
    if lower_half { !is_right } else { is_right }
}

/// 追加圆弧采样点（起点已存在时跳过首点）。
fn push_arc(
    out: &mut Vec<Vec2>,
    center: Vec2,
    radius: f64,
    start_angle: f64,
    delta_angle: f64,
    steps: usize,
) {
    let n = steps.max(4);
    let start_i = if out.is_empty() { 0 } else { 1 };
    for i in start_i..=n {
        let t = i as f64 / n as f64;
        let a = start_angle + delta_angle * t;
        out.push(center.add(Vec2::from_polar(radius, a)));
    }
}

/// 追加折线采样点。
fn push_line(out: &mut Vec<Vec2>, from: Vec2, to: Vec2, steps: usize) {
    let n = steps.max(1);
    let start_i = if out.is_empty() { 0 } else { 1 };
    for i in start_i..=n {
        let t = i as f64 / n as f64;
        out.push(from.lerp(to, t));
    }
}

/// 计算从点 `p` 到圆 `(center, r)` 的两条切点，按绕行方向选取（`ccw = true` 为逆时针绕圆）。
fn circle_tangent_point(p: Vec2, center: Vec2, r: f64, ccw: bool, outgoing: bool) -> Vec2 {
    let v = p.sub(center);
    let d = v.len();
    if d <= r + 1e-5 {
        return center.add(v.normalized().scale(r));
    }
    let base = v.angle();
    let alpha = (r / d).clamp(-1.0, 1.0).acos();
    // 屏幕坐标系 Y 向下：角度增加为顺时针，角度减小为逆时针。
    let sign = match (ccw, outgoing) {
        (true, false) => 1.0,
        (true, true) => -1.0,
        (false, false) => -1.0,
        (false, true) => 1.0,
    };
    center.add(Vec2::from_polar(r, base + sign * alpha))
}

/// 追加切线进入圆 -> 绕圆 -> 切线离开圆（用于 `p/q/pp/qq` 与 SlideCode `P/Q`）。
fn push_tangent_loop(
    out: &mut Vec<Vec2>,
    start: Vec2,
    end: Vec2,
    center: Vec2,
    r: f64,
    ccw: bool,
) {
    let t_in = circle_tangent_point(start, center, r, ccw, false);
    let t_out = circle_tangent_point(end, center, r, ccw, true);
    push_line(out, start, t_in, 12);
    let a_in = t_in.sub(center).angle();
    let a_out = t_out.sub(center).angle();
    let delta = directed_angle_delta(a_in, a_out, !ccw);
    let steps = ((delta.abs() / TAU) * 48.0).ceil() as usize;
    push_arc(out, center, r, a_in, delta, steps.max(12));
    push_line(out, t_out, end, 12);
}

/// 为单段 `SlideSegment` 生成轨迹点。
pub fn sample_segment_points(seg: &SlideSegment, out: &mut Vec<Vec2>) {
    let p_start = endpoint_pos(seg.start);
    let p_end = endpoint_pos(seg.end);

    match &seg.shape {
        SlideShape::Straight | SlideShape::Wifi => {
            push_line(out, p_start, p_end, 24);
        }
        SlideShape::ShortArc => {
            let a0 = p_start.angle();
            let a1 = p_end.angle();
            let mut d = (a1 - a0 + PI).rem_euclid(TAU) - PI;
            if d.abs() < 1e-4 {
                d = PI;
            }
            let r = 0.5 * (p_start.len() + p_end.len());
            push_arc(out, Vec2::ZERO, r, a0, d, 32);
        }
        SlideShape::ArcLeft | SlideShape::ArcRight => {
            let cw = arc_is_cw(seg.start, matches!(seg.shape, SlideShape::ArcRight));
            let a0 = p_start.angle();
            let a1 = p_end.angle();
            let d = directed_angle_delta(a0, a1, cw);
            let r = 0.5 * (p_start.len() + p_end.len());
            let steps = ((d.abs() / TAU) * 56.0).ceil() as usize;
            push_arc(out, Vec2::ZERO, r, a0, d, steps.max(12));
        }
        SlideShape::CenterV => {
            push_line(out, p_start, Vec2::ZERO, 14);
            push_line(out, Vec2::ZERO, p_end, 14);
        }
        SlideShape::GrandV { mid } => {
            let mp = endpoint_pos(*mid);
            push_line(out, p_start, mp, 16);
            push_line(out, mp, p_end, 16);
        }
        SlideShape::LoopP | SlideShape::RevLoopQ => {
            // 绕圆心逆时针小圆
            push_tangent_loop(out, p_start, p_end, Vec2::ZERO, 0.34, true);
        }
        SlideShape::LoopQ | SlideShape::RevLoopP => {
            // 绕圆心顺时针小圆
            push_tangent_loop(out, p_start, p_end, Vec2::ZERO, 0.34, false);
        }
        SlideShape::OrbitP { orbit } | SlideShape::OrbitQ { orbit } => {
            let ccw = matches!(seg.shape, SlideShape::OrbitP { .. });
            let (center, radius) = match *orbit {
                0 => (Vec2::ZERO, (3.0 * PI / 8.0).cos()),
                9 => (Vec2::ZERO, 1.0),
                1..=8 => {
                    let r = (PI / 8.0).cos() * 0.5;
                    (Vec2::from_polar(r, de_angle_rad(*orbit)), r)
                }
                _ => (Vec2::ZERO, 0.34),
            };
            push_tangent_loop(out, p_start, p_end, center, radius, ccw);
        }
        SlideShape::BigLoopP | SlideShape::BigLoopQ => {
            let ccw = matches!(seg.shape, SlideShape::BigLoopP);
            let start_ang = p_start.angle();
            let offset_ang = if ccw {
                start_ang - PI * 0.25
            } else {
                start_ang + PI * 0.25
            };
            let center = Vec2::from_polar(0.24, offset_ang);
            push_tangent_loop(out, p_start, p_end, center, 0.45, ccw);
        }
        SlideShape::ThunderS | SlideShape::ThunderZ => {
            let is_z = matches!(seg.shape, SlideShape::ThunderZ);
            let dir = p_end.sub(p_start).normalized();
            let perp = if is_z {
                Vec2::new(-dir.y, dir.x)
            } else {
                Vec2::new(dir.y, -dir.x)
            };
            let mid1 = p_start.lerp(p_end, 0.33).add(perp.scale(0.32));
            let mid2 = p_start.lerp(p_end, 0.67).sub(perp.scale(0.32));
            push_line(out, p_start, mid1, 10);
            push_line(out, mid1, mid2, 12);
            push_line(out, mid2, p_end, 10);
        }
        SlideShape::SpiralLeft { loops } | SlideShape::SpiralRight { loops } => {
            let cw = matches!(seg.shape, SlideShape::SpiralRight { .. });
            let n_loops = (*loops).max(1) as f64;
            let a0 = p_start.angle();
            let a1 = p_end.angle();
            let base_d = directed_angle_delta(a0, a1, cw);
            let delta = if cw {
                base_d + TAU * (n_loops - 1.0)
            } else {
                base_d - TAU * (n_loops - 1.0)
            };
            let r0 = p_start.len();
            let r1 = p_end.len();
            let steps = (48.0 * n_loops).round() as usize;
            let start_i = if out.is_empty() { 0 } else { 1 };
            for i in start_i..=steps {
                let t = i as f64 / steps as f64;
                let r = r0 + (r1 - r0) * t;
                let a = a0 + delta * t;
                out.push(Vec2::from_polar(r, a));
            }
        }
        SlideShape::SlideCode { code } => {
            sample_slide_code(p_start, p_end, code, out);
        }
    }
}

/// 解析 Alpha `SlideCode`（指令 `A1-8` / `B1-8` / `C` / `P0-9` / `Q0-9` / `K`）。
fn sample_slide_code(start: Vec2, end: Vec2, code: &str, out: &mut Vec<Vec2>) {
    let mut cur = start;
    let bytes = code.as_bytes();
    let mut i = 0;
    let mut mode = 0u8; // b'A', b'B', b'P', b'Q'

    while i < bytes.len() {
        let ch = bytes[i].to_ascii_uppercase();
        match ch {
            b'A' | b'B' | b'P' | b'Q' => {
                mode = ch;
                i += 1;
            }
            b'C' => {
                push_line(out, cur, Vec2::ZERO, 12);
                cur = Vec2::ZERO;
                mode = 0;
                i += 1;
            }
            b'K' => break,
            b'0'..=b'9' => {
                let digit = ch - b'0';
                match mode {
                    b'A' if (1..=8).contains(&digit) => {
                        let next = button_pos(digit);
                        push_line(out, cur, next, 14);
                        cur = next;
                    }
                    b'B' if (1..=8).contains(&digit) => {
                        let next = pad_center(PadId {
                            ring: 'B',
                            index: digit,
                        });
                        push_line(out, cur, next, 12);
                        cur = next;
                    }
                    b'P' | b'Q' => {
                        let ccw = mode == b'P';
                        let (center, radius) = match digit {
                            0 => (Vec2::ZERO, 0.34),
                            1..=8 => (Vec2::from_polar(0.50, de_angle_rad(digit)), 0.32),
                            _ => (Vec2::ZERO, 0.92),
                        };
                        // 向前窥视下一个目标点作为切线出口，否则使用终点
                        let target = peek_next_slidecode_point(&bytes[i + 1..], end);
                        push_tangent_loop(out, cur, target, center, radius, ccw);
                        cur = target;
                    }
                    _ => {}
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if cur.dist(end) > 1e-4 || out.is_empty() {
        push_line(out, cur, end, 14);
    }
}

fn peek_next_slidecode_point(rest: &[u8], fallback_end: Vec2) -> Vec2 {
    let mut mode = 0u8;
    for &b in rest {
        let c = b.to_ascii_uppercase();
        match c {
            b'A' | b'B' => mode = c,
            b'C' => return Vec2::ZERO,
            b'K' => return fallback_end,
            b'1'..=b'8' => {
                let d = c - b'0';
                if mode == b'A' {
                    return button_pos(d);
                } else if mode == b'B' {
                    return pad_center(PadId {
                        ring: 'B',
                        index: d,
                    });
                }
            }
            _ => {}
        }
    }
    fallback_end
}

/// 展开 Wifi 终点覆盖的端点列表：中轨优先，外圈普通键与 Alpha D 区键均含左右相邻键。
pub fn wifi_endpoints(end: SlideEndpoint) -> [Option<SlideEndpoint>; 3] {
    match end {
        SlideEndpoint::Button(lane) => [
            Some(SlideEndpoint::Button(wrap_lane(lane as i32))),
            Some(SlideEndpoint::Button(wrap_lane(lane as i32 - 1))),
            Some(SlideEndpoint::Button(wrap_lane(lane as i32 + 1))),
        ],
        SlideEndpoint::DButton(lane) => [
            Some(SlideEndpoint::DButton(wrap_lane(lane as i32))),
            Some(SlideEndpoint::DButton(wrap_lane(lane as i32 - 1))),
            Some(SlideEndpoint::DButton(wrap_lane(lane as i32 + 1))),
        ],
        SlideEndpoint::Touch(_) => [Some(end), None, None],
    }
}

/// 为整条 `SlideTrack` 生成弧长均匀轨迹。
/// 普通 Slide 返回 1 条轨迹；Wifi 返回 3 条（中、左、右）。
pub fn sample_slide_track(track: &SlideTrack) -> Vec<SampledPath> {
    if track.is_wifi() {
        let seg = &track.segments[0];
        let start = endpoint_pos(seg.start);
        return wifi_endpoints(seg.end)
            .into_iter()
            .flatten()
            .map(|ep| {
                let mut pts = Vec::with_capacity(25);
                push_line(&mut pts, start, endpoint_pos(ep), 24);
                SampledPath::from_points(pts)
            })
            .collect();
    }

    let mut pts = Vec::with_capacity(track.segments.len() * 28);
    for seg in &track.segments {
        sample_segment_points(seg, &mut pts);
    }
    vec![SampledPath::from_points(pts)]
}

/// 找出与点 `p`（半径 `radius`）相交的所有触控区。
pub fn hit_pads(p: Vec2, radius: f64) -> Vec<PadId> {
    let mut hits = Vec::new();
    for pad in PadId::all() {
        let d = p.dist(pad_center(pad));
        if d <= pad_radius(pad) + radius {
            hits.push(pad);
        }
    }
    hits
}
