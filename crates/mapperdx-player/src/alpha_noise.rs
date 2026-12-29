//! Alpha 33 触控区 Voronoi 噪域网格与状态求值器。
//!
//! - 预计算 33 传感器在判定圆 `r = 4.8` 内的精确 Voronoi 裁剪多边形与邻接表
//! - 预警态：合并连通预警区域、缝合外轮廓（保留环状空洞）、高频闪光脉动
//! - 激活态：相邻激活区平滑推进/收回过渡，未锚定区域退出时向中心收缩，并响应 `COLOR`/`SIZE`/`ALPHA`/`HS`/`SV`

use std::sync::OnceLock;

use bytemuck::{Pod, Zeroable};
use mapperdx_simai::{AlphaTarget, Chart, Note, NoteKind};

use crate::alpha_visual::AlphaScene;
use crate::timing::LOGICAL_DISTANCE_EDGE;

const SENSOR_COUNT: usize = 33;
const WORLD_RADIUS: f64 = 4.8;
const WORLD_TO_LOGICAL: f64 = LOGICAL_DISTANCE_EDGE as f64 / WORLD_RADIUS;
const EPS: f64 = 1e-8;

/// GPU 噪域网格顶点（坐标为 540 逻辑空间，中心 `(0, 0)`，Y 向下）。
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct NoiseVertex {
    /// `[lx, ly]`（540 逻辑空间）
    pub pos: [f32; 2],
    /// `[r, g, b, a]`（直通色 + 不透明度）
    pub color: [f32; 4],
    /// `[shine, mode]`：`mode = 0` 预警轮廓，`1` 预警填充，`2` 激活噪域
    pub style: [f32; 2],
}

/// 单帧 Alpha 噪域几何数据。
#[derive(Debug, Clone, Default)]
pub struct AlphaNoiseFrame {
    pub vertices: Vec<NoiseVertex>,
}

impl AlphaNoiseFrame {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }
}

#[derive(Debug, Clone, Copy)]
struct Pt {
    x: f64,
    y: f64,
}

impl Pt {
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
    fn dot(self, o: Self) -> f64 {
        self.x * o.x + self.y * o.y
    }
    fn normal(self) -> Self {
        let len = self.dot(self).sqrt();
        if len > EPS {
            Self::new(-self.y / len, self.x / len)
        } else {
            Self::new(0.0, 0.0)
        }
    }
    fn near(self, o: Self) -> bool {
        let d = self.sub(o);
        d.dot(d) < 1e-6
    }
    fn to_logical(self) -> [f32; 2] {
        [
            (self.x * WORLD_TO_LOGICAL) as f32,
            (-self.y * WORLD_TO_LOGICAL) as f32,
        ]
    }
}

fn sensor_index(ring: char, index: u8) -> Option<usize> {
    let r = ring.to_ascii_uppercase();
    if r == 'C' {
        return Some(16);
    }
    if !(1..=8).contains(&index) {
        return None;
    }
    let lane = (index - 1) as usize;
    match r {
        'A' => Some(lane),
        'B' => Some(8 + lane),
        'D' => Some(17 + lane),
        'E' => Some(25 + lane),
        _ => None,
    }
}

fn sensor_centers() -> &'static [Pt; SENSOR_COUNT] {
    static CENTERS: OnceLock<[Pt; SENSOR_COUNT]> = OnceLock::new();
    CENTERS.get_or_init(|| {
        const RAW: [(f64, f64); SENSOR_COUNT] = [
            (55.06, 133.32),
            (133.54, 54.89),
            (133.63, -54.82),
            (54.54, -133.257),
            (-55.53, -133.38),
            (-133.55, -54.89),
            (-133.25, 55.62),
            (-55.94, 133.65),
            (27.515, 66.416),
            (66.416, 27.515),
            (66.419, -27.507),
            (27.515, -66.416),
            (-27.507, -66.419),
            (-66.416, -27.515),
            (-66.419, 27.507),
            (-27.515, 66.416),
            (0.0, -0.063451),
            (0.0, 149.97),
            (106.04, 106.04),
            (149.97, 0.0),
            (106.04, -106.04),
            (0.0, -149.97),
            (-106.04, -106.04),
            (-149.97, 0.0),
            (-106.04, 106.04),
            (0.0, 103.99),
            (73.532, 73.532),
            (103.99, 0.0),
            (73.532, -73.532),
            (0.0, -103.99),
            (-73.532, -73.532),
            (-103.99, 0.0),
            (-73.532, 73.532),
        ];
        const SCALE: f64 = 0.0295406;
        std::array::from_fn(|i| Pt::new(RAW[i].0 * SCALE, RAW[i].1 * SCALE))
    })
}

fn clip_polygon(src: &[Pt], n: Pt, limit: f64) -> Vec<Pt> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(src.len() + 2);
    let mut before = *src.last().unwrap();
    let mut prev = before.dot(n) - limit;
    for &cur in src {
        let dist = cur.dot(n) - limit;
        if (prev <= 0.0) != (dist <= 0.0) {
            let t = prev / (prev - dist);
            out.push(before.add(cur.sub(before).scale(t)));
        }
        if dist <= 0.0 {
            out.push(cur);
        }
        before = cur;
        prev = dist;
    }
    let mut i = out.len();
    while i > 0 && out.len() > 1 {
        i -= 1;
        let next = out[(i + 1) % out.len()];
        let edge = out[i].sub(next);
        if edge.dot(edge) < EPS {
            out.remove(i);
        }
    }
    out
}

struct VoronoiCell {
    points: Vec<Pt>,
    neighbors: Vec<i32>,
}

fn adjacent_sensor(owner: usize, a: Pt, b: Pt) -> i32 {
    let outside = a
        .add(b)
        .scale(0.5)
        .sub(b.sub(a).normal().scale(0.003));
    if outside.dot(outside) >= WORLD_RADIUS * WORLD_RADIUS {
        return -1;
    }
    let centers = sensor_centers();
    let mut nearest = owner;
    let mut min_d2 = f64::MAX;
    for (i, &c) in centers.iter().enumerate() {
        let delta = c.sub(outside);
        let d2 = delta.dot(delta);
        if d2 < min_d2 {
            min_d2 = d2;
            nearest = i;
        }
    }
    if nearest == owner {
        -1
    } else {
        nearest as i32
    }
}

fn voronoi_cells() -> &'static [VoronoiCell; SENSOR_COUNT] {
    static CELLS: OnceLock<[VoronoiCell; SENSOR_COUNT]> = OnceLock::new();
    CELLS.get_or_init(|| {
        let mut ring = Vec::with_capacity(128);
        for i in 0..128 {
            let theta = std::f64::consts::PI * (i as f64) / 64.0;
            ring.push(Pt::new(theta.cos() * WORLD_RADIUS, theta.sin() * WORLD_RADIUS));
        }
        let centers = sensor_centers();
        std::array::from_fn(|i| {
            let mut poly = ring.clone();
            let p = centers[i];
            for (j, &q) in centers.iter().enumerate() {
                if i == j {
                    continue;
                }
                poly = clip_polygon(&poly, q.sub(p), (q.dot(q) - p.dot(p)) * 0.5);
            }
            let mut neighbors = Vec::with_capacity(poly.len());
            for k in 0..poly.len() {
                neighbors.push(adjacent_sensor(i, poly[k], poly[(k + 1) % poly.len()]));
            }
            VoronoiCell {
                points: poly,
                neighbors,
            }
        })
    })
}

#[derive(Debug, Clone, Copy)]
struct Span {
    start: f64,
    end: f64,
}

fn append_span(spans: &mut Vec<Span>, start: f64, end: f64) {
    if end <= start {
        return;
    }
    if let Some(last) = spans.last_mut()
        && start <= last.end + 1e-6
    {
        last.end = last.end.max(end);
        return;
    }
    spans.push(Span { start, end });
}

fn active_span(spans: &[Span], time: f64) -> Option<Span> {
    let idx = spans.partition_point(|s| s.start <= time + 1e-7);
    if idx == 0 {
        return None;
    }
    let s = spans[idx - 1];
    if time < s.end { Some(s) } else { None }
}

#[derive(Debug, Clone, Copy)]
struct CellStyle {
    color: Option<[f32; 3]>,
    scale_x: f64,
    scale_y: f64,
    opacity: f32,
}

impl Default for CellStyle {
    fn default() -> Self {
        Self {
            color: None,
            scale_x: 1.0,
            scale_y: 1.0,
            opacity: 1.0,
        }
    }
}

fn scale_poly(poly: &[Pt], sensor: usize, style: CellStyle) -> Vec<Pt> {
    let c = sensor_centers()[sensor];
    poly.iter()
        .map(|&p| {
            let d = p.sub(c);
            Pt::new(c.x + d.x * style.scale_x, c.y + d.y * style.scale_y)
        })
        .collect()
}

fn push_fan(out: &mut Vec<NoiseVertex>, poly: &[Pt], rgba: [f32; 4], shine: f32, mode: f32) {
    if poly.len() < 3 {
        return;
    }
    let p0 = poly[0].to_logical();
    for i in 1..poly.len() - 1 {
        let p1 = poly[i].to_logical();
        let p2 = poly[i + 1].to_logical();
        for p in [p0, p1, p2] {
            out.push(NoiseVertex {
                pos: p,
                color: rgba,
                style: [shine, mode],
            });
        }
    }
}

fn push_outline(out: &mut Vec<NoiseVertex>, poly: &[Pt], rgba: [f32; 4]) {
    let n = poly.len();
    if n < 3 {
        return;
    }
    let mut inset = Vec::with_capacity(n);
    for i in 0..n {
        let a = poly[i].sub(poly[(i + n - 1) % n]).normal();
        let b = poly[(i + 1) % n].sub(poly[i]).normal();
        let sum = a.add(b);
        let miter = if sum.dot(sum) < 1e-6 {
            b
        } else {
            sum.scale(1.0 / sum.dot(sum).sqrt())
        };
        let denom = miter.dot(b).max(0.35);
        inset.push(poly[i].add(miter.scale(0.028 / denom)));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let pi = poly[i].to_logical();
        let pj = poly[j].to_logical();
        let ij = inset[j].to_logical();
        let ii = inset[i].to_logical();
        for p in [pi, pj, ij, pi, ij, ii] {
            out.push(NoiseVertex {
                pos: p,
                color: rgba,
                style: [0.0, 0.0],
            });
        }
    }
}

fn merge_warnings(warnings: &mut [f64; SENSOR_COUNT]) {
    let cells = voronoi_cells();
    let mut visited = [false; SENSOR_COUNT];
    for seed in 0..SENSOR_COUNT {
        if visited[seed] || warnings[seed] <= 0.0 {
            continue;
        }
        let mut group = [0usize; SENSOR_COUNT];
        group[0] = seed;
        visited[seed] = true;
        let mut count = 1usize;
        let mut max_w = warnings[seed];
        let mut n = 0usize;
        while n < count {
            for &nb in &cells[group[n]].neighbors {
                if nb < 0 {
                    continue;
                }
                let u = nb as usize;
                if visited[u] || warnings[u] <= 0.0 {
                    continue;
                }
                group[count] = u;
                count += 1;
                visited[u] = true;
                max_w = max_w.max(warnings[u]);
            }
            n += 1;
        }
        for &idx in &group[..count] {
            warnings[idx] = max_w;
        }
    }
}

/// 评估当前帧的 33 区 Alpha 噪域（预警多边形+外轮廓 + 激活噪域）。
pub fn evaluate_alpha_noise(
    chart: &Chart,
    alpha: Option<&AlphaScene>,
    now: f64,
) -> AlphaNoiseFrame {
    let mut spans: [Vec<Span>; SENSOR_COUNT] = std::array::from_fn(|_| Vec::new());
    let mut warnings = [0.0_f64; SENSOR_COUNT];
    let mut selected: [Option<(usize, &Note)>; SENSOR_COUNT] = [None; SENSOR_COUNT];
    let mut has_any_noise = false;

    for (ni, note) in chart.notes.iter().enumerate() {
        if note.kind != NoteKind::NoiseZone {
            continue;
        }
        let Some(pad) = note.touch_pad else {
            continue;
        };
        let Some(sensor) = sensor_index(pad.ring, pad.index) else {
            continue;
        };
        let end_sec = note.time_sec + note.hold_sec.max(1.0 / 60.0);
        append_span(&mut spans[sensor], note.time_sec, end_sec);
        if now >= end_sec {
            continue;
        }
        has_any_noise = true;
        if now >= note.time_sec {
            selected[sensor] = Some((ni, note));
            warnings[sensor] = 0.0;
        } else if selected[sensor].is_none_or(|(_, prev)| now < prev.time_sec) {
            let progress = if let Some(al) = alpha {
                al.touch_warning_progress(note, ni, now)
            } else {
                let lead = 0.55;
                if now < note.time_sec - lead {
                    -1.0
                } else {
                    1.0 - (note.time_sec - now) / lead
                }
            };
            if progress >= 0.0 {
                warnings[sensor] = warnings[sensor].max(1.0 - 0.55 * progress.min(1.0));
                if selected[sensor].is_none() {
                    selected[sensor] = Some((ni, note));
                }
            }
        }
    }

    if !has_any_noise || selected.iter().all(|s| s.is_none()) {
        return AlphaNoiseFrame::default();
    }

    let cells = voronoi_cells();
    let mut styles = [CellStyle::default(); SENSOR_COUNT];
    let mut has_warning = false;
    let mut out = AlphaNoiseFrame {
        vertices: Vec::with_capacity(512),
    };

    for i in 0..SENSOR_COUNT {
        let Some((ni, note)) = selected[i] else {
            continue;
        };
        if let Some(al) = alpha {
            let vis = al.visual(note, ni, now, AlphaTarget::BlockArea, None);
            styles[i] = CellStyle {
                color: vis.color,
                scale_x: vis.size_x as f64,
                scale_y: vis.size_y as f64,
                opacity: vis.opacity.clamp(0.0, 1.0),
            };
        }
        if active_span(&spans[i], now).is_none() && warnings[i] > 0.0 {
            has_warning = true;
        }
    }

    // 1. 预警态多边形填充与缝合外轮廓
    if has_warning {
        merge_warnings(&mut warnings);
        let shine = (0.06 * (1.0 + 0.5 * (now * 37.9).sin())) as f32;
        let flash = 0.35 * (shine / 0.09).powi(2);

        let mut edges: Vec<(usize, Pt, Pt)> = Vec::new();
        for i in 0..SENSOR_COUNT {
            if warnings[i] <= 0.0 {
                continue;
            }
            let st = styles[i];
            let poly = scale_poly(&cells[i].points, i, st);
            let rgb = st.color.unwrap_or([1.0, 1.0, 1.0]);
            let alpha_w = (warnings[i] as f32 * st.opacity).clamp(0.0, 1.0);
            push_fan(&mut out.vertices, &poly, [rgb[0], rgb[1], rgb[2], alpha_w], shine * st.opacity, 1.0);

            for k in 0..poly.len() {
                let a = poly[k];
                let b = poly[(k + 1) % poly.len()];
                if a.near(b) {
                    continue;
                }
                let nb = adjacent_sensor(i, a, b);
                if nb < 0 || warnings[nb as usize] <= 0.0 {
                    edges.push((i, a, b));
                }
            }
        }

        while !edges.is_empty() {
            let first = edges.remove(0);
            let mut loop_pts = vec![first.1];
            let mut next = first.2;
            while !next.near(first.1) {
                loop_pts.push(next);
                if let Some(pos) = edges.iter().position(|e| e.1.near(next)) {
                    let e = edges.remove(pos);
                    next = e.2;
                } else {
                    break;
                }
            }
            let st = styles[first.0];
            let base = st.color.unwrap_or([1.0, 0.33018857, 0.33018857]);
            let hi = |c: f32| (c + (1.0 - c) * flash).clamp(0.0, 1.0);
            let alpha_w = (warnings[first.0] as f32 * st.opacity).clamp(0.0, 1.0);
            push_outline(
                &mut out.vertices,
                &loop_pts,
                [hi(base[0]), hi(base[1]), hi(base[2]), alpha_w],
            );
        }
    }

    // 2. 激活态噪域多边形（含相邻推进/退出收缩过渡）
    for i in 0..SENSOR_COUNT {
        let Some(span) = active_span(&spans[i], now) else {
            continue;
        };
        let st = styles[i];
        let rgb = st.color.unwrap_or([1.0, 0.12, 0.16]);
        let rgba = [rgb[0], rgb[1], rgb[2], st.opacity];
        let cell = &cells[i];
        let length = span.end - span.start;
        let duration = if length <= 0.25 {
            0.0
        } else {
            (length * 0.3).min(0.24)
        };
        let enter = duration > 0.0 && now < span.start + duration;
        let leave = duration > 0.0 && now > span.end - duration;

        if !enter && !leave {
            let poly = scale_poly(&cell.points, i, st);
            push_fan(&mut out.vertices, &poly, rgba, 0.0, 2.0);
            push_outline(&mut out.vertices, &poly, [
                (rgb[0] + (1.0 - rgb[0]) * 0.33).clamp(0.0, 1.0),
                (rgb[1] + (1.0 - rgb[1]) * 0.33).clamp(0.0, 1.0),
                (rgb[2] + (1.0 - rgb[2]) * 0.33).clamp(0.0, 1.0),
                st.opacity * 0.85,
            ]);
            continue;
        }

        let boundary = if enter { span.start } else { span.end };
        let t = ((now - boundary).abs() / duration).clamp(0.0, 1.0);
        let eased = t * t * (3.0 - 2.0 * t);
        let mut anchored = false;
        for (v, &nb) in cell.neighbors.iter().enumerate() {
            if nb < 0 {
                continue;
            }
            if let Some(other) = active_span(&spans[nb as usize], boundary)
                && other.start < boundary
            {
                anchored = true;
                if eased <= 0.0 {
                    continue;
                }
                let a = cell.points[v];
                let b = cell.points[(v + 1) % cell.points.len()];
                let inward = b.sub(a).normal();
                let mut depth = 0.0_f64;
                for &p in &cell.points {
                    depth = depth.max(p.sub(a).dot(inward));
                }
                let clipped = clip_polygon(&cell.points, inward, a.dot(inward) + depth * eased);
                let poly = scale_poly(&clipped, i, st);
                push_fan(&mut out.vertices, &poly, rgba, 0.0, 2.0);
            }
        }
        if anchored {
            continue;
        }
        let mut pts = cell.points.clone();
        if leave {
            let center = sensor_centers()[i];
            for p in &mut pts {
                *p = center.add(p.sub(center).scale(eased));
            }
        }
        let poly = scale_poly(&pts, i, st);
        push_fan(&mut out.vertices, &poly, rgba, 0.0, 2.0);
        push_outline(&mut out.vertices, &poly, [
            (rgb[0] + (1.0 - rgb[0]) * 0.33).clamp(0.0, 1.0),
            (rgb[1] + (1.0 - rgb[1]) * 0.33).clamp(0.0, 1.0),
            (rgb[2] + (1.0 - rgb[2]) * 0.33).clamp(0.0, 1.0),
            st.opacity * 0.85,
        ]);
    }

    out
}
