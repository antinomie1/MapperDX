//! 纯 Rust 纹理精灵软件回退合成器（仅在无 GPU 适配器时作为无头导出回退使用）。

use std::sync::Arc;

use crate::scene::{FrameScene, SpriteDraw};
use crate::skin::SkinAtlas;

#[derive(Debug, Clone)]
pub struct CpuChartRenderer {
    atlas: Arc<SkinAtlas>,
}

impl CpuChartRenderer {
    pub fn new(atlas: Arc<SkinAtlas>) -> Self {
        Self { atlas }
    }

    pub fn render_to_rgba(&self, width: u32, height: u32, scene: &FrameScene, dst: &mut Vec<u8>) {
        let w = width.max(1) as usize;
        let h = height.max(1) as usize;
        dst.resize(w * h * 4, 0);
        for px in dst.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[0, 0, 0, 255]);
        }

        let wf = w as f32;
        let hf = h as f32;
        let play_side = wf.min(hf) * scene.layout_square_scale;
        let logical_to_px = play_side / 540.0;
        let cx = wf * 0.5;
        let cy = hf * 0.5;

        for sp in &scene.backdrop_sprites {
            blit_sprite(dst, w, h, cx, cy, logical_to_px, &self.atlas, sp);
        }
        for sp in &scene.sprites {
            blit_sprite(dst, w, h, cx, cy, logical_to_px, &self.atlas, sp);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_sprite(
    dst: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    scale: f32,
    atlas: &SkinAtlas,
    sp: &SpriteDraw,
) {
    let entry = atlas.entry(sp.sprite);
    let (lw, lh) = if sp.width < 0.0 {
        let s = -sp.width;
        (entry.source_width * s, entry.source_height * s)
    } else if sp.height <= 0.0 {
        (sp.width, sp.width / entry.aspect().max(0.05))
    } else {
        (sp.width, sp.height)
    };
    let center_x = cx + sp.cx * scale;
    let center_y = cy + sp.cy * scale;
    let hx = (lw * 0.5 * scale).max(1.0);
    let hy = (lh * 0.5 * scale).max(1.0);
    let ext = (hx * hx + hy * hy).sqrt() + 1.0;

    let min_x = ((center_x - ext).floor() as isize).clamp(0, w as isize - 1) as usize;
    let max_x = ((center_x + ext).ceil() as isize).clamp(0, w as isize - 1) as usize;
    let min_y = ((center_y - ext).floor() as isize).clamp(0, h as isize - 1) as usize;
    let max_y = ((center_y + ext).ceil() as isize).clamp(0, h as isize - 1) as usize;

    let inv_rot = -sp.rot_deg.to_radians();
    let (ic, is) = (inv_rot.cos(), inv_rot.sin());
    let u0 = entry.u0 + (entry.u1 - entry.u0) * sp.sub_uv[0];
    let v0 = entry.v0 + (entry.v1 - entry.v0) * sp.sub_uv[1];
    let u1 = entry.u0 + (entry.u1 - entry.u0) * sp.sub_uv[2];
    let v1 = entry.v0 + (entry.v1 - entry.v0) * sp.sub_uv[3];
    let aw = atlas.width as f32;
    let ah = atlas.height as f32;

    for y in min_y..=max_y {
        let dy = y as f32 + 0.5 - center_y;
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - center_x;
            let lx = (dx * ic - dy * is) / hx;
            let ly = (dx * is + dy * ic) / hy;
            if lx.abs() > 1.0 || ly.abs() > 1.0 {
                continue;
            }
            let u = u0 + (u1 - u0) * (lx * 0.5 + 0.5);
            let v = v0 + (v1 - v0) * (ly * 0.5 + 0.5);
            let tx = ((u * aw) as usize).min(atlas.width as usize - 1);
            let ty = ((v * ah) as usize).min(atlas.height as usize - 1);
            let toff = (ty * atlas.width as usize + tx) * 4;
            // atlas 为 premultiplied RGBA8
            let ta = (atlas.pixels[toff + 3] as f32 / 255.0) * sp.opacity;
            if ta <= 0.004 {
                continue;
            }
            let sr = (atlas.pixels[toff] as f32 / 255.0) * sp.opacity;
            let sg = (atlas.pixels[toff + 1] as f32 / 255.0) * sp.opacity;
            let sb = (atlas.pixels[toff + 2] as f32 / 255.0) * sp.opacity;
            let inv = 1.0 - ta;
            let off = (y * w + x) * 4;
            dst[off] = to_u8((dst[off] as f32 / 255.0) * inv + sr);
            dst[off + 1] = to_u8((dst[off + 1] as f32 / 255.0) * inv + sg);
            dst[off + 2] = to_u8((dst[off + 2] as f32 / 255.0) * inv + sb);
            dst[off + 3] = 255;
        }
    }
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}
