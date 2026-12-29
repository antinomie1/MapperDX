//! 底部单行状态栏（清晰字号 + 悬停高亮状态按钮 + Alpha 无理禁用提示）。

use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{AppStore, SidebarSection};
use crate::theme::UI;

pub fn status_bar(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(30.0))
        .px_3p5()
        .bg(UI.bg_activity)
        .border_t_1()
        .border_color(UI.border)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_4()
                .child(
                    text(move || {
                        let line = store.cursor_line.get();
                        let col = store.cursor_col.get();
                        let ct = store.cursor_time_sec.get();
                        format!("行 {line}, 列 {col}  ({ct:.3}s)")
                    })
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
                )
                .child(
                    text(move || {
                        let st = store.stats.get();
                        format!(
                            "物量 {}  ·  峰值 {:.1} NPS  ·  BPM {:.0}",
                            st.total_notes, st.peak_nps, st.max_bpm
                        )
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
                            store.show_sidebar.set(true);
                            store.sidebar_section.set(SidebarSection::Diagnostics);
                        })
                        .px_2()
                        .py_0p5()
                        .rounded(px(5.0))
                        .hover(|s| s.bg(UI.bg_hover))
                        .active(|s| s.bg(UI.bg_active))
                        .cursor_pointer()
                        .transition_colors()
                        .child(
                            text(move || {
                                let alpha_on = store.settings.with(|s| s.enable_alpha_syntax);
                                let syn_n = store.diagnostics.with(|v| v.len());
                                if alpha_on {
                                    if syn_n == 0 {
                                        "语法: 正常 · 无理已禁用".to_owned()
                                    } else {
                                        format!("语法错误 {syn_n} · 无理已禁用")
                                    }
                                } else {
                                    let muri_n = store.muri_report.with(|r| r.summary.muri_count);
                                    let warn_n =
                                        store.muri_report.with(|r| r.summary.warning_count);
                                    if syn_n == 0 && muri_n == 0 && warn_n == 0 {
                                        "无理/语法: 正常".to_owned()
                                    } else {
                                        format!("错误 {syn_n} · 无理 {muri_n} · 警告 {warn_n}")
                                    }
                                }
                            })
                            .text_size(px(12.5))
                            .text_color(move || {
                                let alpha_on = store.settings.with(|s| s.enable_alpha_syntax);
                                let has_muri = !alpha_on
                                    && store.muri_report.with(|r| r.summary.muri_count > 0);
                                let has_err =
                                    store.diagnostics.with(|v| !v.is_empty()) || has_muri;
                                if has_err {
                                    store.palette().danger
                                } else {
                                    store.palette().success
                                }
                            }),
                        ),
                )
                .child(
                    button()
                        .on_press(move || store.toggle_alpha_syntax())
                        .px_2()
                        .py_0p5()
                        .rounded(px(5.0))
                        .hover(|s| s.bg(UI.bg_hover))
                        .active(|s| s.bg(UI.bg_active))
                        .cursor_pointer()
                        .transition_colors()
                        .child(
                            text(move || {
                                if store.settings.with(|s| s.enable_alpha_syntax) {
                                    "Alpha: 开"
                                } else {
                                    "Alpha: 关"
                                }
                            })
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                if store.settings.with(|s| s.enable_alpha_syntax) {
                                    store.palette().accent
                                } else {
                                    store.palette().text_muted
                                }
                            }),
                        ),
                )
                .child(
                    text(move || {
                        let hw = store
                            .encoder_probe
                            .with(|p| p.encoders.iter().any(|e| e.is_hardware));
                        if hw { "硬编就绪" } else { "软编就绪" }
                    })
                    .px_1p5()
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
                ),
        )
}
