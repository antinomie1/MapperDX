//! 双层高性能波形与时间轴画布（连续抗锯齿包络填充，前景层仅绘制播放头，零卡顿）。

use mapperdx_simai::NoteKind;
use nsh_core::{Bounds, Points, prelude::*};

use crate::state::AppStore;
use crate::theme::hex;

/// 绘制并响应点击定位的时间轴画布视图。
pub fn timeline_canvas(store: AppStore) -> impl IntoElement {
    let width = signal(640.0_f32);
    let height = signal(140.0_f32);
    let view_start_sig = signal(0.0_f64);

    // 当未缩放（zoom <= 1.01）时，视窗起点恒为 0.0，背景波形画布在播放期间完全不会重绘！
    // 缩放时按 0.25s 步长量化视窗翻页，大幅降低重绘频率。
    effect(move || {
        let dur = store.duration_sec.get().max(1.0);
        let zoom = store.timeline_zoom.get().clamp(1.0, 16.0);
        let next = if zoom <= 1.01 {
            0.0_f64
        } else {
            let window_sec = dur / zoom as f64;
            let cur = store.playhead_sec.get();
            let raw = (cur - window_sec * 0.25).clamp(0.0, (dur - window_sec).max(0.0));
            (raw * 4.0).floor() * 0.25
        };
        if (view_start_sig.get_untracked() - next).abs() > 1e-4 {
            view_start_sig.set(next);
        }
    });

    view()
        .flex_1()
        .min_h(px(110.0))
        .relative()
        .on_layout(move |b: &Bounds<Points>| {
            width.set(b.size.width.0.max(64.0));
            height.set(b.size.height.0.max(80.0));
        })
        .on_press_down(move |ev: &PressEvent| {
            let w = width.get_untracked().max(1.0);
            let dur = store.duration_sec.get_untracked().max(1.0);
            let zoom = store.timeline_zoom.get_untracked().clamp(1.0, 16.0);
            let window_sec = dur / zoom as f64;
            let view_start = view_start_sig.get_untracked();
            let frac = (ev.position.x.0 / w).clamp(0.0, 1.0) as f64;
            store.seek(view_start + frac * window_sec);
        })
        // 底层：网格 + 连续填充波形 + 标尺 + 音符轨（播放期间零重绘）
        .child(
            canvas(move || {
                let w = width.get();
                let h = height.get();
                let pal = store.palette();
                let dur = store.duration_sec.get().max(1.0);
                let zoom = store.timeline_zoom.get().clamp(1.0, 16.0);
                let waveform = store.waveform.get();
                let prepared = store.prepared_chart.get();
                let muri = store.muri_report.get();
                let (show_muri_overlay, alpha_enabled) = store
                    .settings
                    .with(|s| (s.player.show_muri_overlay, s.enable_alpha_syntax));
                let loop_rng = store.loop_range.get();

                let window_sec = dur / zoom as f64;
                let view_start = view_start_sig.get();
                let view_end = view_start + window_sec;
                let time_to_x = |t: f64| -> f32 {
                    (((t - view_start) / window_sec.max(1e-4)) as f32) * w
                };

                let mut p = Painter::new()
                    .fill_color(pal.bg_input)
                    .fill_rect(0.0, 0.0, w, h);

                let ruler_h = 24.0_f32;
                let note_h = 26.0_f32;
                let wave_y = ruler_h;
                let wave_h = (h - ruler_h - note_h).max(28.0);
                let mid_y = wave_y + wave_h * 0.5;
                let note_lane_y = wave_y + wave_h;

                // 1. 先绘制时间网格线与中轴零位线（半透明波形叠于网格之上，网格清晰透出）
                let step_sec = if window_sec <= 8.0 {
                    0.5
                } else if window_sec <= 25.0 {
                    1.0
                } else if window_sec <= 80.0 {
                    5.0
                } else {
                    10.0
                };
                let grid_col = if pal.dark {
                    Hsla::from(nsh_core::Rgba {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.07,
                    })
                } else {
                    Hsla::from(nsh_core::Rgba {
                        r: 0.08,
                        g: 0.14,
                        b: 0.24,
                        a: 0.09,
                    })
                };
                let axis_col = if pal.dark {
                    Hsla::from(nsh_core::Rgba {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.12,
                    })
                } else {
                    Hsla::from(nsh_core::Rgba {
                        r: 0.08,
                        g: 0.14,
                        b: 0.24,
                        a: 0.15,
                    })
                };

                p = p
                    .stroke_color(axis_col)
                    .line_width(1.0)
                    .begin_path()
                    .move_to(0.0, mid_y)
                    .line_to(w, mid_y)
                    .stroke();

                let first_tick = (view_start / step_sec).floor() * step_sec;
                let mut tick = first_tick;
                while tick <= view_end + 1e-3 {
                    let x = time_to_x(tick);
                    if x >= 0.0 && x <= w {
                        p = p
                            .stroke_color(grid_col)
                            .line_width(1.0)
                            .begin_path()
                            .move_to(x, ruler_h)
                            .line_to(x, note_lane_y)
                            .stroke();
                    }
                    tick += step_sec;
                }

                // 2. 连续抗锯齿波形包络（上沿 -> 下沿闭合多边形填充 + RMS 核心层次）
                if let Some(wf) = &waveform
                    && !wf.peaks.is_empty()
                {
                    let sample_cols = ((w / 1.5).ceil() as usize).clamp(64, 1024);
                    let col_w = w / sample_cols as f32;
                    // 振幅比例：maxAmplitude = (h/2 - 6) * 7 / 9
                    let max_amp = ((wave_h * 0.5 - 6.0).max(8.0)) * (7.0 / 9.0);

                    let mut top_pts: Vec<(f32, f32)> = Vec::with_capacity(sample_cols);
                    let mut bot_pts: Vec<(f32, f32)> = Vec::with_capacity(sample_cols);
                    let mut rms_top: Vec<(f32, f32)> = Vec::with_capacity(sample_cols);
                    let mut rms_bot: Vec<(f32, f32)> = Vec::with_capacity(sample_cols);

                    for sc in 0..sample_cols {
                        let t0 = view_start + (sc as f64 / sample_cols as f64) * window_sec;
                        let t1 = view_start + ((sc + 1) as f64 / sample_cols as f64) * window_sec;
                        let x = (sc as f32 + 0.5) * col_w;
                        let (mn, mx, r) = wf.sample_range(t0, t1);
                        let yt = mid_y - mx * max_amp;
                        let yb = mid_y - mn * max_amp;
                        let half_min = 0.5_f32;
                        let (yt, yb) = if (yb - yt) < half_min * 2.0 {
                            (mid_y - half_min, mid_y + half_min)
                        } else {
                            (yt, yb)
                        };
                        top_pts.push((x, yt));
                        bot_pts.push((x, yb));

                        let r_amp = (r * max_amp).max(0.4);
                        rms_top.push((x, mid_y - r_amp));
                        rms_bot.push((x, mid_y + r_amp));
                    }

                    // 波形主填充色（半透明柔和青蓝，自适应深/浅色主题）
                    let (fill_col, core_col, edge_col) = if pal.dark {
                        (
                            Hsla::from(nsh_core::Rgba {
                                r: 0.45,
                                g: 0.73,
                                b: 0.91,
                                a: 0.36,
                            }),
                            Hsla::from(nsh_core::Rgba {
                                r: 0.55,
                                g: 0.82,
                                b: 0.98,
                                a: 0.24,
                            }),
                            Hsla::from(nsh_core::Rgba {
                                r: 0.60,
                                g: 0.85,
                                b: 0.99,
                                a: 0.52,
                            }),
                        )
                    } else {
                        (
                            Hsla::from(nsh_core::Rgba {
                                r: 0.16,
                                g: 0.48,
                                b: 0.72,
                                a: 0.28,
                            }),
                            Hsla::from(nsh_core::Rgba {
                                r: 0.14,
                                g: 0.44,
                                b: 0.68,
                                a: 0.20,
                            }),
                            Hsla::from(nsh_core::Rgba {
                                r: 0.14,
                                g: 0.45,
                                b: 0.70,
                                a: 0.46,
                            }),
                        )
                    };

                    // 主峰值包络闭合轮廓
                    p = p.fill_color(fill_col).begin_path();
                    p = p.move_to(top_pts[0].0, top_pts[0].1);
                    for &(x, y) in &top_pts[1..] {
                        p = p.line_to(x, y);
                    }
                    for &(x, y) in bot_pts.iter().rev() {
                        p = p.line_to(x, y);
                    }
                    p = p.close_path().fill();

                    // 内层 RMS 能量包络
                    p = p.fill_color(core_col).begin_path();
                    p = p.move_to(rms_top[0].0, rms_top[0].1);
                    for &(x, y) in &rms_top[1..] {
                        p = p.line_to(x, y);
                    }
                    for &(x, y) in rms_bot.iter().rev() {
                        p = p.line_to(x, y);
                    }
                    p = p.close_path().fill();

                    // 细腻上下包络边界线，增强高缩放下的瞬态定位精度
                    p = p.stroke_color(edge_col).line_width(0.85).begin_path();
                    p = p.move_to(top_pts[0].0, top_pts[0].1);
                    for &(x, y) in &top_pts[1..] {
                        p = p.line_to(x, y);
                    }
                    p = p.stroke();

                    p = p.stroke_color(edge_col).line_width(0.85).begin_path();
                    p = p.move_to(bot_pts[0].0, bot_pts[0].1);
                    for &(x, y) in &bot_pts[1..] {
                        p = p.line_to(x, y);
                    }
                    p = p.stroke();
                } else {
                    p = p
                        .fill_color(pal.text_muted)
                        .font("13px sans-serif")
                        .fill_text("加载音频 (BGM) 后显示高精度波形与时间轴", 14.0, mid_y - 6.0);
                }

                // 3. 顶部时间标尺
                p = p.fill_color(pal.bg_panel).fill_rect(0.0, 0.0, w, ruler_h);
                let mut tick = first_tick;
                while tick <= view_end + 1e-3 {
                    let x = time_to_x(tick);
                    if x >= 0.0 && x <= w {
                        p = p
                            .stroke_color(pal.border)
                            .line_width(1.0)
                            .begin_path()
                            .move_to(x, ruler_h - 5.0)
                            .line_to(x, ruler_h)
                            .stroke()
                            .fill_color(pal.text_muted)
                            .font("11.5px monospace")
                            .fill_text(&format!("{tick:.1}s"), x + 4.0, 16.0);
                    }
                    tick += step_sec;
                }

                // 4. A-B 区间高亮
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

                // 5. 底部音符轨
                p = p
                    .fill_color(pal.bg_elevated)
                    .fill_rect(0.0, note_lane_y, w, note_h);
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
                    p = p.fill_color(col).fill_rect(x, note_lane_y + 6.0, note_w, 13.0);
                }

                // 6. 无理告警标尺红点（仅在非 Alpha 模式且开启无理叠层时显示）
                if show_muri_overlay && !alpha_enabled {
                    for md in &muri.diagnostics {
                        if md.time_sec < view_start || md.time_sec > view_end {
                            continue;
                        }
                        let x = time_to_x(md.time_sec);
                        p = p
                            .fill_color(pal.danger)
                            .fill_rect(x - 1.0, ruler_h, 2.5, 7.0);
                    }
                }

                p
            })
            .absolute()
            .inset_0(),
        )
        // 顶层：超轻量播放头叠加层（仅 2 个绘制原语，20Hz 同步零开销）
        .child(
            canvas(move || {
                let w = width.get();
                let h = height.get();
                let dur = store.duration_sec.get().max(1.0);
                let zoom = store.timeline_zoom.get().clamp(1.0, 16.0);
                let window_sec = dur / zoom as f64;
                let view_start = view_start_sig.get();
                let cur = store.playhead_sec.get();
                let px_head = (((cur - view_start) / window_sec.max(1e-4)) as f32 * w).clamp(0.0, w);

                Painter::new()
                    .fill_color(hex(0xFFC90E))
                    .begin_path()
                    .move_to(px_head - 5.0, 0.0)
                    .line_to(px_head + 5.0, 0.0)
                    .line_to(px_head, 7.0)
                    .close_path()
                    .fill()
                    .stroke_color(hex(0xFFC90E))
                    .line_width(1.8)
                    .begin_path()
                    .move_to(px_head, 6.0)
                    .line_to(px_head, h)
                    .stroke()
            })
            .absolute()
            .inset_0(),
        )
}
