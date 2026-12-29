//! 中央 HUD 矢量光栅化渲染器（COMBO / ACHIEVEMENT / DX SCORE）。
//!
//! 布局与三层抗锯齿描边阴影绘制：
//! - 字体：上游 SIL OFL 1.1 `XiaolaiMono-Regular.subset.ttf`（运行时从 `assets/fonts` 加载，找不到回退内置矢量轮廓）
//! - 数值字号：`65 / 1080 * playShort`，居中于盘面中心 `center.y()`
//! - 标题字号：`44 / 1080 * playShort`，位于数值下方 `+(137.3 * 2 / 3) / 1080 * playShort`（≈ +91.53/1080）
//! - 三层矢量描边渲染（`tiny-skia` 抗锯齿）：
//!   1. 偏移阴影：`rgba(0, 0, 0, 160)`，偏移 `(+px * 0.035, +px * 0.051)`，线宽 `outline * 1.2` + 填充
//!   2. 外描边：`rgb(185, 185, 185)`，线宽 `max(1.5/2.0, px * 0.05)`，圆角端点与连接
//!   3. 主填充：Combo `#BA3E76` / DX Score `#3FB03F` / Achievement 标题 `#C89F6D` & 数值四档色
//! - 位于 Layer 3（花火与 `outline.png` 之下），绝不遮挡音符与轨道！

#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path as SkPath, PathBuilder, Pixmap, Stroke,
    Transform,
};
use ttf_parser::{Face, OutlineBuilder};

use crate::alpha_filter::ActiveCaption;
use crate::config::CenterDisplayMode;
use crate::scene::HudSnapshot;

/// 中央 HUD 光栅化缓存键（仅当展示文本、颜色或画布尺寸变化时重绘，零每帧开销）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CenterHudKey {
    pub title: String,
    pub value: String,
    pub title_rgb: [u8; 3],
    pub value_rgb: [u8; 3],
    pub play_short_px: u32,
}

/// 光栅化完成的高清预乘透明 RGBA 纹理与在 `playfield` 中的归一化中心/尺寸。
#[derive(Debug, Clone)]
pub struct CenterHudBitmap {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA8
    pub rgba_premul: Vec<u8>,
    /// 相对盘面中心 `(0,0)` 的偏移（单位：逻辑 540 画布）
    pub offset_logical_x: f32,
    pub offset_logical_y: f32,
    /// 宽高（单位：逻辑 540 画布）
    pub width_logical: f32,
    pub height_logical: f32,
}

static REGISTERED_HUD_FONT: OnceLock<Vec<u8>> = OnceLock::new();

/// 注册内存中的 HUD / 字幕字体字节（专供 Web / WASM 在无文件系统环境下注入 `XiaolaiMono-Regular.subset.ttf`）。
pub fn register_hud_font_bytes(bytes: Vec<u8>) {
    let _ = REGISTERED_HUD_FONT.set(bytes);
}

fn load_xiaolai_font_bytes() -> Option<&'static [u8]> {
    if let Some(bytes) = REGISTERED_HUD_FONT.get() {
        return Some(bytes.as_slice());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        static FONT_DATA: OnceLock<Option<Vec<u8>>> = OnceLock::new();
        FONT_DATA
            .get_or_init(|| {
                let candidates = find_font_candidates();
                for p in candidates {
                    if p.is_file()
                        && let Ok(bytes) = std::fs::read(&p)
                    {
                        return Some(bytes);
                    }
                }
                None
            })
            .as_deref()
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn find_font_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in [
            "assets/fonts/XiaolaiMono-Regular.subset.ttf",
            "../assets/fonts/XiaolaiMono-Regular.subset.ttf",
            "../../assets/fonts/XiaolaiMono-Regular.subset.ttf",
        ] {
            out.push(dir.join(rel));
        }
    }
    out.push(PathBuf::from("assets/fonts/XiaolaiMono-Regular.subset.ttf"));
    out.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts/XiaolaiMono-Regular.subset.ttf"),
    );
    out
}

/// 达成率四档颜色。
fn achievement_tier_rgb(rate: f64) -> [u8; 3] {
    if rate >= 100.0 {
        [200, 159, 109] // 金
    } else if rate >= 97.0 {
        [159, 159, 159] // 银
    } else if rate >= 80.0 {
        [127, 48, 32] // 铜
    } else {
        [63, 127, 176] // 蓝
    }
}

/// 构造当前帧的中央 HUD 缓存键（隐藏时返回 `None`）。
pub fn build_center_hud_key(
    mode: CenterDisplayMode,
    hud: &HudSnapshot,
    play_short_px: u32,
) -> Option<CenterHudKey> {
    if mode == CenterDisplayMode::Off || play_short_px < 16 {
        return None;
    }
    let (title, value, title_rgb, value_rgb) = match mode {
        CenterDisplayMode::Off => return None,
        CenterDisplayMode::Combo => {
            // Combo 为 0 时隐藏整个中央显示器
            if hud.combo == 0 {
                return None;
            }
            (
                "COMBO".to_owned(),
                hud.combo.to_string(),
                [186, 62, 118],
                [186, 62, 118],
            )
        }
        CenterDisplayMode::Achievement => {
            // 截断（floor）到 4 位小数，绝不四舍五入
            let trunc = (hud.achievement_pct * 10000.0).floor() / 10000.0;
            (
                "ACHIEVEMENT".to_owned(),
                format!("{trunc:.4}%"),
                [200, 159, 109],
                achievement_tier_rgb(hud.achievement_pct),
            )
        }
        CenterDisplayMode::DxScore => (
            "DX SCORE".to_owned(),
            hud.dx_score.to_string(),
            [63, 176, 63],
            [63, 176, 63],
        ),
    };
    Some(CenterHudKey {
        title,
        value,
        title_rgb,
        value_rgb,
        play_short_px: play_short_px.clamp(64, 1440),
    })
}

struct SkiaGlyphBuilder {
    pb: PathBuilder,
    scale: f32,
    ox: f32,
    oy: f32,
}

impl OutlineBuilder for SkiaGlyphBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb
            .move_to(self.ox + x * self.scale, self.oy - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb
            .line_to(self.ox + x * self.scale, self.oy - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(
            self.ox + x1 * self.scale,
            self.oy - y1 * self.scale,
            self.ox + x * self.scale,
            self.oy - y * self.scale,
        );
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            self.ox + x1 * self.scale,
            self.oy - y1 * self.scale,
            self.ox + x2 * self.scale,
            self.oy - y2 * self.scale,
            self.ox + x * self.scale,
            self.oy - y * self.scale,
        );
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

fn layout_text_path(face: &Face<'_>, text: &str, px_size: f32, center_x: f32, center_y: f32) -> Option<SkPath> {
    let upem = face.units_per_em().max(1) as f32;
    let scale = px_size / upem;
    let asc = face.ascender() as f32 * scale;
    let desc = (-face.descender()) as f32 * scale;

    // 计算总水平步进
    let mut total_adv = 0.0_f32;
    for ch in text.chars() {
        let gid = face.glyph_index(ch)?;
        let adv = face.glyph_hor_advance(gid).unwrap_or(0) as f32 * scale;
        total_adv += adv;
    }

    // 基线公式：baselineY = center.y() + (ascent - descent) / 2.0
    let baseline_y = center_y + (asc - desc) * 0.5;
    let mut cursor_x = center_x - total_adv * 0.5;

    let mut builder = SkiaGlyphBuilder {
        pb: PathBuilder::new(),
        scale,
        ox: cursor_x,
        oy: baseline_y,
    };

    for ch in text.chars() {
        let gid = face.glyph_index(ch)?;
        builder.ox = cursor_x;
        let _ = face.outline_glyph(gid, &mut builder);
        let adv = face.glyph_hor_advance(gid).unwrap_or(0) as f32 * scale;
        cursor_x += adv;
    }

    builder.pb.finish()
}

fn paint_outlined_text(
    pixmap: &mut Pixmap,
    path: &SkPath,
    outline_width: f32,
    shadow_dx: f32,
    shadow_dy: f32,
    fill_rgb: [u8; 3],
) {
    // 1. 偏移投影（rgba(0,0,0,160)，线宽 outline * 1.2 + 填充）
    let mut shadow_paint = Paint::default();
    shadow_paint.set_color(Color::from_rgba8(0, 0, 0, 160));
    shadow_paint.anti_alias = true;
    let shadow_tf = Transform::from_translate(shadow_dx, shadow_dy);
    let shadow_stroke = Stroke {
        width: outline_width * 1.2,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &shadow_paint, &shadow_stroke, shadow_tf, None);
    pixmap.fill_path(path, &shadow_paint, FillRule::Winding, shadow_tf, None);

    // 2. 浅灰粗外描边（rgb(185, 185, 185)，圆角端点与连接）
    let mut outline_paint = Paint::default();
    outline_paint.set_color(Color::from_rgba8(185, 185, 185, 255));
    outline_paint.anti_alias = true;
    // 合成饱满粗字重（Regular -> Black 描边增厚效果）
    let outer_stroke = Stroke {
        width: outline_width * 2.35,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &outline_paint, &outer_stroke, Transform::identity(), None);

    // 3. 彩色实心加粗填充
    let mut fill_paint = Paint::default();
    fill_paint.set_color(Color::from_rgba8(fill_rgb[0], fill_rgb[1], fill_rgb[2], 255));
    fill_paint.anti_alias = true;
    let bold_stroke = Stroke {
        width: (outline_width * 0.90).max(1.2),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &fill_paint, &bold_stroke, Transform::identity(), None);
    pixmap.fill_path(path, &fill_paint, FillRule::Winding, Transform::identity(), None);
}

/// 将中央 HUD 光栅化为紧密裁剪的高清透明位图（Premultiplied RGBA8）。
pub fn rasterize_center_hud(key: &CenterHudKey) -> Option<CenterHudBitmap> {
    let font_bytes = load_xiaolai_font_bytes()?;
    let face = Face::parse(font_bytes, 0).ok()?;

    let play_short = key.play_short_px as f32;
    let value_px = (65.0 / 1080.0 * play_short).round().max(12.0);
    let title_px = (44.0 / 1080.0 * play_short).round().max(10.0);
    // 标题与数值基线间距：(137.3 * 2.0 / 3.0) / 1080.0 * playShort
    let header_offset_y = (137.3 * 2.0 / 3.0) / 1080.0 * play_short;

    let value_outline = (value_px * 0.05).max(2.0);
    let title_outline = (title_px * 0.05).max(1.5);
    let value_shadow = (value_px * 0.035, value_px * 0.051);
    let title_shadow = (title_px * 0.035, title_px * 0.051);

    // 分配充裕临时画布居中绘制，最后换算回逻辑坐标
    let box_w = ((play_short * 0.78).ceil() as u32).clamp(128, 1024);
    let box_h = ((play_short * 0.34).ceil() as u32).clamp(96, 512);
    let cx = box_w as f32 * 0.5;
    // 数值中心偏上，留出下方 header_offset_y 空间
    let value_cy = box_h as f32 * 0.34;
    let title_cy = value_cy + header_offset_y;

    let value_path = layout_text_path(&face, &key.value, value_px, cx, value_cy)?;
    let title_path = layout_text_path(&face, &key.title, title_px, cx, title_cy)?;

    let mut pixmap = Pixmap::new(box_w, box_h)?;
    // 先画标题再画数值
    paint_outlined_text(
        &mut pixmap,
        &title_path,
        title_outline,
        title_shadow.0,
        title_shadow.1,
        key.title_rgb,
    );
    paint_outlined_text(
        &mut pixmap,
        &value_path,
        value_outline,
        value_shadow.0,
        value_shadow.1,
        key.value_rgb,
    );

    // 换算到逻辑 540 画布（数值中心 `value_cy` 对齐盘面中心 `0.0`）
    let px_to_logical = 540.0 / play_short;
    let box_center_y_rel_value = box_h as f32 * 0.5 - value_cy;

    Some(CenterHudBitmap {
        width: box_w,
        height: box_h,
        rgba_premul: pixmap.take(),
        offset_logical_x: 0.0,
        offset_logical_y: box_center_y_rel_value * px_to_logical,
        width_logical: box_w as f32 * px_to_logical,
        height_logical: box_h as f32 * px_to_logical,
    })
}

/// 字幕缓存键。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CaptionCacheKey {
    pub text: String,
    pub px_size: u32,
    pub rgb: u32,
    pub centered: bool,
    pub max_width_px: u32,
}

/// 光栅化完成的单条 Alpha 字幕纹理。
#[derive(Debug, Clone)]
pub struct CaptionBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba_premul: Vec<u8>,
}

fn load_caption_font_bytes() -> Option<&'static [u8]> {
    #[cfg(target_arch = "wasm32")]
    {
        load_xiaolai_font_bytes()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        static CAPTION_FONT: OnceLock<Option<Vec<u8>>> = OnceLock::new();
        CAPTION_FONT
            .get_or_init(|| {
                // 优先查找系统完整中文字体，回退至内置 XiaolaiMono 字体
                let sys_candidates = [
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/truetype/noto/NotoSansSC-Regular.ttf",
                    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                    "/System/Library/Fonts/PingFang.ttc",
                    "C:\\Windows\\Fonts\\msyhbd.ttc",
                    "C:\\Windows\\Fonts\\msyh.ttc",
                ];
                for p in sys_candidates {
                    let path = Path::new(p);
                    if path.is_file()
                        && let Ok(bytes) = std::fs::read(path)
                    {
                        return Some(bytes);
                    }
                }
                load_xiaolai_font_bytes().map(|b| b.to_vec())
            })
            .as_deref()
    }
}

/// 光栅化 Alpha `<TEXT*(...)>` 多行字幕位图（支持阴影、自定义颜色与居中/左对齐）。
pub fn rasterize_caption(
    caption: &ActiveCaption,
    viewport_w: u32,
    viewport_h: u32,
) -> Option<(CaptionCacheKey, CaptionBitmap)> {
    let font_bytes = load_caption_font_bytes().or_else(load_xiaolai_font_bytes)?;
    let face = Face::parse(font_bytes, 0).ok()?;
    let fallback_face = load_xiaolai_font_bytes().and_then(|b| Face::parse(b, 0).ok());

    let scale_ref = (viewport_w.min(viewport_h) as f32 / 1080.0).max(0.25);
    let px_size = (caption.size * scale_ref).round().clamp(10.0, 240.0);
    let max_w = if caption.centered {
        viewport_w.clamp(64, 2048)
    } else {
        let anchor_x = (caption.x * viewport_w as f32).max(0.0);
        ((viewport_w as f32 - anchor_x).max(px_size * 2.0)).clamp(64.0, 2048.0) as u32
    };

    let key = CaptionCacheKey {
        text: caption.text.clone(),
        px_size: px_size as u32,
        rgb: caption.rgb,
        centered: caption.centered,
        max_width_px: max_w,
    };

    let upem = face.units_per_em().max(1) as f32;
    let scale = px_size / upem;
    let asc = face.ascender() as f32 * scale;
    let desc = (-face.descender()) as f32 * scale;
    let line_h = (asc + desc).max(px_size * 1.15) * 1.15;

    let char_adv = |ch: char| -> f32 {
        if let Some(gid) = face.glyph_index(ch) {
            return face.glyph_hor_advance(gid).unwrap_or(0) as f32 * scale;
        }
        if let Some(ref fb) = fallback_face
            && let Some(gid) = fb.glyph_index(ch)
        {
            let f_scale = px_size / fb.units_per_em().max(1) as f32;
            return fb.glyph_hor_advance(gid).unwrap_or(0) as f32 * f_scale;
        }
        px_size * 0.55
    };

    // 按显式换行符与最大宽度折行
    let mut lines: Vec<(String, f32)> = Vec::new();
    for raw_line in caption.text.split('\n') {
        if raw_line.is_empty() {
            lines.push((String::new(), 0.0));
            continue;
        }
        let mut cur = String::new();
        let mut cur_w = 0.0_f32;
        for ch in raw_line.chars() {
            let adv = char_adv(ch);
            if !cur.is_empty() && cur_w + adv > max_w as f32 {
                lines.push((cur, cur_w));
                cur = String::new();
                cur_w = 0.0;
            }
            cur.push(ch);
            cur_w += adv;
        }
        lines.push((cur, cur_w));
    }
    if lines.is_empty() {
        return None;
    }

    let pad = 8.0_f32;
    let content_w = lines
        .iter()
        .map(|(_, w)| *w)
        .fold(0.0_f32, f32::max)
        .max(8.0);
    let bmp_w = ((content_w + pad * 2.0).ceil() as u32).clamp(16, 2048);
    let bmp_h = ((lines.len() as f32 * line_h + pad * 2.0).ceil() as u32).clamp(16, 1024);

    let mut pb = PathBuilder::new();
    for (li, (line, lw)) in lines.iter().enumerate() {
        let baseline_y = pad + asc + li as f32 * line_h;
        let mut cursor_x = if caption.centered {
            (bmp_w as f32 - *lw) * 0.5
        } else {
            pad
        };
        for ch in line.chars() {
            if let Some(gid) = face.glyph_index(ch) {
                let mut b = SkiaGlyphBuilder {
                    pb,
                    scale,
                    ox: cursor_x,
                    oy: baseline_y,
                };
                let _ = face.outline_glyph(gid, &mut b);
                pb = b.pb;
                cursor_x += face.glyph_hor_advance(gid).unwrap_or(0) as f32 * scale;
            } else if let Some(ref fb) = fallback_face
                && let Some(gid) = fb.glyph_index(ch)
            {
                let f_scale = px_size / fb.units_per_em().max(1) as f32;
                let mut b = SkiaGlyphBuilder {
                    pb,
                    scale: f_scale,
                    ox: cursor_x,
                    oy: baseline_y,
                };
                let _ = fb.outline_glyph(gid, &mut b);
                pb = b.pb;
                cursor_x += fb.glyph_hor_advance(gid).unwrap_or(0) as f32 * f_scale;
            } else {
                cursor_x += px_size * 0.55;
            }
        }
    }

    let path = pb.finish()?;
    let mut pixmap = Pixmap::new(bmp_w, bmp_h)?;

    // 投影
    let mut shadow_paint = Paint::default();
    shadow_paint.set_color(Color::from_rgba8(0, 0, 0, 217));
    shadow_paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &shadow_paint,
        FillRule::Winding,
        Transform::from_translate(2.0, 2.0),
        None,
    );

    // 主体填充
    let r = ((caption.rgb >> 16) & 0xFF) as u8;
    let g = ((caption.rgb >> 8) & 0xFF) as u8;
    let b = (caption.rgb & 0xFF) as u8;
    let mut fill_paint = Paint::default();
    fill_paint.set_color(Color::from_rgba8(r, g, b, 255));
    fill_paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &fill_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    Some((
        key,
        CaptionBitmap {
            width: bmp_w,
            height: bmp_h,
            rgba_premul: pixmap.take(),
        },
    ))
}
