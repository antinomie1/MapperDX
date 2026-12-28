//! 中央主工作区：Simai 代码编辑器（含实时高亮、诊断、光标时间同步）+ 底部频谱时间轴/日志控制台。

use nsh_base::button;
use nsh_base::editor::{EditorSelection, editor};
use nsh_core::prelude::*;

use crate::state::{AppStore, BottomTab, LogLevel};
use crate::timeline_canvas::timeline_canvas;

pub fn center_workspace(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .flex_col()
        .min_w(px(340.0))
        .bg(move || store.palette().bg_app)
        .child(editor_toolbar(store))
        .child(
            view()
                .flex_1()
                .min_h(px(200.0))
                .child(
                    editor()
                        .value(move || Some(store.chart_text.get().into()))
                        .language(Some("simai".into()))
                        .font_size(move || px(store.settings.with(|s| s.editor_font_size)))
                        .soft_wrap(move || store.settings.with(|s| s.editor_soft_wrap))
                        .diagnostics(move || store.editor_diagnostics())
                        .on_change(move |value: &SharedString| {
                            store.update_chart_text(value.to_string());
                        })
                        .on_selection_change(move |sels: &Vec<EditorSelection>| {
                            if let Some(last) = sels.last() {
                                store.update_cursor(last.head.line, last.head.column);
                            }
                        })
                        .flex_1(),
                ),
        )
        .child(dynamic(move || {
            if store.show_bottom.get() {
                bottom_dock(store).into_element()
            } else {
                view().into_element()
            }
        }))
}

fn editor_toolbar(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(30.0))
        .px_3()
        .bg(move || store.palette().bg_panel)
        .border_b_1()
        .border_color(move || store.palette().border)
        .child(
            text(move || {
                let line = store.cursor_line.get();
                let col = store.cursor_col.get();
                let ct = store.cursor_time_sec.get();
                format!("光标 L{line}:C{col}  |  对应时刻 {ct:.3}s")
            })
            .text_size(px(11.0))
            .text_color(move || store.palette().text_muted),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(mini_btn(store, "跳转到光标处", move || {
                    let t = store.cursor_time_sec.get_untracked();
                    store.seek(t);
                }))
                .child(mini_btn(store, "设 A 点", move || {
                    let t = store.playhead_sec.get_untracked();
                    let b = store
                        .loop_range
                        .get_untracked()
                        .map(|(_, b)| b)
                        .unwrap_or_else(|| store.duration_sec.get_untracked());
                    if b > t + 0.1 {
                        store.loop_range.set(Some((t, b)));
                    }
                }))
                .child(mini_btn(store, "设 B 点", move || {
                    let t = store.playhead_sec.get_untracked();
                    let a = store.loop_range.get_untracked().map(|(a, _)| a).unwrap_or(0.0);
                    if t > a + 0.1 {
                        store.loop_range.set(Some((a, t)));
                    }
                }))
                .child(mini_btn(store, "清除区间", move || {
                    store.loop_range.set(None);
                })),
        )
}

fn bottom_dock(store: AppStore) -> impl IntoElement {
    view()
        .h(px(210.0))
        .flex_col()
        .bg(move || store.palette().bg_panel)
        .border_t_1()
        .border_color(move || store.palette().border)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(30.0))
                .px_2()
                .border_b_1()
                .border_color(move || store.palette().border)
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(tab_btn(store, "频谱图 + 时间轴", BottomTab::Timeline))
                        .child(tab_btn(store, "日志与诊断", BottomTab::Logs)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            text(move || format!("缩放 {:.1}x", store.timeline_zoom.get()))
                                .text_size(px(11.0))
                                .text_color(move || store.palette().text_muted),
                        )
                        .child(mini_btn(store, "-", move || {
                            let z = (store.timeline_zoom.get_untracked() / 1.4).max(1.0);
                            store.timeline_zoom.set(z);
                        }))
                        .child(mini_btn(store, "+", move || {
                            let z = (store.timeline_zoom.get_untracked() * 1.4).min(16.0);
                            store.timeline_zoom.set(z);
                        })),
                ),
        )
        .child(dynamic(move || match store.bottom_tab.get() {
            BottomTab::Timeline => timeline_canvas(store).into_element(),
            BottomTab::Logs => log_console(store).into_element(),
        }))
}

fn tab_btn(store: AppStore, label: &'static str, tab: BottomTab) -> impl IntoElement {
    button()
        .on_press(move || store.bottom_tab.set(tab))
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(move || {
            if store.bottom_tab.get() == tab {
                store.palette().bg_elevated
            } else {
                store.palette().bg_panel
            }
        })
        .child(
            text(label)
                .text_size(px(11.0))
                .text_color(move || {
                    if store.bottom_tab.get() == tab {
                        store.palette().accent
                    } else {
                        store.palette().text_muted
                    }
                }),
        )
}

fn mini_btn(
    store: AppStore,
    label: &'static str,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .px_2()
        .py_1()
        .rounded(px(3.0))
        .bg(move || store.palette().bg_elevated)
        .border_1()
        .border_color(move || store.palette().border)
        .child(
            text(label)
                .text_size(px(10.0))
                .text_color(move || store.palette().text),
        )
}

fn log_console(store: AppStore) -> impl IntoElement {
    scroll()
        .flex_1()
        .bg(move || store.palette().bg_input)
        .child(
            view()
                .flex_col()
                .gap_1()
                .p_2()
                .child(dynamic(move || {
                    let entries = store.logs.get();
                    view()
                        .flex_col()
                        .gap_1()
                        .children(entries.into_iter().rev().take(60).map(move |e| {
                            let col = match e.level {
                                LogLevel::Info => store.palette().text,
                                LogLevel::Warn => store.palette().warning,
                                LogLevel::Error => store.palette().danger,
                            };
                            text(format!("[{}] {}", e.tag, e.message))
                                .text_size(px(11.0))
                                .text_color(col)
                        }))
                        .into_element()
                })),
        )
}
