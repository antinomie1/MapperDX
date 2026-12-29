//! 左侧 Activity Bar + 低信息密度可折叠单视图侧边栏（原生悬停高亮与清晰排版）。

use mapperdx_muri::MuriAlertLevel;
use mapperdx_simai::{DiagnosticSeverity, Difficulty, MirrorAxis};
use nsh_base::{button, input};
use nsh_core::prelude::*;

use crate::state::{AppStore, SidebarSection};
use crate::theme::UI;
use crate::ui::icons::{IconKind, icon};

/// 52px 活动图标栏：点击图标切换对应面板，再次点击当前项折叠侧边栏。
pub fn activity_bar(store: AppStore) -> impl IntoElement {
    view()
        .w(px(52.0))
        .flex_col()
        .items_center()
        .justify_between()
        .py_2p5()
        .bg(UI.bg_activity)
        .border_r_1()
        .border_color(UI.border)
        .child(
            view()
                .flex_col()
                .items_center()
                .gap_1p5()
                .child(activity_btn(
                    store,
                    IconKind::Chart,
                    "工程与难度",
                    SidebarSection::Explorer,
                    false,
                ))
                .child(activity_btn(
                    store,
                    IconKind::Metadata,
                    "曲目元数据",
                    SidebarSection::Metadata,
                    false,
                ))
                .child(activity_btn(
                    store,
                    IconKind::Diagnostics,
                    "语法与无理诊断",
                    SidebarSection::Diagnostics,
                    true,
                ))
                .child(activity_btn(
                    store,
                    IconKind::Tools,
                    "变换与模板",
                    SidebarSection::Tools,
                    false,
                )),
        )
        .child(
            view()
                .flex_col()
                .items_center()
                .gap_1p5()
                .child(
                    button()
                        .accessibility_label(Some(SharedString::from("导出视频")))
                        .selected(move || store.export_modal_open.get())
                        .on_press(move || store.export_modal_open.set(true))
                        .app_class("w-[38px] h-[38px] flex items-center justify-center rounded-lg bg-transparent hover:bg-accent active:opacity-80 selected:bg-secondary selected:border selected:border-border selected:hover:bg-accent cursor-pointer transition-colors")
                        .child(icon(IconKind::Video, 19.0, move || {
                            if store.export_modal_open.get() {
                                store.palette().accent
                            } else {
                                store.palette().text_muted
                            }
                        })),
                )
                .child(
                    button()
                        .accessibility_label(Some(SharedString::from("偏好设置")))
                        .selected(move || store.settings_open.get())
                        .on_press(move || store.settings_open.set(true))
                        .app_class("w-[38px] h-[38px] flex items-center justify-center rounded-lg bg-transparent hover:bg-accent active:opacity-80 selected:bg-secondary selected:border selected:border-border selected:hover:bg-accent cursor-pointer transition-colors")
                        .child(icon(IconKind::Settings, 19.0, move || {
                            if store.settings_open.get() {
                                store.palette().accent
                            } else {
                                store.palette().text_muted
                            }
                        })),
                ),
        )
}

fn activity_btn(
    store: AppStore,
    kind: IconKind,
    label: &'static str,
    section: SidebarSection,
    show_diag_dot: bool,
) -> impl IntoElement {
    let is_active = move || store.show_sidebar.get() && store.sidebar_section.get() == section;
    button()
        .accessibility_label(Some(SharedString::from(label)))
        .selected(is_active)
        .on_press(move || {
            if store.show_sidebar.get_untracked()
                && store.sidebar_section.get_untracked() == section
            {
                store.show_sidebar.set(false);
            } else {
                store.sidebar_section.set(section);
                store.show_sidebar.set(true);
            }
        })
        .app_class("w-[38px] h-[38px] relative flex items-center justify-center rounded-lg bg-transparent hover:bg-accent active:opacity-80 selected:bg-secondary selected:hover:bg-accent cursor-pointer transition-colors")
        .child(dynamic(move || {
            if is_active() {
                view()
                    .absolute()
                    .left(px(-6.0))
                    .top(px(8.0))
                    .bottom(px(8.0))
                    .w(px(3.0))
                    .rounded(px(2.0))
                    .bg(UI.accent)
                    .into_element()
            } else {
                view().into_element()
            }
        }))
        .child(icon(kind, 20.0, move || {
            if is_active() {
                store.palette().accent
            } else {
                store.palette().text_muted
            }
        }))
        .child(dynamic(move || {
            let alpha_on = store.settings.with(|s| s.enable_alpha_syntax);
            let has_muri = !alpha_on && store.muri_report.with(|r| r.summary.muri_count > 0);
            if show_diag_dot && (store.diagnostics.with(|v| !v.is_empty()) || has_muri) {
                view()
                    .absolute()
                    .top(px(6.0))
                    .right(px(6.0))
                    .w(px(7.0))
                    .h(px(7.0))
                    .rounded(px(4.0))
                    .bg(UI.danger)
                    .into_element()
            } else {
                view().into_element()
            }
        }))
}

/// 可折叠、可拖拽调整宽度的侧边栏主内容。
pub fn sidebar_panel(store: AppStore) -> impl IntoElement {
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
                .h(px(38.0))
                .px_3p5()
                .border_b_1()
                .border_color(UI.border)
                .child(
                    text(move || match store.sidebar_section.get() {
                        SidebarSection::Explorer => "工程与难度",
                        SidebarSection::Metadata => "曲目元数据",
                        SidebarSection::Diagnostics => "语法与无理诊断",
                        SidebarSection::Tools => "变换与代码模板",
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.0))
                    .text_color(UI.text),
                )
                .child(
                    button()
                        .accessibility_label(Some(SharedString::from("折叠侧边栏")))
                        .on_press(move || store.show_sidebar.set(false))
                        .app_class("w-6 h-6 flex items-center justify-center rounded-md bg-transparent hover:bg-accent active:opacity-80 cursor-pointer transition-colors")
                        .child(icon(IconKind::Close, 12.0, move || {
                            store.palette().text_muted
                        })),
                ),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .p_3p5()
                .child(dynamic(move || match store.sidebar_section.get() {
                    SidebarSection::Explorer => explorer_view(store).into_element(),
                    SidebarSection::Metadata => metadata_view(store).into_element(),
                    SidebarSection::Diagnostics => diagnostics_view(store).into_element(),
                    SidebarSection::Tools => tools_view(store).into_element(),
                })),
        )
}

fn explorer_view(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_4()
        .child(
            view()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(10.0))
                .bg(UI.bg_input)
                .border_1()
                .border_color(UI.border)
                .child(
                    text(move || {
                        store
                            .maidata_path
                            .get()
                            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
                            .unwrap_or_else(|| "未保存示例工程".to_owned())
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.5))
                    .text_color(UI.text),
                )
                .child(
                    text(move || {
                        store
                            .bgm_path
                            .get()
                            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
                            .map(|f| format!("BGM: {f}"))
                            .unwrap_or_else(|| "BGM: 未加载（使用内置打击音）".to_owned())
                    })
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1p5()
                        .pt_1p5()
                        .child(compact_action_btn(store, IconKind::Folder, "打开", move || {
                            store.open_maidata_dialog()
                        }))
                        .child(compact_action_btn(store, IconKind::Music, "音频", move || {
                            store.open_bgm_dialog()
                        }))
                        .child(compact_action_btn(store, IconKind::Save, "保存", move || {
                            store.save_maidata_dialog(false)
                        })),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_2()
                .child(section_label("难度列表 (inote_1..7)"))
                .child(difficulty_list(store)),
        )
}

fn difficulty_list(store: AppStore) -> impl IntoElement {
    let mut col = view().flex_col().gap_1();
    for diff in Difficulty::ALL {
        let is_selected = move || store.active_difficulty.get() == diff;
        col = col.child(
            button()
                .selected(is_selected)
                .on_press(move || store.set_difficulty(diff))
                .app_class("flex flex-row items-center justify-between px-3 py-2 rounded-lg border border-transparent bg-transparent hover:bg-accent active:opacity-85 selected:bg-secondary selected:border-primary selected:hover:bg-accent cursor-pointer transition-colors")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .child(
                            view()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(4.0))
                                .bg(diff_dot_color(diff)),
                        )
                        .child(
                            text(diff.label())
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if is_selected() {
                                        store.palette().text
                                    } else {
                                        store.palette().text_muted
                                    }
                                }),
                        ),
                )
                .child(
                    text(move || {
                        let doc = store.document.get();
                        let slot = doc.slot(diff);
                        let has_notes = !slot.chart_text.trim().is_empty();
                        if !slot.level.is_empty() {
                            format!("Lv.{}", slot.level)
                        } else if has_notes {
                            "已编写".to_owned()
                        } else {
                            "—".to_owned()
                        }
                    })
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
                ),
        );
    }
    col
}

fn diff_dot_color(diff: Difficulty) -> Hsla {
    use crate::theme::hex;
    match diff {
        Difficulty::Easy => hex(0x4CC9F0),
        Difficulty::Basic => hex(0x4ADE80),
        Difficulty::Advanced => hex(0xFACC15),
        Difficulty::Expert => hex(0xFB7185),
        Difficulty::Master => hex(0xC084FC),
        Difficulty::ReMaster => hex(0x94A3B8),
        Difficulty::Utage => hex(0x38BDF8),
    }
}

fn metadata_view(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_3p5()
        .child(meta_field(
            "曲名 (&title)",
            move || store.document.with(|d| d.title.clone()),
            move |v| {
                store.document.update(|d| d.title = v);
                store.dirty.set(true);
            },
        ))
        .child(meta_field(
            "曲师 (&artist)",
            move || store.document.with(|d| d.artist.clone()),
            move |v| {
                store.document.update(|d| d.artist = v);
                store.dirty.set(true);
            },
        ))
        .child(meta_field(
            "谱师 (&des)",
            move || store.document.with(|d| d.designer.clone()),
            move |v| {
                store.document.update(|d| d.designer = v);
                store.dirty.set(true);
            },
        ))
        .child(meta_field(
            "全曲 BPM (&wholebpm)",
            move || {
                store
                    .document
                    .with(|d| d.whole_bpm.map(|b| format!("{b}")).unwrap_or_default())
            },
            move |v| {
                let parsed = v.trim().parse::<f64>().ok();
                store.document.update(|d| d.whole_bpm = parsed);
                store.dirty.set(true);
                store.reparse_current_chart();
            },
        ))
        .child(meta_field(
            "首拍偏移 (&first，秒)",
            move || store.document.with(|d| format!("{:.3}", d.first_offset_sec)),
            move |v| {
                if let Ok(sec) = v.trim().parse::<f64>() {
                    store.document.update(|d| d.first_offset_sec = sec);
                    store.dirty.set(true);
                    store.reparse_current_chart();
                }
            },
        ))
        .child(meta_field(
            "当前难度定数 (&lv)",
            move || {
                let diff = store.active_difficulty.get();
                store.document.with(|d| d.slot(diff).level.clone())
            },
            move |v| {
                let diff = store.active_difficulty.get_untracked();
                store.document.update(|d| d.slot_mut(diff).level = v);
                store.dirty.set(true);
            },
        ))
}

fn diagnostics_view(store: AppStore) -> impl IntoElement {
    let alpha_on = move || store.settings.with(|s| s.enable_alpha_syntax);

    view()
        .flex_col()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    text(move || {
                        let syn = store.diagnostics.with(|d| d.len());
                        if alpha_on() {
                            format!("语法 {syn} · 无理已禁用")
                        } else {
                            let m = store.muri_report.with(|r| r.summary.muri_count);
                            let w = store.muri_report.with(|r| r.summary.warning_count);
                            format!("语法 {syn} · 无理 {m} · 警告 {w}")
                        }
                    })
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
                )
                .child(
                    button()
                        .disabled(alpha_on)
                        .on_press(move || store.run_muri_now())
                        .px_2p5()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(UI.accent)
                        .hover(|s| s.bg(UI.accent_hover))
                        .active(|s| s.bg(UI.accent_active))
                        .disabled_style(|s| s.opacity(0.45))
                        .cursor_pointer()
                        .transition_colors()
                        .child(
                            text("重新检测")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(UI.accent_fg),
                        ),
                ),
        )
        .child(dynamic(move || {
            let is_alpha = alpha_on();
            let syn = store.diagnostics.get();
            let muri = store.muri_report.get();

            let mut list = view().flex_col().gap_2();

            if is_alpha {
                list = list.child(
                    view()
                        .p_3()
                        .rounded(px(8.0))
                        .bg(UI.bg_input)
                        .border_1()
                        .border_color(UI.border)
                        .child(
                            text("当前已开启 Alpha 扩展语法，无理检测已自动禁用。关闭 Alpha 后将恢复无理分析。")
                                .text_size(px(12.5))
                                .text_color(UI.text_muted),
                        ),
                );
            }

            if syn.is_empty() && (is_alpha || muri.diagnostics.is_empty()) {
                list = list.child(
                    view()
                        .p_3()
                        .rounded(px(8.0))
                        .bg(UI.bg_input)
                        .child(
                            text(if is_alpha {
                                "当前谱面无语法错误"
                            } else {
                                "当前谱面无语法错误与无理配置"
                            })
                            .text_size(px(13.0))
                            .text_color(UI.success),
                        ),
                );
                return list.into_element();
            }

            for d in syn.into_iter().take(40) {
                let is_err = d.severity == DiagnosticSeverity::Error;
                list = list.child(
                    view()
                        .flex_col()
                        .gap_1()
                        .p_2p5()
                        .rounded(px(8.0))
                        .bg(UI.bg_input)
                        .border_l_1()
                        .border_color(if is_err { UI.danger } else { UI.warning })
                        .child(
                            text(format!("语法 · L{}:C{}", d.span.line, d.span.col))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_err { UI.danger } else { UI.warning }),
                        )
                        .child(
                            text(d.message)
                                .text_size(px(12.5))
                                .text_color(UI.text),
                        ),
                );
            }

            if !is_alpha {
                for md in muri.diagnostics.iter().take(60) {
                    let t = md.time_sec;
                    let is_muri = md.level == MuriAlertLevel::Muri;
                    let tag = format!("{} · {:.2}s", md.kind.label_zh(), md.time_sec);
                    let msg = md.detail.clone();
                    list = list.child(
                        button()
                            .on_press(move || store.seek(t))
                            .flex_col()
                            .items_start()
                            .gap_1()
                            .p_2p5()
                            .rounded(px(8.0))
                            .bg(UI.bg_input)
                            .hover(|s| s.bg(UI.bg_hover))
                            .active(|s| s.bg(UI.bg_active))
                            .cursor_pointer()
                            .transition_colors()
                            .border_l_1()
                            .border_color(if is_muri { UI.danger } else { UI.warning })
                            .child(
                                text(tag)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if is_muri { UI.danger } else { UI.warning }),
                            )
                            .child(text(msg).text_size(px(12.5)).text_color(UI.text)),
                    );
                }
            }
            list.into_element()
        }))
}

fn tools_view(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_4()
        .child(
            view()
                .flex_col()
                .gap_2()
                .child(section_label("盘面几何变换"))
                .child(
                    view()
                        .flex_row()
                        .gap_1p5()
                        .child(tool_btn("左右镜像", move || {
                            store.apply_mirror(MirrorAxis::Horizontal)
                        }))
                        .child(tool_btn("上下镜像", move || {
                            store.apply_mirror(MirrorAxis::Vertical)
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1p5()
                        .child(tool_btn("180° 翻转", move || {
                            store.apply_mirror(MirrorAxis::Rotate180)
                        }))
                        .child(tool_btn("旋转 -1", move || store.apply_rotate(-1)))
                        .child(tool_btn("旋转 +1", move || store.apply_rotate(1))),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_2()
                .child(section_label("代码规范与兼容"))
                .child(tool_btn("按小节整理排版", move || {
                    store.apply_format_beats()
                }))
                .child(tool_btn("剥离 Alpha 扩展语法", move || {
                    store.apply_strip_alpha()
                })),
        )
        .child(
            view()
                .flex_col()
                .gap_2()
                .child(section_label("快捷谱面模板"))
                .child(tool_btn("+ 8 分交互 Tap", move || {
                    store.append_snippet("{8}1,2,3,4,5,6,7,8,")
                }))
                .child(tool_btn("+ 同押大风车 Slide", move || {
                    store.append_snippet("{4}1-5[4:1]/5-1[4:1],,3-7[4:1]/7-3[4:1],,")
                }))
                .child(tool_btn("+ Wifi 扇形 + TouchHold", move || {
                    store.append_snippet("{4}1w5[4:1],,Chf[2:1],,")
                }))
                .child(tool_btn("+ Alpha 镜头特效段落", move || {
                    store.append_snippet("<fx:zoom:1.15:0.5:0.5:1><fx:bloom:1.2:0.5>1b/5b,")
                })),
        )
}

fn meta_field(
    label: &'static str,
    get: impl Fn() -> String + 'static,
    set: impl Fn(String) + 'static,
) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1p5()
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(UI.text_muted),
        )
        .child(
            input()
                .value(get)
                .on_change(move |v: &str| set(v.to_owned()))
                .h(px(34.0))
                .px_3()
                .rounded(px(8.0))
                .text_size(px(13.5))
                .bg(UI.bg_input)
                .border_1()
                .border_color(UI.border)
                .focus(|s| s.border_color(UI.accent))
                .text_color(UI.text),
        )
}

fn section_label(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(UI.text_muted)
}

fn compact_action_btn(
    store: AppStore,
    kind: IconKind,
    label: &'static str,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .flex_1()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1()
        .px_1p5()
        .py_1p5()
        .rounded(px(6.0))
        .bg(UI.bg_elevated)
        .border_1()
        .border_color(UI.border)
        .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
        .active(|s| s.bg(UI.bg_active))
        .cursor_pointer()
        .transition_colors()
        .child(icon(kind, 13.0, move || store.palette().accent))
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(UI.text),
        )
}

fn tool_btn(label: &'static str, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .flex_1()
        .py_2()
        .px_3()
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
        .child(
            text(label)
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(UI.text),
        )
}
