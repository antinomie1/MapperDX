//! 交互式频谱图 + 波形包络 + 节拍网格 + 音符标记 + 播放头时间轴画布（基于 `nsh_core::canvas`）。

use mapperdx_simai::NoteKind;
use nsh_core::{Bounds, Points, prelude::*};

use crate::state::AppStore;
use crate::theme::hex;

/// 绘制并响应点击定位的时间轴画布视图。
pub fn timeline_canvas(store: AppStore) -> impl IntoElement {
    let width = signal(640.0_f32);
    let height = signal(132.0_f32);

    view()
        .flex_1()
        .min_h(px(120.0))
        .relative()
        .on_layout(move |b: &Bounds<Points>| {
            width.set(b.size.width.0.max(64.0));
            height.set(b.size.height.0.max(80.0));
        })
        .on_press_down(move |ev: &PressEvent| {
            let w = width.get_untracked().max(1.0);
            let dur = store.duration_sec.get_untracked().max(1.0);
            let zoom = store.timeline_zoom.get_untracked().clamp(1.0, 16.0);
            let cur = store.playhead_sec.get_untracked();
            let window_sec = dur / zoom as f64;
            let view_start = (cur - window_sec * 0.25)
                .clamp(0.0, (dur - window_sec).max(0.0));
            let frac = (ev.position.x.0 / w).clamp(0.0, 1.0) as f64;
            store.seek(view_start + frac * window_sec);
        })
        .child(
            canvas(move || {
                let w = width.get();
                let h = height.get();
                let pal = store.palette();
                let dur = store.duration_sec.get().max(1.0);
                let cur = store.playhead_sec.get();
                let zoom = store.timeline_zoom.get().clamp(1.0, 16.0);
                let spec = store.spectrogram.get();
                let prepared = store.prepared_chart.get();
                let muri = store.muri_report.get();
                let loop_rng = store.loop_range.get();

                let window_sec = dur / zoom as f64;
                let view_start = (cur - window_sec * 0.25)
                    .clamp(0.0, (dur - window_sec).max(0.0));
                let view_end = view_start + window_sec;
                let time_to_x = |t: f64| -> f32 {
                    (((t - view_start) / window_sec.max(1e-4)) as f32) * w
                };

                let mut p = Painter::new()
                    .fill_color(pal.bg_input)
                    .fill_rect(0.0, 0.0, w, h);

                let ruler_h = 20.0_f32;
                let spec_y = ruler_h;
                let spec_h = (h - ruler_h - 24.0).max(32.0);
                let note_lane_y = spec_y + spec_h;

                // 1. 频谱热力柱与波形包络（音频已加载时绘制真实 FFT 频谱与振幅，未加载时绘制节拍参考网格）
                if let Some(sp) = &spec {
                    let cols = sp.width as usize;
                    let rows = sp.height as usize;
                    let sample_cols = ((w / 4.0).ceil() as usize).clamp(32, 240);
                    let col_w = w / sample_cols as f32;
                    let band_rows = 8usize;
                    let band_h = spec_h / band_rows as f32;

                    for sc in 0..sample_cols {
                        let t = view_start + ((sc as f64 + 0.5) / sample_cols as f64) * window_sec;
                        let src_col = ((t / sp.duration_sec.max(1e-4)) * cols as f64)
                            .floor() as isize;
                        if src_col < 0 || src_col >= cols as isize {
                            continue;
                        }
                        let c_idx = src_col as usize;
                        let x = sc as f32 * col_w;

                        // 分层频谱块
                        for br in 0..band_rows {
                            let src_row = (br * rows) / band_rows;
                            let px_off = (src_row * cols + c_idx) * 4;
                            if px_off + 3 < sp.pixels_rgba.len() {
                                let r = sp.pixels_rgba[px_off] as f32 / 255.0;
                                let g = sp.pixels_rgba[px_off + 1] as f32 / 255.0;
                                let b = sp.pixels_rgba[px_off + 2] as f32 / 255.0;
                                p = p
                                    .fill_color(Hsla::from(nsh_core::Rgba { r, g, b, a: 0.72 }))
                                    .fill_rect(x, spec_y + br as f32 * band_h, col_w + 0.5, band_h + 0.5);
                            }
                        }

                        // 叠加波形振幅中轴线
                        let (mn, mx) = sp.waveform_peaks[c_idx];
                        let mid_y = spec_y + spec_h * 0.5;
                        let y_top = mid_y - mx.abs() * spec_h * 0.44;
                        let y_bot = mid_y + mn.abs() * spec_h * 0.44;
                        p = p
                            .fill_color(Hsla::from(nsh_core::Rgba {
                                r: 0.42,
                                g: 0.85,
                                b: 1.0,
                                a: 0.52,
                            }))
                            .fill_rect(x, y_top, col_w.max(1.2), (y_bot - y_top).max(1.0));
                    }
                } else {
                    // 未加载音频时的整洁提示与参考线
                    p = p
                        .stroke_color(pal.border)
                        .line_width(1.0)
                        .begin_path()
                        .move_to(0.0, spec_y + spec_h * 0.5)
                        .line_to(w, spec_y + spec_h * 0.5)
                        .stroke();
                }

                // 2. 顶部时间标尺与每秒主刻度
                p = p.fill_color(pal.bg_panel).fill_rect(0.0, 0.0, w, ruler_h);
                let step_sec = if window_sec <= 8.0 {
                    0.5
                } else if window_sec <= 25.0 {
                    1.0
                } else if window_sec <= 80.0 {
                    5.0
                } else {
                    10.0
                };
                let first_tick = (view_start / step_sec).floor() * step_sec;
                let mut tick = first_tick;
                while tick <= view_end + 1e-3 {
                    let x = time_to_x(tick);
                    if x >= 0.0 && x <= w {
                        p = p
                            .stroke_color(pal.border)
                            .line_width(1.0)
                            .begin_path()
                            .move_to(x, ruler_h - 6.0)
                            .line_to(x, h)
                            .stroke()
                            .fill_color(pal.text_muted)
                            .font("10px monospace")
                            .fill_text(&format!("{tick:.1}s"), x + 3.0, 13.0);
                    }
                    tick += step_sec;
                }

                // 3. A-B 循环/导出区间高亮
                if let Some((a, b)) = loop_rng {
                    let xa = time_to_x(a).clamp(0.0, w);
                    let xb = time_to_x(b).clamp(0.0, w);
                    if xb > xa + 1.0 {
                        p = p
                            .fill_color(Hsla::from(nsh_core::Rgba {
                                r: 0.25,
                                g: 0.72,
                                b: 0.98,
                                a: 0.16,
                            }))
                            .fill_rect(xa, ruler_h, xb - xa, h - ruler_h);
                    }
                }

                // 4. 底部音符轨道标记（区分 Tap / Hold / Slide / Touch / Break）
                p = p
                    .fill_color(pal.bg_elevated)
                    .fill_rect(0.0, note_lane_y, w, h - note_lane_y);
                for note in &prepared.chart.notes {
                    if note.end_time_sec() < view_start || note.time_sec > view_end {
                        continue;
                    }
                    let x = time_to_x(note.time_sec);
                    let col = if note.is_break {
                        hex(0xFF5A24)
                    } else {
                        match note.kind {
                            NoteKind::Tap => hex(0xFF57AC),
                            NoteKind::Hold => hex(0xFF7EC0),
                            NoteKind::Slide => hex(0x38D9FF),
                            NoteKind::Touch | NoteKind::TouchHold => hex(0x4EE6B0),
                            NoteKind::NoiseZone => hex(0xF03848),
                        }
                    };
                    let note_w = ((note.end_time_sec() - note.time_sec) / window_sec * w as f64)
                        .max(2.5) as f32;
                    let y = note_lane_y + 4.0;
                    p = p.fill_color(col).fill_rect(x, y, note_w, 12.0);
                }

                // 5. 无理告警红/黄竖标
                for md in &muri.diagnostics {
                    if md.time_sec < view_start || md.time_sec > view_end {
                        continue;
                    }
                    let x = time_to_x(md.time_sec);
                    p = p
                        .fill_color(pal.danger)
                        .fill_rect(x - 1.0, ruler_h, 2.5, 8.0);
                }

                // 6. 当前播放头竖线
                let px_head = time_to_x(cur).clamp(0.0, w);
                p = p
                    .stroke_color(hex(0xFFE066))
                    .line_width(2.0)
                    .begin_path()
                    .move_to(px_head, 0.0)
                    .line_to(px_head, h)
                    .stroke();

                p
            })
            .flex_1(),
        )
}
