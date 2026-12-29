//! 轻量级高 DPI 矢量图标（零额外 `resvg` 依赖，通过 `nsh_core::canvas` 精确绘制）。

use nsh_core::canvas::{LineCap, LineJoin};
use nsh_core::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Chart,
    Metadata,
    Diagnostics,
    Tools,
    Play,
    Pause,
    Stop,
    Video,
    Settings,
    Folder,
    Save,
    Music,
    SidebarToggle,
    BottomToggle,
    Close,
}

/// 绘制 crisp `size x size` 线性矢量图标，自动跟随动态颜色闭包。
pub fn icon(
    kind: IconKind,
    size: f32,
    color_fn: impl Fn() -> Hsla + 'static,
) -> impl IntoElement {
    canvas(move || {
        let col = color_fn();
        let s = size;
        let p = Painter::new()
            .stroke_color(col)
            .fill_color(col)
            .line_width((s * 0.105).clamp(1.2, 2.0))
            .line_cap(LineCap::Round)
            .line_join(LineJoin::Round);

        match kind {
            IconKind::Chart => p
                .begin_path()
                .move_to(s * 0.22, s * 0.15)
                .line_to(s * 0.62, s * 0.15)
                .line_to(s * 0.80, s * 0.33)
                .line_to(s * 0.80, s * 0.85)
                .line_to(s * 0.22, s * 0.85)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(s * 0.35, s * 0.50)
                .line_to(s * 0.66, s * 0.50)
                .move_to(s * 0.35, s * 0.68)
                .line_to(s * 0.58, s * 0.68)
                .stroke(),

            IconKind::Metadata => p
                .begin_path()
                .move_to(s * 0.18, s * 0.26)
                .line_to(s * 0.82, s * 0.26)
                .move_to(s * 0.18, s * 0.50)
                .line_to(s * 0.82, s * 0.50)
                .move_to(s * 0.18, s * 0.74)
                .line_to(s * 0.58, s * 0.74)
                .stroke(),

            IconKind::Diagnostics => p
                .begin_path()
                .move_to(s * 0.50, s * 0.15)
                .line_to(s * 0.86, s * 0.80)
                .line_to(s * 0.14, s * 0.80)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(s * 0.50, s * 0.40)
                .line_to(s * 0.50, s * 0.58)
                .move_to(s * 0.50, s * 0.69)
                .line_to(s * 0.50, s * 0.70)
                .stroke(),

            IconKind::Tools => p
                .begin_path()
                .move_to(s * 0.22, s * 0.32)
                .line_to(s * 0.78, s * 0.32)
                .move_to(s * 0.22, s * 0.68)
                .line_to(s * 0.78, s * 0.68)
                .stroke()
                .begin_path()
                .arc(s * 0.38, s * 0.32, s * 0.11, 0.0, std::f32::consts::TAU)
                .fill()
                .begin_path()
                .arc(s * 0.64, s * 0.68, s * 0.11, 0.0, std::f32::consts::TAU)
                .fill(),

            IconKind::Play => p
                .begin_path()
                .move_to(s * 0.28, s * 0.18)
                .line_to(s * 0.82, s * 0.50)
                .line_to(s * 0.28, s * 0.82)
                .close_path()
                .fill(),

            IconKind::Pause => p
                .fill_rect(s * 0.24, s * 0.20, s * 0.18, s * 0.60)
                .fill_rect(s * 0.58, s * 0.20, s * 0.18, s * 0.60),

            IconKind::Stop => p.fill_rect(s * 0.24, s * 0.24, s * 0.52, s * 0.52),

            IconKind::Video => p
                .begin_path()
                .move_to(s * 0.14, s * 0.28)
                .line_to(s * 0.64, s * 0.28)
                .line_to(s * 0.64, s * 0.72)
                .line_to(s * 0.14, s * 0.72)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(s * 0.64, s * 0.44)
                .line_to(s * 0.88, s * 0.30)
                .line_to(s * 0.88, s * 0.70)
                .line_to(s * 0.64, s * 0.56)
                .stroke(),

            IconKind::Settings => {
                // 8 齿精细几何齿轮外轮廓 + 内轴孔
                let cx = s * 0.50;
                let cy = s * 0.50;
                let r_outer = s * 0.42;
                let r_root = s * 0.31;
                let r_hole = s * 0.145;
                let teeth = 8usize;
                let step = std::f32::consts::TAU / teeth as f32;
                let mut gear = p.begin_path();
                for i in 0..teeth {
                    let base = i as f32 * step - std::f32::consts::FRAC_PI_2;
                    let a0 = base - step * 0.28;
                    let a1 = base - step * 0.15;
                    let a2 = base + step * 0.15;
                    let a3 = base + step * 0.28;
                    let (x0, y0) = (cx + a0.cos() * r_root, cy + a0.sin() * r_root);
                    let (x1, y1) = (cx + a1.cos() * r_outer, cy + a1.sin() * r_outer);
                    let (x2, y2) = (cx + a2.cos() * r_outer, cy + a2.sin() * r_outer);
                    let (x3, y3) = (cx + a3.cos() * r_root, cy + a3.sin() * r_root);
                    if i == 0 {
                        gear = gear.move_to(x0, y0);
                    } else {
                        gear = gear.line_to(x0, y0);
                    }
                    gear = gear.line_to(x1, y1).line_to(x2, y2).line_to(x3, y3);
                }
                gear.close_path()
                    .stroke()
                    .begin_path()
                    .arc(cx, cy, r_hole, 0.0, std::f32::consts::TAU)
                    .stroke()
            }

            IconKind::Folder => p
                .begin_path()
                .move_to(s * 0.14, s * 0.26)
                .line_to(s * 0.42, s * 0.26)
                .line_to(s * 0.50, s * 0.36)
                .line_to(s * 0.86, s * 0.36)
                .line_to(s * 0.86, s * 0.78)
                .line_to(s * 0.14, s * 0.78)
                .close_path()
                .stroke(),

            IconKind::Save => p
                .begin_path()
                .move_to(s * 0.18, s * 0.18)
                .line_to(s * 0.70, s * 0.18)
                .line_to(s * 0.82, s * 0.30)
                .line_to(s * 0.82, s * 0.82)
                .line_to(s * 0.18, s * 0.82)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(s * 0.32, s * 0.18)
                .line_to(s * 0.32, s * 0.42)
                .line_to(s * 0.64, s * 0.42)
                .line_to(s * 0.64, s * 0.18)
                .stroke(),

            IconKind::Music => p
                .begin_path()
                .move_to(s * 0.38, s * 0.72)
                .line_to(s * 0.38, s * 0.24)
                .line_to(s * 0.78, s * 0.18)
                .line_to(s * 0.78, s * 0.64)
                .stroke()
                .begin_path()
                .arc(s * 0.30, s * 0.74, s * 0.10, 0.0, std::f32::consts::TAU)
                .fill()
                .begin_path()
                .arc(s * 0.70, s * 0.66, s * 0.10, 0.0, std::f32::consts::TAU)
                .fill(),

            IconKind::SidebarToggle => p
                .begin_path()
                .move_to(s * 0.16, s * 0.20)
                .line_to(s * 0.84, s * 0.20)
                .line_to(s * 0.84, s * 0.80)
                .line_to(s * 0.16, s * 0.80)
                .close_path()
                .move_to(s * 0.40, s * 0.20)
                .line_to(s * 0.40, s * 0.80)
                .stroke(),

            IconKind::BottomToggle => p
                .begin_path()
                .move_to(s * 0.16, s * 0.20)
                .line_to(s * 0.84, s * 0.20)
                .line_to(s * 0.84, s * 0.80)
                .line_to(s * 0.16, s * 0.80)
                .close_path()
                .move_to(s * 0.16, s * 0.58)
                .line_to(s * 0.84, s * 0.58)
                .stroke(),

            IconKind::Close => p
                .begin_path()
                .move_to(s * 0.24, s * 0.24)
                .line_to(s * 0.76, s * 0.76)
                .move_to(s * 0.76, s * 0.24)
                .line_to(s * 0.24, s * 0.76)
                .stroke(),
        }
    })
    .w(px(size))
    .h(px(size))
}
