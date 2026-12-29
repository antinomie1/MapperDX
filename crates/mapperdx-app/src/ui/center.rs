//! 中间核心工作区：可纵向拖拽分屏的 Simai 代码编辑器 + 底部可折叠波形/日志 Dock。

use nsh_base::editor::{EditorClasses, EditorSelection};
use nsh_base::{button, editor, resizable_panel, v_resizable};
use nsh_core::prelude::*;

use crate::state::{AppStore, BottomTab, LogLevel};
use crate::theme::UI;
use crate::timeline_canvas::timeline_canvas;
use crate::ui::icons::{IconKind, icon};

pub fn center_workspace(store: AppStore) -> impl IntoElement {
    v_resizable()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .handle_class("bg-border hover:bg-primary transition-colors")
        .child(
            resizable_panel()
                .min_size(px(220.0))
                .child(editor_pane(store)),
        )
        .child(
            resizable_panel()
                .size(px(228.0))
                .min_size(px(130.0))
                .max_size(px(440.0))
                .visible(move || store.show_bottom.get())
                .child(bottom_dock(store)),
        )
}

fn editor_pane(store: AppStore) -> impl IntoElement {
    let mut classes = EditorClasses::default();
    classes.gutter = Some(SharedString::from("bg-card border-r border-border"));
    classes.line_number = Some(SharedString::from("text-muted-foreground"));
    classes.active_line_number = Some(SharedString::from("text-foreground font-semibold"));
    classes.active_line = Some(SharedString::from("bg-muted/50"));

    let alpha_on = move || store.settings.with(|s| s.enable_alpha_syntax);

    view()
        .flex_1()
        .flex_col()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(UI.bg_app)
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .min_h(px(38.0))
                .px_3()
                .py_1()
                .bg(UI.bg_panel)
                .border_b_1()
                .border_color(UI.border)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(move || {
                                let diff = store.active_difficulty.get();
                                let dirty = if store.dirty.get() { " •" } else { "" };
                                format!("inote_{} · {}{dirty}", diff.slot(), diff.label())
                            })
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(13.5))
                            .text_color(UI.text),
                        )
                        .child(
                            text(move || {
                                let ct = store.cursor_time_sec.get();
                                format!("@{ct:.3}s")
                            })
                            .text_size(px(12.5))
                            .text_color(UI.text_muted),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            button()
                                .on_press(move || {
                                    let t = store.cursor_time_sec.get_untracked();
                                    store.seek(t);
                                })
                                .px_2p5()
                                .py_1()
                                .rounded(px(6.0))
                                .bg(UI.bg_elevated)
                                .border_1()
                                .border_color(UI.border)
                                .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
                                .active(|s| s.bg(UI.bg_active))
                                .cursor_pointer()
                                .transition_colors()
                                .child(
                                    text("跳到光标")
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(UI.text),
                                ),
                        )
                        .child(
                            button()
                                .selected(alpha_on)
                                .on_press(move || store.toggle_alpha_syntax())
                                .app_class("px-2.5 py-1 rounded-md border border-border bg-secondary hover:bg-accent active:opacity-85 selected:bg-primary selected:border-primary selected:hover:bg-primary/90 cursor-pointer transition-colors")
                                .child(
                                    text(move || {
                                        if alpha_on() {
                                            "Alpha 语法"
                                        } else {
                                            "标准 Simai"
                                        }
                                    })
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || {
                                        if alpha_on() {
                                            store.palette().accent_fg
                                        } else {
                                            store.palette().text_muted
                                        }
                                    }),
                                ),
                        ),
                ),
        )
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .bg(UI.bg_input)
                .child(
                    editor()
                        .value(move || Some(SharedString::from(store.chart_text.get())))
                        .language(SharedString::from("simai"))
                        .line_numbers(true)
                        .active_line(true)
                        .soft_wrap(move || store.settings.with(|s| s.editor_soft_wrap))
                        .font_size(move || px(store.settings.with(|s| s.editor_font_size)))
                        .font_family(SharedString::from("monospace"))
                        .classes(classes)
                        .diagnostics(move || store.editor_diagnostics())
                        .on_change(move |v: &SharedString| {
                            let next = v.to_string();
                            if next != store.chart_text.get_untracked() {
                                store.update_chart_text(next);
                            }
                        })
                        .on_selection_change(move |sels: &Vec<EditorSelection>| {
                            if let Some(first) = sels.first() {
                                store.update_cursor(first.head.line, first.head.column);
                            }
                        })
                        .flex_1()
                        .bg(UI.bg_input)
                        .text_color(UI.text),
                ),
        )
}

fn bottom_dock(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .flex_col()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(UI.bg_panel)
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_y_1()
                .gap_x_2()
                .min_h(px(36.0))
                .px_3()
                .py_0p5()
                .border_b_1()
                .border_color(UI.border)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(underline_tab(
                            store,
                            "波形与时间轴",
                            move || store.bottom_tab.get() == BottomTab::Timeline,
                            move || store.bottom_tab.set(BottomTab::Timeline),
                        ))
                        .child(underline_tab_dyn(
                            store,
                            move || format!("运行日志 ({})", store.logs.with(|v| v.len())),
                            move || store.bottom_tab.get() == BottomTab::Logs,
                            move || store.bottom_tab.set(BottomTab::Logs),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(dynamic(move || match store.bottom_tab.get() {
                            BottomTab::Timeline => view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(zoom_pill(store, "1x", 1.0))
                                .child(zoom_pill(store, "2x", 2.0))
                                .child(zoom_pill(store, "4x", 4.0))
                                .child(zoom_pill(store, "8x", 8.0))
                                .child(view().w(px(1.0)).h(px(16.0)).mx_1().bg(UI.border))
                                .child(micro_btn("设A", move || {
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
                                .child(micro_btn("设B", move || {
                                    let t = store.playhead_sec.get_untracked();
                                    let a = store
                                        .loop_range
                                        .get_untracked()
                                        .map(|(a, _)| a)
                                        .unwrap_or(0.0);
                                    if t > a + 0.1 {
                                        store.loop_range.set(Some((a, t)));
                                    }
                                }))
                                .child(micro_btn("清区间", move || {
                                    store.loop_range.set(None);
                                }))
                                .into_element(),
                            BottomTab::Logs => micro_btn("清空日志", move || {
                                store.logs.set(Vec::new());
                            })
                            .into_element(),
                        }))
                        .child(
                            button()
                                .accessibility_label(Some(SharedString::from("隐藏底部栏")))
                                .on_press(move || store.show_bottom.set(false))
                                .app_class("w-6 h-6 flex items-center justify-center rounded-md bg-transparent hover:bg-accent active:opacity-80 cursor-pointer transition-colors")
                                .child(icon(IconKind::Close, 12.0, move || {
                                    store.palette().text_muted
                                })),
                        ),
                ),
        )
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .child(dynamic(move || match store.bottom_tab.get() {
                    BottomTab::Timeline => timeline_canvas(store).into_element(),
                    BottomTab::Logs => log_console(store).into_element(),
                })),
        )
}

fn log_console(store: AppStore) -> impl IntoElement {
    scroll()
        .flex_1()
        .p_3()
        .bg(UI.bg_input)
        .child(dynamic(move || {
            let logs = store.logs.get();
            if logs.is_empty() {
                return text("暂无日志输出")
                    .text_size(px(13.0))
                    .text_color(UI.text_muted)
                    .into_element();
            }
            let mut list = view().flex_col().gap_1p5();
            for entry in logs.into_iter().rev().take(120) {
                let lvl = entry.level;
                let tag = entry.tag;
                let msg = entry.message;
                list = list.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(format!("[{tag}]"))
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(match lvl {
                                    LogLevel::Info => UI.accent,
                                    LogLevel::Warn => UI.warning,
                                    LogLevel::Error => UI.danger,
                                }),
                        )
                        .child(text(msg).text_size(px(12.5)).text_color(UI.text)),
                );
            }
            list.into_element()
        }))
}

fn underline_tab(
    store: AppStore,
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    underline_tab_dyn(store, move || label.to_owned(), active, on_press)
}

fn underline_tab_dyn(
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

fn zoom_pill(store: AppStore, label: &'static str, z: f32) -> impl IntoElement {
    let active = move || (store.timeline_zoom.get() - z).abs() < 0.05;
    button()
        .selected(active)
        .on_press(move || store.timeline_zoom.set(z))
        .app_class("px-2 py-1 rounded-md border border-border bg-secondary hover:bg-accent active:opacity-85 selected:bg-primary selected:border-primary selected:hover:bg-primary/90 cursor-pointer transition-colors")
        .child(
            text(label)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        store.palette().accent_fg
                    } else {
                        store.palette().text_muted
                    }
                }),
        )
}

fn micro_btn(label: &'static str, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .px_2p5()
        .py_1()
        .rounded(px(6.0))
        .bg(UI.bg_elevated)
        .border_1()
        .border_color(UI.border)
        .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
        .active(|s| s.bg(UI.bg_active))
        .cursor_pointer()
        .transition_colors()
        .child(
            text(label)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(UI.text),
        )
}
