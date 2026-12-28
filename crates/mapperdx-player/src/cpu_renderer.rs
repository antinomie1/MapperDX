//! 纯 Rust 高速 CPU 软件光栅渲染器（消费完全相同的 `FrameScene`，供无 GPU 环境回退）。

use std::f32::consts::TAU;

use crate::scene::{DrawPrimitive, FrameScene, PrimKind};

/// 轻量级软件渲染器（零额外依赖，支持全图元 + 基础 Alpha 后处理）。
#[derive(Debug, Default)]
pub struct CpuChartRenderer;

impl CpuChartRenderer {
    pub fn new() -> Self {
        Self
    }

    /// 将 `FrameScene` 光栅化至紧凑 RGBA8 缓冲区 `dst`（`width * height * 4` 字节）。
    pub fn render_to_rgba(&self, width: u32, height: u32, scene: &FrameScene, dst: &mut Vec<u8>) {
        let w = width.max(1) as usize;
        let h = height.max(1) as usize;
        dst.resize(w * h * 4, 0);

        // 清屏背景
        let bg = [
            to_u8(scene.background_color[0]),
            to_u8(scene.background_color[1]),
            to_u8(scene.background_color[2]),
            255,
        ];
        for px in dst.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&bg);
        }

        let wf = w as f32;
        let hf = h as f32;
        let radius_px = wf.min(hf) * 0.43 * scene.post_effects.zoom;
        let cx = wf * 0.5 + (scene.post_effects.move_xy[0] + scene.post_effects.shake_xy[0]) * radius_px;
        let cy = hf * 0.5 + (scene.post_effects.move_xy[1] + scene.post_effects.shake_xy[1]) * radius_px;
        let rot = scene.post_effects.rotate_deg.to_radians();
        let (rc, rs) = (rot.cos(), rot.sin());
        let flip_x = scene.post_effects.flip_x;

        for prim in &scene.primitives {
            rasterize_primitive(dst, w, h, cx, cy, radius_px, rc, rs, flip_x, prim);
        }

        // 后处理滤镜（Brightness / Flash / Fade / Tint / Invert / Vignette）
        let fx = &scene.post_effects;
        if (fx.brightness - 1.0).abs() > 0.01
            || fx.flash.abs() > 0.01
            || fx.invert > 0.01
            || fx.tint_strength > 0.01
            || fx.vignette > 0.01
        {
            for y in 0..h {
                let ny = (y as f32 - hf * 0.5) / (hf * 0.5);
                for x in 0..w {
                    let nx = (x as f32 - wf * 0.5) / (wf * 0.5);
                    let idx = (y * w + x) * 4;
                    let mut r = dst[idx] as f32 / 255.0 * fx.brightness;
                    let mut g = dst[idx + 1] as f32 / 255.0 * fx.brightness;
                    let mut b = dst[idx + 2] as f32 / 255.0 * fx.brightness;

                    if fx.tint_strength > 0.01 {
                        let t = fx.tint_strength;
                        r = r * (1.0 - t) + fx.tint_color[0] * t;
                        g = g * (1.0 - t) + fx.tint_color[1] * t;
                        b = b * (1.0 - t) + fx.tint_color[2] * t;
                    }
                    if fx.flash > 0.0 {
                        r += (1.0 - r) * fx.flash;
                        g += (1.0 - g) * fx.flash;
                        b += (1.0 - b) * fx.flash;
                    } else if fx.flash < 0.0 {
                        let k = 1.0 + fx.flash;
                        r *= k;
                        g *= k;
                        b *= k;
                    }
                    if fx.invert > 0.01 {
                        r = r * (1.0 - fx.invert) + (1.0 - r) * fx.invert;
                        g = g * (1.0 - fx.invert) + (1.0 - g) * fx.invert;
                        b = b * (1.0 - fx.invert) + (1.0 - b) * fx.invert;
                    }
                    if fx.vignette > 0.01 {
                        let d = (nx * nx + ny * ny).sqrt();
                        let vig = ((d - 0.65) * 1.8 * fx.vignette).clamp(0.0, 1.0);
                        let keep = 1.0 - vig;
                        r *= keep;
                        g *= keep;
                        b *= keep;
                    }

                    dst[idx] = to_u8(r);
                    dst[idx + 1] = to_u8(g);
                    dst[idx + 2] = to_u8(b);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_primitive(
    dst: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    radius_px: f32,
    view_c: f32,
    view_s: f32,
    flip_x: bool,
    prim: &DrawPrimitive,
) {
    let mut px_norm = prim.pos[0];
    let py_norm = prim.pos[1];
    if flip_x {
        px_norm = -px_norm;
    }
    let rx = px_norm * view_c - py_norm * view_s;
    let ry = px_norm * view_s + py_norm * view_c;
    let center_x = cx + rx * radius_px;
    let center_y = cy + ry * radius_px;

    let sx = (prim.size[0] * radius_px).max(1.0);
    let sy = (prim.size[1] * radius_px).max(1.0);
    let extent = sx.max(sy) * 1.3;

    let min_x = ((center_x - extent).floor() as isize).clamp(0, w as isize - 1) as usize;
    let max_x = ((center_x + extent).ceil() as isize).clamp(0, w as isize - 1) as usize;
    let min_y = ((center_y - extent).floor() as isize).clamp(0, h as isize - 1) as usize;
    let max_y = ((center_y + extent).ceil() as isize).clamp(0, h as isize - 1) as usize;

    let inv_rot = -(prim.rotation + view_s.atan2(view_c));
    let (ic, is) = (inv_rot.cos(), inv_rot.sin());
    let aa = (1.5 / sx.min(sy)).clamp(0.015, 0.2);

    for y in min_y..=max_y {
        let dy = y as f32 + 0.5 - center_y;
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - center_x;
            let lx = (dx * ic - dy * is) / sx;
            let ly = (dx * is + dy * ic) / sy;

            let cov = match prim.kind {
                PrimKind::Ring => {
                    let d = (lx * lx + ly * ly).sqrt();
                    let outer = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, d);
                    let inner = smoothstep(prim.param0 - aa, prim.param0 + aa, d);
                    let mut c = outer * inner;
                    if (prim.flags & 1) != 0 {
                        c = c.max(1.0 - smoothstep(0.18 - aa, 0.18 + aa, d));
                    }
                    c
                }
                PrimKind::HoldBar => {
                    let aspect = sy / sx;
                    let cy_clamped = (ly * aspect).clamp(-(aspect - 1.0).max(0.0), (aspect - 1.0).max(0.0));
                    let d = (lx * lx + (ly * aspect - cy_clamped).powi(2)).sqrt();
                    1.0 - smoothstep(1.0 - aa, 1.0 + aa, d)
                }
                PrimKind::Star => {
                    let r = (lx * lx + ly * ly).sqrt();
                    let a = ly.atan2(lx);
                    let star_r = 0.65 + 0.30 * (a * 5.0).cos();
                    let outer = 1.0 - smoothstep(star_r - aa, star_r + aa, r);
                    let inner = smoothstep(star_r * 0.45 - aa, star_r * 0.45 + aa, r);
                    outer * inner
                }
                PrimKind::Chevron => {
                    let d1 = dist_seg(lx, ly, -0.45, -0.68, 0.55, 0.0);
                    let d2 = dist_seg(lx, ly, -0.45, 0.68, 0.55, 0.0);
                    1.0 - smoothstep(0.18 - aa, 0.18 + aa, d1.min(d2))
                }
                PrimKind::TouchPetal => {
                    let d = (lx * lx + ly * ly).sqrt();
                    let ring = (1.0 - smoothstep(0.95 - aa, 0.95 + aa, d))
                        * smoothstep(0.55 - aa, 0.55 + aa, d);
                    let dot = 1.0 - smoothstep(0.16 - aa, 0.16 + aa, d);
                    ring.max(dot)
                }
                PrimKind::Arc => {
                    let d = (lx * lx + ly * ly).sqrt();
                    let ring = (1.0 - smoothstep(1.0 - aa, 1.0 + aa, d))
                        * smoothstep(0.92 - aa, 0.92 + aa, d);
                    let ang = ly.atan2(lx);
                    let rel = (ang - prim.param0).rem_euclid(TAU);
                    if rel <= prim.param1 { ring } else { 0.0 }
                }
                PrimKind::Burst => {
                    let d = (lx * lx + ly * ly).sqrt();
                    (-((d - 0.82).abs() * 9.0)).exp()
                }
                PrimKind::PadFill => {
                    let d = (lx * lx + ly * ly).sqrt();
                    1.0 - smoothstep(1.0 - aa, 1.0 + aa, d)
                }
                PrimKind::Quad => {
                    if lx.abs() <= 1.0 && ly.abs() <= 1.0 {
                        1.0
                    } else {
                        0.0
                    }
                }
            };

            let alpha = (cov * prim.color[3]).clamp(0.0, 1.0);
            if alpha > 0.004 {
                let idx = (y * w + x) * 4;
                let inv = 1.0 - alpha;
                dst[idx] = to_u8((dst[idx] as f32 / 255.0) * inv + prim.color[0] * alpha);
                dst[idx + 1] = to_u8((dst[idx + 1] as f32 / 255.0) * inv + prim.color[1] * alpha);
                dst[idx + 2] = to_u8((dst[idx + 2] as f32 / 255.0) * inv + prim.color[2] * alpha);
                dst[idx + 3] = 255;
            }
        }
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn dist_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}
