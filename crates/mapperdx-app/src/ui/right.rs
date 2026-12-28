//! 右侧工作区：原生 `wgpu` 实时谱面播放器 + 数据统计（含密度曲线）/ 无理分析报告 / 视频导出工作台。

use mapperdx_export::{AccelPreference, VideoCodec};
use mapperdx_muri::{MuriAlertLevel, format_time_60fps};
use mapperdx_player::SkinPreset;
use nsh_base::button;
use nsh_core::prelude::*;
use nsh_gpu::GpuViewExt;

use crate::gpu_player::MapperDxGpuRenderer;
use crate::state::{AppStore, ExportUiStatus, RightBottomTab};
use crate::theme::hex;

pub fn right_panel(store: AppStore) -> impl IntoElement {
    let shared_for_gpu = store.render_shared.get_untracked().0;

    view()
        .w(px(390.0))
        .min_w(px(320.0))
        .flex_col()
        .bg(move || store.palette().bg_panel)
        .border_l_1()
        .border_color(move || store.palette().border)
        .child(
            // 上半区：原生 wgpu 谱面播放器
            view()
                .h(px(370.0))
                .flex_col()
                .border_b_1()
                .border_color(move || store.palette().border)
                .child(
                    view()
                        .flex_1()
                        .bg(hex(0x090B12))
                        .child(
                            gpu_view()
                                .renderer(move || MapperDxGpuRenderer::new(shared_for_gpu.clone()))
                                .flex_1(),
                        ),
                )
                .child(player_transport_bar(store)),
        )
        .child(
            // 下半区：统计 / 无理 / 视频导出 Tab 面板
            view()
                .flex_1()
                .flex_col()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .h(px(32.0))
                        .px_2()
                        .border_b_1()
                        .border_color(move || store.palette().border)
                        .child(rtab_btn(store, "数据统计", RightBottomTab::Stats))
                        .child(rtab_btn(store, "无理分析", RightBottomTab::Muri))
                        .child(rtab_btn(store, "视频导出", RightBottomTab::Export)),
                )
                .child(scroll().flex_1().child(dynamic(move || {
                    match store.right_bottom_tab.get() {
                        RightBottomTab::Stats => stats_panel(store).into_element(),
                        RightBottomTab::Muri => muri_panel(store).into_element(),
                        RightBottomTab::Export => export_panel(store).into_element(),
                    }
                }))),
        )
}

fn player_transport_bar(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .p_2()
        .bg(move || store.palette().bg_panel)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            button()
                                .on_press(move || store.toggle_play())
                                .px_3()
                                .py_1()
                                .rounded(px(4.0))
                                .bg(move || store.palette().accent)
                                .child(
                                    text(move || {
                                        if store.is_playing.get() {
                                            "暂停"
                                        } else {
                                            "播放"
                                        }
                                    })
                                    .text_size(px(11.0))
                                    .text_color(move || store.palette().accent_fg),
                                ),
                        )
                        .child(ctrl_btn(store, "停止", move || store.stop_play()))
                        .child(ctrl_btn(store, "-2s", move || store.step_time(-2.0)))
                        .child(ctrl_btn(store, "+2s", move || store.step_time(2.0))),
                )
                .child(
                    text(move || {
                        let cur = store.playhead_sec.get();
                        let dur = store.duration_sec.get();
                        format!("{cur:.2}s / {dur:.2}s")
                    })
                    .text_size(px(11.0))
                    .text_color(move || store.palette().text_muted),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            text(move || {
                                let spd = store.settings.with(|s| s.player.note_speed);
                                format!("流速 {spd:.1}")
                            })
                            .text_size(px(11.0))
                            .text_color(move || store.palette().text_muted),
                        )
                        .child(ctrl_btn(store, "-", move || {
                            store.update_settings(|s| {
                                s.player.note_speed = (s.player.note_speed - 0.5).max(1.0);
                            });
                        }))
                        .child(ctrl_btn(store, "+", move || {
                            store.update_settings(|s| {
                                s.player.note_speed = (s.player.note_speed + 0.5).min(11.0);
                            });
                        }))
                        .child(ctrl_btn(store, "倍速", move || {
                            store.update_settings(|s| {
                                s.audio.playback_rate = match s.audio.playback_rate {
                                    r if r < 0.6 => 0.75,
                                    r if r < 0.9 => 1.0,
                                    r if r < 1.2 => 1.25,
                                    _ => 0.5,
                                };
                            });
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(ctrl_btn(store, "网格", move || {
                            store.update_settings(|s| {
                                s.player.show_touch_grid = !s.player.show_touch_grid;
                            });
                        }))
                        .child(ctrl_btn(store, "无理层", move || {
                            store.toggle_muri_overlay();
                        }))
                        .child(ctrl_btn(store, "DX/SD", move || {
                            store.update_settings(|s| {
                                s.player.skin_preset = match s.player.skin_preset {
                                    SkinPreset::Dx => SkinPreset::Sd,
                                    SkinPreset::Sd => SkinPreset::Dx,
                                };
                            });
                        })),
                ),
        )
}

fn ctrl_btn(
    store: AppStore,
    label: &'static str,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(move || store.palette().bg_elevated)
        .border_1()
        .border_color(move || store.palette().border)
        .child(
            text(label)
                .text_size(px(10.0))
                .text_color(move || store.palette().text),
        )
}

fn rtab_btn(store: AppStore, label: &'static str, tab: RightBottomTab) -> impl IntoElement {
    button()
        .on_press(move || store.right_bottom_tab.set(tab))
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(move || {
            if store.right_bottom_tab.get() == tab {
                store.palette().bg_elevated
            } else {
                store.palette().bg_panel
            }
        })
        .child(
            text(label)
                .text_size(px(11.0))
                .text_color(move || {
                    if store.right_bottom_tab.get() == tab {
                        store.palette().accent
                    } else {
                        store.palette().text_muted
                    }
                }),
        )
}

fn stats_panel(store: AppStore) -> impl IntoElement {
    let st = store.stats.get();
    view()
        .flex_col()
        .gap_3()
        .p_3()
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(stat_card(store, "总物量", format!("{}", st.total_notes)))
                .child(stat_card(store, "DX 满分", format!("{}", st.max_dx_score)))
                .child(stat_card(store, "峰值 NPS", format!("{:.1}", st.peak_nps)))
                .child(stat_card(store, "平均 NPS", format!("{:.2}", st.avg_nps)))
                .child(stat_card(store, "TAP", format!("{}", st.tap_count)))
                .child(stat_card(store, "HOLD", format!("{}", st.hold_count)))
                .child(stat_card(store, "SLIDE", format!("{}", st.slide_count)))
                .child(stat_card(
                    store,
                    "TOUCH",
                    format!("{}", st.touch_count + st.touch_hold_count),
                ))
                .child(stat_card(store, "BREAK", format!("{}", st.break_count)))
                .child(stat_card(store, "EX", format!("{}", st.ex_count)))
                .child(stat_card(
                    store,
                    "BPM 范围",
                    format!("{:.0}-{:.0}", st.min_bpm, st.max_bpm),
                ))
                .child(stat_card(
                    store,
                    "时长",
                    format!("{:.1}s", st.duration_sec),
                )),
        )
        .child(
            text("音符时间密度分布（每秒物量）")
                .text_size(px(11.0))
                .text_color(move || store.palette().text_muted),
        )
        .child(density_chart_canvas(store))
}

fn stat_card(store: AppStore, title: &'static str, value: String) -> impl IntoElement {
    view()
        .w(px(108.0))
        .p_2()
        .rounded(px(5.0))
        .bg(move || store.palette().bg_input)
        .border_1()
        .border_color(move || store.palette().border)
        .flex_col()
        .gap_1()
        .child(
            text(title)
                .text_size(px(10.0))
                .text_color(move || store.palette().text_muted),
        )
        .child(
            text(value)
                .font_weight(FontWeight::BOLD)
                .text_size(px(13.0))
                .text_color(move || store.palette().text),
        )
}

fn density_chart_canvas(store: AppStore) -> impl IntoElement {
    let width = signal(340.0_f32);
    view()
        .h(px(88.0))
        .on_layout(move |b: &nsh_core::Bounds<nsh_core::Points>| {
            width.set(b.size.width.0.max(80.0));
        })
        .child(
            canvas(move || {
                let w = width.get();
                let h = 84.0_f32;
                let pal = store.palette();
                let st = store.stats.get();
                let cur = store.playhead_sec.get();

                let mut p = Painter::new()
                    .fill_color(pal.bg_input)
                    .fill_rect(0.0, 0.0, w, h);

                let buckets = &st.density_buckets;
                if !buckets.is_empty() {
                    let max_v = buckets
                        .iter()
                        .map(|b| b.total)
                        .max()
                        .unwrap_or(1)
                        .max(1) as f32;
                    let bw = (w / buckets.len() as f32).max(1.5);
                    for (i, b) in buckets.iter().enumerate() {
                        let bh = (b.total as f32 / max_v) * (h - 10.0);
                        let x = i as f32 * bw;
                        let col = if b.break_notes > 0 {
                            hex(0xFF6B35)
                        } else {
                            pal.accent
                        };
                        p = p.fill_color(col).fill_rect(x, h - bh, (bw - 1.0).max(1.0), bh);
                    }
                    let px_cur = ((cur / st.duration_sec.max(1.0)) as f32 * w).clamp(0.0, w);
                    p = p
                        .fill_color(hex(0xFFE066))
                        .fill_rect(px_cur, 0.0, 2.0, h);
                }
                p
            })
            .flex_1(),
        )
}

fn muri_panel(store: AppStore) -> impl IntoElement {
    let report = store.muri_report.get();
    let s = &report.summary;
    view()
        .flex_col()
        .gap_2()
        .p_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(format!(
                        "无理 {} / 警告 {}（叠{} 撞{} 外{} 内{} 多{}）",
                        s.muri_count,
                        s.warning_count,
                        s.overlap,
                        s.tap_on_slide,
                        s.slide_head_tap,
                        s.slide_too_fast,
                        s.multi_touch
                    ))
                    .text_size(px(11.0))
                    .text_color(move || store.palette().text),
                )
                .child(ctrl_btn(store, "重新检测", move || store.run_muri_now())),
        )
        .children(report.diagnostics.iter().take(40).cloned().map(move |d| {
            let is_muri = d.level == MuriAlertLevel::Muri;
            let t = d.time_sec;
            button()
                .on_press(move || store.seek(t))
                .p_2()
                .rounded(px(4.0))
                .bg(move || store.palette().bg_input)
                .border_1()
                .border_color(if is_muri { hex(0xA63434) } else { hex(0x8A6D24) })
                .flex_col()
                .gap_1()
                .child(
                    text(format!(
                        "[{}] [{}] L{}:C{}",
                        format_time_60fps(d.time_sec),
                        d.kind.label_zh(),
                        d.span.line,
                        d.span.col
                    ))
                    .text_size(px(10.0))
                    .text_color(if is_muri {
                        store.palette().danger
                    } else {
                        store.palette().warning
                    }),
                )
                .child(
                    text(d.detail)
                        .text_size(px(11.0))
                        .text_color(move || store.palette().text),
                )
        }))
}

fn export_panel(store: AppStore) -> impl IntoElement {
    let probe = store.encoder_probe.get();
    let exp = store.settings.with(|s| s.export.clone());
    let status = store.export_status.get();
    let hw_count = probe.encoders.iter().filter(|e| e.is_hardware).count();
    let sw_count = probe.encoders.iter().filter(|e| !e.is_hardware).count();

    view()
        .flex_col()
        .gap_2()
        .p_3()
        .child(
            text(format!(
                "FFmpeg 状态: {}（硬编 {hw_count} / 软编 {sw_count}）",
                if probe.ffmpeg_available { "可用" } else { "未检测到" }
            ))
            .text_size(px(11.0))
            .text_color(move || store.palette().text_muted),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(ctrl_btn(store, "720x720", move || {
                    store.update_settings(|s| {
                        s.export.width = 720;
                        s.export.height = 720;
                    });
                }))
                .child(ctrl_btn(store, "1080x1080", move || {
                    store.update_settings(|s| {
                        s.export.width = 1080;
                        s.export.height = 1080;
                    });
                }))
                .child(ctrl_btn(store, "1920x1080", move || {
                    store.update_settings(|s| {
                        s.export.width = 1920;
                        s.export.height = 1080;
                    });
                }))
                .child(ctrl_btn(store, "60 FPS", move || {
                    store.update_settings(|s| s.export.fps = 60);
                }))
                .child(ctrl_btn(store, "120 FPS", move || {
                    store.update_settings(|s| s.export.fps = 120);
                })),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(ctrl_btn(store, "H.264", move || {
                    store.update_settings(|s| s.export.codec = VideoCodec::H264);
                }))
                .child(ctrl_btn(store, "H.265", move || {
                    store.update_settings(|s| s.export.codec = VideoCodec::H265);
                }))
                .child(ctrl_btn(store, "VP9", move || {
                    store.update_settings(|s| s.export.codec = VideoCodec::Vp9);
                }))
                .child(ctrl_btn(store, "GIF", move || {
                    store.update_settings(|s| s.export.codec = VideoCodec::Gif);
                })),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(ctrl_btn(store, "自动硬编优先", move || {
                    store.update_settings(|s| {
                        s.export.accel = AccelPreference::AutoHardwareThenSoftware;
                    });
                }))
                .child(ctrl_btn(store, "仅硬编", move || {
                    store.update_settings(|s| s.export.accel = AccelPreference::HardwareOnly);
                }))
                .child(ctrl_btn(store, "强制软编", move || {
                    store.update_settings(|s| s.export.accel = AccelPreference::SoftwareOnly);
                })),
        )
        .child(
            text(format!(
                "当前参数：{}x{} @ {}fps | {} | {:?} | CRF {}",
                exp.width,
                exp.height,
                exp.fps,
                exp.codec.label(),
                exp.accel,
                exp.crf
            ))
            .text_size(px(11.0))
            .text_color(move || store.palette().text),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(
                    button()
                        .on_press(move || store.export_video_dialog())
                        .px_3()
                        .py_2()
                        .rounded(px(4.0))
                        .bg(move || store.palette().accent)
                        .child(
                            text("选择路径并开始导出")
                                .text_size(px(12.0))
                                .text_color(move || store.palette().accent_fg),
                        ),
                )
                .child(ctrl_btn(store, "取消导出", move || {
                    store.cancel_video_export()
                })),
        )
        .child(match status {
            ExportUiStatus::Idle => text("就绪：支持硬件/软件编解码与 BGM+打击音自动混流")
                .text_size(px(11.0))
                .text_color(move || store.palette().text_muted),
            ExportUiStatus::Running {
                rendered,
                total,
                fps,
                stage,
                encoder,
            } => {
                let pct = (rendered as f64 / total.max(1) as f64) * 100.0;
                text(format!(
                    "{stage} {rendered}/{total} ({pct:.1}%) | {fps:.1} fps | {encoder}"
                ))
                .text_size(px(11.0))
                .text_color(move || store.palette().accent)
            }
            ExportUiStatus::Done {
                output_path,
                elapsed_sec,
                encoder,
                hw,
            } => text(format!(
                "导出完成：{}（耗时 {:.2}s，{}，{}）",
                output_path.display(),
                elapsed_sec,
                encoder,
                if hw { "硬件编码" } else { "软件编码" }
            ))
            .text_size(px(11.0))
            .text_color(move || store.palette().success),
            ExportUiStatus::Failed(err) => text(format!("导出失败：{err}"))
                .text_size(px(11.0))
                .text_color(move || store.palette().danger),
        })
}
