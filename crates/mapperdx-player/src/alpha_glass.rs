//! Alpha `SHATTER` 3D 碎玻璃 Voronoi 网格生成器。
//!
//! 使用确定性减法伪随机数序列（种子 6173），确保 66 块玻璃碎片的裂纹拓扑、
//! 锯齿边缘与 3D 倒角棱镜完全一致。

use std::f32::consts::PI;

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GlassVertex {
    pub position: [f32; 2],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub metadata: [f32; 4],
    pub edge_depth: [f32; 3],
    pub bevel: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GlassUniforms {
    /// `[strength, phase, aspect, 0.0]`
    pub pane: [f32; 4],
}

struct GlassRandom {
    values: [i32; 56],
    a: usize,
    b: usize,
}

impl GlassRandom {
    fn new() -> Self {
        let mut values = [0i32; 56];
        let mut n = 161_803_398 - 6173;
        let mut m = 1i32;
        values[55] = n;
        for i in 1..55 {
            let slot = (21 * i) % 55;
            values[slot] = m;
            m = Self::diff(n, m);
            n = values[slot];
        }
        for _ in 0..4 {
            for i in 1..=55 {
                let rhs = values[1 + (i + 30) % 55];
                values[i] = Self::diff(values[i], rhs);
            }
        }
        Self {
            values,
            a: 0,
            b: 21,
        }
    }

    #[inline]
    fn diff(a: i32, b: i32) -> i32 {
        let delta = a - b;
        if delta < 0 {
            delta + 2_147_483_647
        } else {
            delta
        }
    }

    fn next(&mut self) -> f32 {
        self.a = self.a % 55 + 1;
        self.b = self.b % 55 + 1;
        self.values[self.a] = Self::diff(self.values[self.a], self.values[self.b]);
        (self.values[self.a] as f64 / 2_147_483_647.0) as f32
    }
}

#[inline]
fn cross2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

#[inline]
fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn sub2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[inline]
fn add2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

#[inline]
fn mul2(a: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] * s, a[1] * s]
}

fn clip_to_bisector(input: &[[f32; 2]], normal: [f32; 2], midpoint: [f32; 2]) -> Vec<[f32; 2]> {
    let mut result = Vec::with_capacity(input.len() + 1);
    let Some(&last) = input.last() else {
        return result;
    };
    let mut prev = last;
    let mut d = dot2(sub2(prev, midpoint), normal);
    for &next in input {
        let dist = dot2(sub2(next, midpoint), normal);
        if (d <= 0.0) != (dist <= 0.0) {
            let t = d / (d - dist);
            result.push(add2(prev, mul2(sub2(next, prev), t)));
        }
        if dist <= 0.0 {
            result.push(next);
        }
        prev = next;
        d = dist;
    }
    result
}

fn chip_edges(cell: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut poly = Vec::with_capacity(cell.len() * 3);
    for i in 0..cell.len() {
        let a = cell[i];
        let b = cell[(i + 1) % cell.len()];
        poly.push(a);
        if (a[0].abs() == 0.5 && a[0] == b[0]) || (a[1].abs() == 0.5 && a[1] == b[1]) {
            continue;
        }
        let reverse = a[0] > b[0] || (a[0] == b[0] && a[1] > b[1]);
        let dir = if reverse { sub2(a, b) } else { sub2(b, a) };
        let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
        if len < 1e-6 {
            continue;
        }
        let divisions = ((len / 0.04).ceil() as i32).clamp(1, 6);
        let normal = [-dir[1] / len, dir[0] / len];
        let key = mul2(add2(a, b), 10000.0);
        let seed = key[0].round_ties_even() * 0.173 + key[1].round_ties_even() * 0.317;
        for j in 1..divisions {
            let t = j as f32 / divisions as f32;
            let u = if reverse { 1.0 - t } else { t };
            let chip = (seed + u * 37.0).sin() * (u * PI).sin() * (0.003f32).min(len * 0.035);
            poly.push(add2(add2(a, mul2(sub2(b, a), t)), mul2(normal, chip)));
        }
    }
    poly
}

/// 生成完整的 66 块 3D 碎玻璃网格（静态常量几何，仅在渲染器初始化时构建一次）。
pub fn build_glass_mesh() -> Vec<GlassVertex> {
    let mut rng = GlassRandom::new();
    let mut sites: Vec<[f32; 2]> = Vec::with_capacity(66);
    for _ in 0..2000 {
        if sites.len() >= 66 {
            break;
        }
        let angle = rng.next() * PI * 2.0;
        let radius = rng.next().powf(0.8) * 0.78;
        let pt = [angle.cos() * radius, angle.sin() * radius];
        if pt[0].abs() > 0.5 || pt[1].abs() > 0.5 {
            continue;
        }
        let spacing = 0.022 + radius * 0.14;
        if sites.iter().all(|&o| {
            let d = sub2(pt, o);
            d[0] * d[0] + d[1] * d[1] >= spacing * spacing
        }) {
            sites.push(pt);
        }
    }

    let mut mesh = Vec::with_capacity(12_000);
    for (si, &site) in sites.iter().enumerate() {
        let mut cell = vec![[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        for (oi, &other) in sites.iter().enumerate() {
            if si != oi {
                cell = clip_to_bisector(&cell, sub2(other, site), mul2(add2(site, other), 0.5));
            }
        }
        if cell.len() < 3 {
            continue;
        }
        let poly = chip_edges(&cell);
        let mut center = [0.0f32; 2];
        for &p in &poly {
            center = add2(center, p);
        }
        center = mul2(center, 1.0 / poly.len() as f32);

        let mut area = 0.0f32;
        for i in 0..poly.len() {
            area += cross2(
                sub2(poly[i], center),
                sub2(poly[(i + 1) % poly.len()], center),
            ) * 0.5;
        }
        let radius = area.max(0.0).sqrt();
        let thickness = 0.012 + 0.040 * (radius / 0.14).clamp(0.0, 1.0);
        let metadata = [center[0], center[1], rng.next(), radius];

        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let edge = sub2(b, a);
            let len = (edge[0] * edge[0] + edge[1] * edge[1]).sqrt();
            if len < 1e-6 {
                continue;
            }
            let to_edge = cross2(edge, sub2(center, a)) / len;
            let bevel = [edge[1] / len, -edge[0] / len];
            let mut push_v = |pt: [f32; 2], depth: f32, normal: [f32; 3], dist: f32, side: f32| {
                mesh.push(GlassVertex {
                    position: sub2(pt, center),
                    normal,
                    uv: [pt[0] + 0.5, pt[1] + 0.5],
                    metadata,
                    edge_depth: [dist, side, depth],
                    bevel,
                });
            };
            let front = [0.0, 0.0, 1.0];
            let back = [0.0, 0.0, -1.0];
            let side_n = [bevel[0], bevel[1], 0.0];

            push_v(center, 0.0, front, to_edge, 0.0);
            push_v(a, 0.0, front, 0.0, 0.0);
            push_v(b, 0.0, front, 0.0, 0.0);

            push_v(center, -thickness, back, to_edge, 0.0);
            push_v(b, -thickness, back, 0.0, 0.0);
            push_v(a, -thickness, back, 0.0, 0.0);

            push_v(a, 0.0, side_n, 0.0, 1.0);
            push_v(a, -thickness, side_n, thickness, 1.0);
            push_v(b, 0.0, side_n, 0.0, 1.0);

            push_v(b, 0.0, side_n, 0.0, 1.0);
            push_v(a, -thickness, side_n, thickness, 1.0);
            push_v(b, -thickness, side_n, thickness, 1.0);
        }
    }
    mesh
}
