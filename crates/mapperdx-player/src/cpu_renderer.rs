//! 纯 Rust 纹理精灵软件回退合成器（直接采样真实 `SkinAtlas` PNG 贴图，无代码假绘）。

use crate::scene::{FrameScene, SpriteDraw};
use crate::skin::SkinAtlas;

/// 软件纹理精灵渲染器（仅在无 GPU 适配器时作为无头导出回退使用）。
#[derive(Debug, Clone)]
pub struct CpuChartRenderer {
    atlas: SkinAtlas,
}

impl CpuChartRenderer {
    pub fn new(atlas: SkinAtlas) -> Self {
        Self { atlas }
    }

    pub fn render_to_rgba(&self, width: u32, height: u32, scene: &FrameScene, dst: &mut Vec<u8>) {
        let w = width.max(1) as usize;
        let h = height.max(1) as usize;
        dst.resize(w * h * 4, 0);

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
        let radius_px = wf.min(hf) * 0.44 * scene.post_effects.zoom;
        let cx =
            wf * 0.5 + (scene.post_effects.move_xy[0] + scene.post_effects.shake_xy[0]) * radius_px;
        let cy =
            hf * 0.5 + (scene.post_effects.move_xy[1] + scene.post_effects.shake_xy[1]) * radius_px;
        let rot = scene.post_effects.rotate_deg.to_radians();
        let (rc, rs) = (rot.cos(), rot.sin());
        let flip_x = scene.post_effects.flip_x;

        for sp in &scene.sprites {
            blit_sprite(dst, w, h, cx, cy, radius_px, rc, rs, flip_x, &self.atlas, sp);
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
    radius_px: f32,
    view_c: f32,
    view_s: f32,
    flip_x: bool,
    atlas: &SkinAtlas,
    sp: &SpriteDraw,
) {
    let entry = atlas.entry(sp.sprite);
    let mut px_norm = sp.pos[0];
    let py_norm = sp.pos[1];
    if flip_x {
        px_norm = -px_norm;
    }
    let rx = px_norm * view_c - py_norm * view_s;
    let ry = px_norm * view_s + py_norm * view_c;
    let center_x = cx + rx * radius_px;
    let center_y = cy + ry * radius_px;

    let sx = (sp.half_size[0] * radius_px).max(1.0);
    let sy = (sp.half_size[1] * radius_px).max(1.0);
    let ext = (sx * sx + sy * sy).sqrt() + 1.0;

    let min_x = ((center_x - ext).floor() as isize).clamp(0, w as isize - 1) as usize;
    let max_x = ((center_x + ext).ceil() as isize).clamp(0, w as isize - 1) as usize;
    let min_y = ((center_y - ext).floor() as isize).clamp(0, h as isize - 1) as usize;
    let max_y = ((center_y + ext).ceil() as isize).clamp(0, h as isize - 1) as usize;

    let inv_rot = -(sp.rotation + view_s.atan2(view_c));
    let (ic, is) = (inv_rot.cos(), inv_rot.sin());

    let u0 = entry.u0 + (entry.u1 - entry.u0) * sp.uv_sub[0];
    let v0 = entry.v0 + (entry.v1 - entry.v0) * sp.uv_sub[1];
    let u1 = entry.u0 + (entry.u1 - entry.u0) * sp.uv_sub[2];
    let v1 = entry.v0 + (entry.v1 - entry.v0) * sp.uv_sub[3];
    let aw = atlas.width as f32;
    let ah = atlas.height as f32;
    let circle_mask = (sp.flags & 1) != 0;

    for y in min_y..=max_y {
        let dy = y as f32 + 0.5 - center_y;
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - center_x;
            let lx = (dx * ic - dy * is) / sx;
            let ly = (dx * is + dy * ic) / sy;
            if lx.abs() > 1.0 || ly.abs() > 1.0 {
                continue;
            }
            if circle_mask && (lx * lx + ly * ly) > 1.0 {
                continue;
            }
            let u = u0 + (u1 - u0) * (lx * 0.5 + 0.5);
            let v = v0 + (v1 - v0) * (ly * 0.5 + 0.5);
            let tx = ((u * aw) as usize).min(atlas.width as usize - 1);
            let ty = ((v * ah) as usize).min(atlas.height as usize - 1);
            let toff = (ty * atlas.width as usize + tx) * 4;
            let ta = (atlas.pixels[toff + 3] as f32 / 255.0) * sp.tint[3];
            if ta <= 0.004 {
                continue;
            }
            let sr = (atlas.pixels[toff] as f32 / 255.0) * sp.tint[0];
            let sg = (atlas.pixels[toff + 1] as f32 / 255.0) * sp.tint[1];
            let sb = (atlas.pixels[toff + 2] as f32 / 255.0) * sp.tint[2];
            let inv = 1.0 - ta;
            let off = (y * w + x) * 4;
            dst[off] = to_u8((dst[off] as f32 / 255.0) * inv + sr * ta);
            dst[off + 1] = to_u8((dst[off + 1] as f32 / 255.0) * inv + sg * ta);
            dst[off + 2] = to_u8((dst[off + 2] as f32 / 255.0) * inv + sb * ta);
            dst[off + 3] = 255;
        }
    }
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}
