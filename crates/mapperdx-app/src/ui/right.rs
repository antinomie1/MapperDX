//! 右侧大尺寸谱面播放器舞台 + 精炼播控条 + 可折叠可拖拽统计/无理检查器。

use mapperdx_muri::MuriAlertLevel;
use mapperdx_player::{CenterDisplayMode, SkinPreset};
use nsh_base::{SliderValue, button, resizable_panel, slider, v_resizable};
use nsh_core::prelude::*;
use nsh_gpu::GpuViewExt;

use crate::gpu_player::MapperDxGpuRenderer;
use crate::state::{AppStore, RightBottomTab};
use crate::theme::{UI, hex};
use crate::ui::icons::{IconKind, icon};

pub fn right_panel(store: AppStore) -> impl IntoElement {
    v_resizable()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .handle_class("bg-border hover:bg-primary transition-colors")
        .child(
            resizable_panel()
                .min_size(px(360.0))
                .child(player_stage_pane(store)),
        )
        .child(
            resizable_panel()
                .size(px(248.0))
                .min_size(px(140.0))
                .max_size(px(440.0))
                .visible(move || store.show_right_bottom.get())
                .child(inspector_pane(store)),
        )
}

fn player_stage_pane(store: AppStore) -> impl IntoElement {
    let shared_for_gpu = std::sync::Arc::clone(&store.render_shared.get_untracked().0);
    let alpha_on = move || store.settings.with(|s| s.enable_alpha_syntax);

    view()
        .flex_1()
        .flex_col()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(UI.bg_panel)
        .child(
            view()
                .flex_1()
                .min_h(px(280.0))
                .relative()
                .bg(hex(0x090A0F))
                .child(
                    gpu_view()
                        .renderer(move || MapperDxGpuRenderer::new(shared_for_gpu.clone()))
                        .flex_1(),
                )
                .child(
                    view()
                        .absolute()
                        .top(px(10.0))
                        .left(px(10.0))
                        .px_2p5()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(Hsla::from(nsh_core::Rgba {
                            r: 0.06,
                            g: 0.07,
                            b: 0.10,
                            a: 0.78,
                        }))
                        .child(
                            text(move || {
                                let (skin, speed, rate) = store.settings.with(|s| {
                                    (
                                        match s.player.skin_preset {
                                            SkinPreset::Dx => "DX",
                                            SkinPreset::Sd => "SD",
                                        },
                                        s.player.note_speed,
                                        s.audio.playback_rate,
                                    )
                                });
                                format!("{skin} · HS {speed:.1} · {rate:.2}x")
                            })
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hex(0xE2E8F0)),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .top(px(10.0))
                        .right(px(10.0))
                        .px_2p5()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(Hsla::from(nsh_core::Rgba {
                            r: 0.06,
                            g: 0.07,
                            b: 0.10,
                            a: 0.78,
                        }))
                        .child(
                            text(move || {
                                let st = store.stats.get();
                                format!("{} Notes · {:.0} BPM", st.total_notes, st.max_bpm)
                            })
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hex(0xE2E8F0)),
                        ),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_2p5()
                .px_3p5()
                .py_3()
                .bg(UI.bg_panel)
                .border_t_1()
                .border_color(UI.border)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .child(
                            button()
                                .accessibility_label(Some(SharedString::from("播放 / 暂停")))
                                .on_press(move || store.toggle_play())
                                .w(px(34.0))
                                .h(px(32.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .bg(UI.accent)
                                .hover(|s| s.bg(UI.accent_hover))
                                .active(|s| s.bg(UI.accent_active))
                                .cursor_pointer()
                                .transition_colors()
                                .child(dynamic(move || {
                                    let kind = if store.is_playing.get() {
                                        IconKind::Pause
                                    } else {
                                        IconKind::Play
                                    };
                                    icon(kind, 15.0, move || store.palette().accent_fg)
                                        .into_element()
                                })),
                        )
                        .child(
                            button()
                                .accessibility_label(Some(SharedString::from("停止")))
                                .on_press(move || store.stop_play())
                                .w(px(32.0))
                                .h(px(32.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .bg(UI.bg_elevated)
                                .border_1()
                                .border_color(UI.border)
                                .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
                                .active(|s| s.bg(UI.bg_active))
                                .cursor_pointer()
                                .transition_colors()
                                .child(icon(IconKind::Stop, 12.5, move || store.palette().text)),
                        )
                        .child(
                            slider()
                                .min(0.0)
                                .max(move || store.duration_sec.get().max(1.0))
                                .step(0.02)
                                .value(move || Some(SliderValue::Single(store.playhead_sec.get())))
                                .on_change(move |v: &SliderValue| {
                                    store.seek(v.start());
                                })
                                .track_class("h-2 w-full rounded-full bg-muted")
                                .range_class("h-2 rounded-full bg-primary")
                                .thumb_class("w-4 h-4 rounded-full bg-primary border-2 border-background shadow")
                                .flex_1(),
                        )
                        .child(
                            text(move || {
                                format!(
                                    "{} / {}",
                                    fmt_time(store.playhead_sec.get()),
                                    fmt_time(store.duration_sec.get())
                                )
                            })
                            .w(px(122.0))
                            .text_size(px(12.5))
                            .text_color(UI.text_muted),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .child(compact_toggle(
                                    store,
                                    move || {
                                        let r = store.settings.with(|s| s.audio.playback_rate);
                                        format!("{r:.2}x")
                                    },
                                    move || {
                                        (store.settings.with(|s| s.audio.playback_rate) - 1.0).abs()
                                            > 0.05
                                    },
                                    move || false,
                                    move || {
                                        store.update_settings(|s| {
                                            let next = match (s.audio.playback_rate * 100.0).round()
                                                as i32
                                            {
                                                50 => 0.75,
                                                75 => 1.0,
                                                100 => 1.25,
                                                _ => 0.5,
                                            };
                                            s.audio.playback_rate = next;
                                        });
                                    },
                                ))
                                .child(compact_toggle(
                                    store,
                                    move || {
                                        format!(
                                            "HS {:.1}",
                                            store.settings.with(|s| s.player.note_speed)
                                        )
                                    },
                                    move || false,
                                    move || false,
                                    move || {
                                        store.update_settings(|s| {
                                            let next = s.player.note_speed + 0.5;
                                            s.player.note_speed =
                                                if next > 10.0 { 5.0 } else { next };
                                        });
                                    },
                                ))
                                .child(compact_toggle(
                                    store,
                                    move || match store.settings.with(|s| s.player.skin_preset) {
                                        SkinPreset::Dx => "DX 皮肤".to_owned(),
                                        SkinPreset::Sd => "SD 皮肤".to_owned(),
                                    },
                                    move || false,
                                    move || false,
                                    move || {
                                        store.update_settings(|s| {
                                            s.player.skin_preset = match s.player.skin_preset {
                                                SkinPreset::Dx => SkinPreset::Sd,
                                                SkinPreset::Sd => SkinPreset::Dx,
                                            };
                                        });
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .child(compact_toggle(
                                    store,
                                    move || match store.settings.with(|s| s.player.center_display) {
                                        CenterDisplayMode::Off => "中心:关".to_owned(),
                                        CenterDisplayMode::Combo => "Combo".to_owned(),
                                        CenterDisplayMode::Achievement => "达成率".to_owned(),
                                        CenterDisplayMode::DxScore => "DX分".to_owned(),
                                    },
                                    move || {
                                        store.settings.with(|s| {
                                            s.player.center_display != CenterDisplayMode::Off
                                        })
                                    },
                                    move || false,
                                    move || {
                                        store.update_settings(|s| {
                                            s.player.center_display = match s.player.center_display
                                            {
                                                CenterDisplayMode::Off => CenterDisplayMode::Combo,
                                                CenterDisplayMode::Combo => {
                                                    CenterDisplayMode::Achievement
                                                }
                                                CenterDisplayMode::Achievement => {
                                                    CenterDisplayMode::DxScore
                                                }
                                                CenterDisplayMode::DxScore => {
                                                    CenterDisplayMode::Off
                                                }
                                            };
                                        });
                                    },
                                ))
                                .child(compact_toggle(
                                    store,
                                    move || "触控网格".to_owned(),
                                    move || store.settings.with(|s| s.player.show_touch_grid),
                                    move || false,
                                    move || {
                                        store.update_settings(|s| {
                                            s.player.show_touch_grid = !s.player.show_touch_grid;
                                        });
                                    },
                                ))
                                .child(compact_toggle(
                                    store,
                                    move || {
                                        if alpha_on() {
                                            "无理:禁用".to_owned()
                                        } else {
                                            "无理叠层".to_owned()
                                        }
                                    },
                                    move || {
                                        !alpha_on()
                                            && store.settings.with(|s| s.player.show_muri_overlay)
                                    },
                                    alpha_on,
                                    move || store.toggle_muri_overlay(),
                                ))
                                .child(compact_toggle(
                                    store,
                                    move || {
                                        if store.show_right_bottom.get() {
                                            "收起数据".to_owned()
                                        } else {
                                            "展开数据".to_owned()
                                        }
                                    },
                                    move || store.show_right_bottom.get(),
                                    move || false,
                                    move || {
                                        let v = store.show_right_bottom.get_untracked();
                                        store.show_right_bottom.set(!v);
                                    },
                                )),
                        ),
                ),
        )
}

fn inspector_pane(store: AppStore) -> impl IntoElement {
    let alpha_on = move || store.settings.with(|s| s.enable_alpha_syntax);

    view()
        .flex_1()
        .flex_col()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(UI.bg_panel)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(36.0))
                .px_3p5()
                .border_b_1()
                .border_color(UI.border)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(inspector_tab(
                            store,
                            move || "谱面统计".to_owned(),
                            move || store.right_bottom_tab.get() == RightBottomTab::Stats,
                            move || store.right_bottom_tab.set(RightBottomTab::Stats),
                        ))
                        .child(inspector_tab(
                            store,
                            move || {
                                if alpha_on() {
                                    "无理分析 (已禁用)".to_owned()
                                } else {
                                    let m = store.muri_report.with(|r| r.summary.muri_count);
                                    let w = store.muri_report.with(|r| r.summary.warning_count);
                                    if m + w == 0 {
                                        "无理分析".to_owned()
                                    } else {
                                        format!("无理分析 ({m}/{w})")
                                    }
                                }
                            },
                            move || store.right_bottom_tab.get() == RightBottomTab::Muri,
                            move || store.right_bottom_tab.set(RightBottomTab::Muri),
                        )),
                )
                .child(
                    button()
                        .disabled(alpha_on)
                        .on_press(move || store.run_muri_now())
                        .px_2p5()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(UI.bg_elevated)
                        .border_1()
                        .border_color(UI.border)
                        .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
                        .active(|s| s.bg(UI.bg_active))
                        .disabled_style(|s| s.opacity(0.45))
                        .cursor_pointer()
                        .transition_colors()
                        .child(
                            text("刷新分析")
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(UI.text),
                        ),
                ),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .p_3p5()
                .child(dynamic(move || match store.right_bottom_tab.get() {
                    RightBottomTab::Stats => stats_panel(store).into_element(),
                    RightBottomTab::Muri => muri_panel(store).into_element(),
                })),
        )
}

fn stats_panel(store: AppStore) -> impl IntoElement {
    let st = store.stats.get();
    let total = st.total_notes.max(1) as f32;

    view()
        .flex_col()
        .gap_3()
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(metric_card("总物量", format!("{}", st.total_notes)))
                .child(metric_card("峰值 NPS", format!("{:.1}", st.peak_nps)))
                .child(metric_card("均速 NPS", format!("{:.1}", st.avg_nps)))
                .child(metric_card("DX 满分", format!("{}", st.max_dx_score))),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(type_chip("Tap", st.tap_count, total, hex(0xFF57AC)))
                .child(type_chip("Hold", st.hold_count, total, hex(0xFF88C8)))
                .child(type_chip("Slide", st.slide_count, total, hex(0x38D9FF)))
                .child(type_chip(
                    "Touch",
                    st.touch_count + st.touch_hold_count,
                    total,
                    hex(0x4EE6B0),
                ))
                .child(type_chip("Break", st.break_count, total, hex(0xFF5A24))),
        )
        .child(density_chart_canvas(store))
}

fn density_chart_canvas(store: AppStore) -> impl IntoElement {
    view()
        .h(px(66.0))
        .rounded(px(8.0))
        .overflow_hidden()
        .bg(UI.bg_input)
        .border_1()
        .border_color(UI.border)
        .child(
            canvas(move || {
                let st = store.stats.get();
                let pal = store.palette();
                let w = 480.0_f32;
                let h = 66.0_f32;
                let mut p = Painter::new()
                    .fill_color(pal.bg_input)
                    .fill_rect(0.0, 0.0, w, h);

                if st.density_buckets.is_empty() {
                    return p;
                }
                let max_nps = st
                    .density_buckets
                    .iter()
                    .map(|b| b.total as f32)
                    .fold(1.0_f32, f32::max);
                let n = st.density_buckets.len();
                let bw = (w / n as f32).max(2.0);
                for (i, b) in st.density_buckets.iter().enumerate() {
                    let frac = (b.total as f32 / max_nps).clamp(0.0, 1.0);
                    let bh = frac * (h - 10.0);
                    let col = if frac > 0.8 {
                        pal.danger
                    } else if frac > 0.5 {
                        pal.warning
                    } else {
                        pal.accent
                    };
                    p = p
                        .fill_color(col)
                        .fill_rect(i as f32 * bw, h - bh, (bw - 1.0).max(1.0), bh);
                }
                p
            })
            .flex_1(),
        )
}

fn muri_panel(store: AppStore) -> impl IntoElement {
    if store.settings.with(|s| s.enable_alpha_syntax) {
        return view()
            .flex_col()
            .gap_2()
            .p_3p5()
            .rounded(px(8.0))
            .bg(UI.bg_input)
            .border_1()
            .border_color(UI.border)
            .child(
                text("Alpha 模式下已禁用无理检测")
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(UI.text),
            )
            .child(
                text("Alpha 扩展谱面包含异形轨道、自定义判定、变速与演出控制，不适用标准街机无理规则；关闭 Alpha 语法后将自动恢复实时无理分析。")
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
            )
            .into_element();
    }

    let report = store.muri_report.get();
    let s = &report.summary;

    view()
        .flex_col()
        .gap_2p5()
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_1p5()
                .child(muri_badge("叠键", s.overlap))
                .child(muri_badge("撞尾", s.tap_on_slide))
                .child(muri_badge("外键", s.slide_head_tap))
                .child(muri_badge("内屏", s.slide_too_fast))
                .child(muri_badge("多押", s.multi_touch)),
        )
        .child({
            if report.diagnostics.is_empty() {
                view()
                    .p_3()
                    .rounded(px(8.0))
                    .bg(UI.bg_input)
                    .child(
                        text("当前谱面未检出无理配置")
                            .text_size(px(13.0))
                            .text_color(UI.success),
                    )
                    .into_element()
            } else {
                let mut col = view().flex_col().gap_1p5();
                for d in report.diagnostics.iter().take(40) {
                    let t = d.time_sec;
                    let is_muri = d.level == MuriAlertLevel::Muri;
                    let line = format!("[{} · {:.2}s] {}", d.kind.label_zh(), d.time_sec, d.detail);
                    col = col.child(
                        button()
                            .on_press(move || store.seek(t))
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.0))
                            .bg(UI.bg_input)
                            .hover(|s| s.bg(UI.bg_hover))
                            .active(|s| s.bg(UI.bg_active))
                            .cursor_pointer()
                            .transition_colors()
                            .border_l_1()
                            .border_color(if is_muri { UI.danger } else { UI.warning })
                            .child(text(line).text_size(px(12.5)).text_color(UI.text)),
                    );
                }
                col.into_element()
            }
        })
        .into_element()
}

fn metric_card(label: &'static str, value: String) -> impl IntoElement {
    view()
        .flex_1()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .bg(UI.bg_input)
        .border_1()
        .border_color(UI.border)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(UI.text_muted),
        )
        .child(
            text(value)
                .text_size(px(16.0))
                .font_weight(FontWeight::BOLD)
                .text_color(UI.text),
        )
}

fn type_chip(name: &'static str, count: u32, total: f32, dot: Hsla) -> impl IntoElement {
    let pct_val = (count as f32 / total) * 100.0;
    view()
        .flex_row()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded(px(6.0))
        .bg(UI.bg_input)
        .border_1()
        .border_color(UI.border)
        .child(view().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(dot))
        .child(
            text(format!("{name} {count} ({pct_val:.0}%)"))
                .text_size(px(12.5))
                .text_color(UI.text),
        )
}

fn muri_badge(name: &'static str, count: usize) -> impl IntoElement {
    view()
        .px_2p5()
        .py_1()
        .rounded(px(6.0))
        .bg(UI.bg_input)
        .border_1()
        .border_color(if count > 0 { UI.danger } else { UI.border })
        .child(
            text(format!("{name} {count}"))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if count > 0 { UI.danger } else { UI.text_muted }),
        )
}

fn compact_toggle(
    store: AppStore,
    label: impl Fn() -> String + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .selected(active)
        .disabled(disabled)
        .on_press(on_press)
        .app_class("px-2.5 py-1.5 rounded-md border border-border bg-secondary hover:bg-accent active:opacity-85 selected:bg-primary selected:border-primary selected:hover:bg-primary/90 disabled:opacity-45 cursor-pointer transition-colors")
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        store.palette().accent_fg
                    } else if disabled() {
                        store.palette().text_muted
                    } else {
                        store.palette().text
                    }
                }),
        )
}

fn inspector_tab(
    store: AppStore,
    label: impl Fn() -> String + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .selected(active)
        .on_press(on_press)
        .h(px(36.0))
        .px_2()
        .relative()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .hover(|s| s.bg(UI.bg_hover))
        .active(|s| s.bg(UI.bg_active))
        .cursor_pointer()
        .transition_colors()
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        store.palette().text
                    } else {
                        store.palette().text_muted
                    }
                }),
        )
        .child(dynamic(move || {
            if active() {
                view()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(2.0))
                    .bg(UI.accent)
                    .into_element()
            } else {
                view().into_element()
            }
        }))
}

fn fmt_time(sec: f64) -> String {
    let s = sec.max(0.0);
    let m = (s / 60.0).floor() as u32;
    let rem = s - (m as f64) * 60.0;
    format!("{m:02}:{rem:05.2}")
}
