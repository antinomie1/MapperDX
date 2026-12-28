//! 左侧边栏：工程与难度切换、谱面元数据编辑、快捷制谱工具与问题导航。

use mapperdx_muri::MuriAlertLevel;
use mapperdx_simai::{Difficulty, MirrorAxis};
use nsh_base::{button, input};
use nsh_core::prelude::*;

use crate::state::AppStore;
use crate::theme::hex;

pub fn sidebar_panel(store: AppStore) -> impl IntoElement {
    scroll()
        .w(px(248.0))
        .min_w(px(210.0))
        .bg(move || store.palette().bg_panel)
        .border_r_1()
        .border_color(move || store.palette().border)
        .child(
            view()
                .flex_col()
                .gap_3()
                .p_3()
                .child(section_header(store, "工程与音频"))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .child(action_btn(store, "新建", move || store.new_project()))
                        .child(action_btn(store, "打开谱面", move || {
                            store.open_maidata_dialog()
                        }))
                        .child(action_btn(store, "保存", move || {
                            store.save_maidata_dialog(false)
                        }))
                        .child(action_btn(store, "加载音频", move || {
                            store.open_bgm_dialog()
                        })),
                )
                .child(section_header(store, "难度槽位 (inote_1..7)"))
                .child(difficulty_selector(store))
                .child(section_header(store, "谱面元数据"))
                .child(metadata_form(store))
                .child(section_header(store, "制谱快捷工具"))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .child(action_btn(store, "左右镜像", move || {
                            store.apply_mirror(MirrorAxis::Horizontal)
                        }))
                        .child(action_btn(store, "上下镜像", move || {
                            store.apply_mirror(MirrorAxis::Vertical)
                        }))
                        .child(action_btn(store, "顺旋 +1", move || store.apply_rotate(1)))
                        .child(action_btn(store, "逆旋 -1", move || store.apply_rotate(-1)))
                        .child(action_btn(store, "小节排版", move || {
                            store.apply_format_beats()
                        }))
                        .child(action_btn(store, "插入 8 分段", move || {
                            store.append_snippet("{8}\n1,2,3,4,5,6,7,8,")
                        }))
                        .child(action_btn(store, "插入 Wifi", move || {
                            store.append_snippet("{4}\n1w5[4:1],,,,")
                        })),
                )
                .child(section_header(store, "语法与无理导航"))
                .child(issues_navigator(store)),
        )
}

fn section_header(store: AppStore, title: &'static str) -> impl IntoElement {
    text(title)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(11.0))
        .text_color(move || store.palette().text_muted)
}

fn action_btn(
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
                .text_size(px(11.0))
                .text_color(move || store.palette().text),
        )
}

fn difficulty_selector(store: AppStore) -> impl IntoElement {
    view().flex_col().gap_1().children(Difficulty::ALL.into_iter().map(move |diff| {
        let accent = diff.accent_color();
        let dot_col = Hsla::from(nsh_core::Rgba {
            r: accent[0],
            g: accent[1],
            b: accent[2],
            a: 1.0,
        });
        button()
            .on_press(move || store.set_difficulty(diff))
            .flex_row()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .rounded(px(4.0))
            .bg(move || {
                if store.active_difficulty.get() == diff {
                    store.palette().bg_elevated
                } else {
                    store.palette().bg_panel
                }
            })
            .border_1()
            .border_color(move || {
                if store.active_difficulty.get() == diff {
                    store.palette().accent
                } else {
                    store.palette().border
                }
            })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(view().w(px(8.0)).h(px(8.0)).rounded(px(4.0)).bg(dot_col))
                    .child(
                        text(diff.label())
                            .text_size(px(12.0))
                            .text_color(move || store.palette().text),
                    ),
            )
            .child(
                text(move || {
                    store.document.with(|d| {
                        let slot = d.slot(diff);
                        let lv = if slot.level.is_empty() {
                            "-"
                        } else {
                            slot.level.as_str()
                        };
                        let has_chart = !slot.chart_text.trim().is_empty();
                        if has_chart {
                            format!("Lv.{lv}")
                        } else {
                            "空".to_owned()
                        }
                    })
                })
                .text_size(px(11.0))
                .text_color(move || store.palette().text_muted),
            )
    }))
}

fn metadata_form(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_2()
        .child(meta_field(
            store,
            "曲名 (title)",
            move || store.document.with(|d| d.title.clone()),
            move |v| {
                store.document.update(|d| d.title = v);
                store.dirty.set(true);
            },
        ))
        .child(meta_field(
            store,
            "曲师 (artist)",
            move || store.document.with(|d| d.artist.clone()),
            move |v| {
                store.document.update(|d| d.artist = v);
                store.dirty.set(true);
            },
        ))
        .child(meta_field(
            store,
            "谱师 (des)",
            move || store.document.with(|d| d.designer.clone()),
            move |v| {
                store.document.update(|d| d.designer = v);
                store.dirty.set(true);
            },
        ))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(
                    view().flex_1().child(meta_field(
                        store,
                        "首拍偏移 (first)",
                        move || store.document.with(|d| format!("{:.3}", d.first_offset_sec)),
                        move |v| {
                            if let Ok(sec) = v.trim().parse::<f64>() {
                                store.document.update(|d| d.first_offset_sec = sec);
                                store.dirty.set(true);
                                store.reparse_current_chart();
                            }
                        },
                    )),
                )
                .child(
                    view().flex_1().child(meta_field(
                        store,
                        "等级 (lv)",
                        move || {
                            let diff = store.active_difficulty.get();
                            store.document.with(|d| d.slot(diff).level.clone())
                        },
                        move |v| {
                            let diff = store.active_difficulty.get_untracked();
                            store.document.update(|d| d.slot_mut(diff).level = v);
                            store.dirty.set(true);
                        },
                    )),
                ),
        )
}

fn meta_field(
    store: AppStore,
    label: &'static str,
    get_val: impl Fn() -> String + 'static,
    on_change: impl Fn(String) + 'static,
) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .child(
            text(label)
                .text_size(px(10.0))
                .text_color(move || store.palette().text_muted),
        )
        .child(
            input()
                .value(get_val)
                .on_change(move |v: &str| on_change(v.to_owned()))
                .px_2()
                .py_1()
                .rounded(px(4.0))
                .bg(move || store.palette().bg_input)
                .border_1()
                .border_color(move || store.palette().border)
                .text_size(px(12.0))
                .text_color(move || store.palette().text),
        )
}

fn issues_navigator(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .child(
            text(move || {
                let syn_n = store.diagnostics.with(|v| v.len());
                let muri_s = store.muri_report.with(|r| r.summary.clone());
                format!(
                    "语法诊断: {syn_n} | 无理: {} | 警告: {}",
                    muri_s.muri_count, muri_s.warning_count
                )
            })
            .text_size(px(11.0))
            .text_color(move || store.palette().text_muted),
        )
        .child(dynamic(move || {
            let muri = store.muri_report.get();
            let diags = store.diagnostics.get();
            let mut rows: Vec<(bool, String, f64)> = Vec::new();
            for d in diags.iter().take(12) {
                rows.push((
                    true,
                    format!("L{}: {}", d.span.line, d.message),
                    d.time_sec.unwrap_or(0) as f64 / 1000.0,
                ));
            }
            for md in muri.diagnostics.iter().take(18) {
                rows.push((
                    md.level == MuriAlertLevel::Muri,
                    format!("[{}] L{}: {}", md.kind.label_zh(), md.span.line, md.title),
                    md.time_sec,
                ));
            }
            if rows.is_empty() {
                return view()
                    .p_2()
                    .rounded(px(4.0))
                    .bg(move || store.palette().bg_input)
                    .child(
                        text("无语法错误与无理冲突")
                            .text_size(px(11.0))
                            .text_color(move || store.palette().success),
                    )
                    .into_element();
            }
            view()
                .flex_col()
                .gap_1()
                .children(rows.into_iter().map(move |(is_err, label, t_sec)| {
                    button()
                        .on_press(move || store.seek(t_sec))
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(move || store.palette().bg_input)
                        .border_1()
                        .border_color(if is_err { hex(0xA63434) } else { hex(0x8A6D24) })
                        .child(
                            text(label)
                                .text_size(px(11.0))
                                .text_color(if is_err {
                                    store.palette().danger
                                } else {
                                    store.palette().warning
                                }),
                        )
                }))
                .into_element()
        }))
}
