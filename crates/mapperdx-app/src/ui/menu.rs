//! 原生顶部菜单栏与快捷操作工具栏（完整 `nsh-base::MenuBar` 语义悬停高亮 + Alpha 模式禁用无理项）。

use mapperdx_simai::MirrorAxis;
use nsh_base::{button, menu_bar};
use nsh_core::element::desktop::{MenuItem, set_application_menu};
use nsh_core::prelude::*;

use crate::state::{AppStore, BottomTab, SidebarSection};
use crate::theme::UI;
use crate::ui::icons::{IconKind, icon};

pub fn register_app_menu(store: AppStore) {
    effect(move || {
        let alpha_on = store.settings.with(|s| s.enable_alpha_syntax);
        let muri_overlay = !alpha_on && store.settings.with(|s| s.player.show_muri_overlay);
        let sidebar_on = store.show_sidebar.get();
        let bottom_on = store.show_bottom.get();
        let right_bottom_on = store.show_right_bottom.get();

        let menus = vec![
            MenuItem::submenu(
                "文件",
                [
                    MenuItem::new("新建示例工程")
                        .shortcut("Mod+N")
                        .on_select(move || store.new_project()),
                    MenuItem::new("打开 maidata.txt...")
                        .shortcut("Mod+O")
                        .on_select(move || store.open_maidata_dialog()),
                    MenuItem::new("加载背景音频 (BGM)...")
                        .on_select(move || store.open_bgm_dialog()),
                    MenuItem::separator(),
                    MenuItem::new("保存谱面")
                        .shortcut("Mod+S")
                        .on_select(move || store.save_maidata_dialog(false)),
                    MenuItem::new("另存为...")
                        .shortcut("Mod+Shift+S")
                        .on_select(move || store.save_maidata_dialog(true)),
                    MenuItem::separator(),
                    MenuItem::new("导出视频 (硬编 / 软编)...")
                        .shortcut("Mod+E")
                        .on_select(move || store.export_modal_open.set(true)),
                    MenuItem::new("导出纯净 Simai（移除 Alpha 特效）...")
                        .on_select(move || store.export_plain_simai_dialog()),
                ],
            ),
            MenuItem::submenu(
                "编辑",
                [
                    MenuItem::new("左右镜像盘面")
                        .on_select(move || store.apply_mirror(MirrorAxis::Horizontal)),
                    MenuItem::new("上下镜像盘面")
                        .on_select(move || store.apply_mirror(MirrorAxis::Vertical)),
                    MenuItem::new("中心 180° 翻转")
                        .on_select(move || store.apply_mirror(MirrorAxis::Rotate180)),
                    MenuItem::separator(),
                    MenuItem::new("顺时针旋转 +1 键").on_select(move || store.apply_rotate(1)),
                    MenuItem::new("逆时针旋转 -1 键").on_select(move || store.apply_rotate(-1)),
                    MenuItem::separator(),
                    MenuItem::new("按小节整理排版").on_select(move || store.apply_format_beats()),
                    MenuItem::new("剥离 Alpha 扩展语法")
                        .on_select(move || store.apply_strip_alpha()),
                ],
            ),
            MenuItem::submenu(
                "播放",
                [
                    MenuItem::new("播放 / 暂停")
                        .shortcut("Space")
                        .on_select(move || store.toggle_play()),
                    MenuItem::new("停止并回到起点").on_select(move || store.stop_play()),
                    MenuItem::separator(),
                    MenuItem::new("快退 2 秒").on_select(move || store.step_time(-2.0)),
                    MenuItem::new("快进 2 秒").on_select(move || store.step_time(2.0)),
                    MenuItem::new("定位到当前光标时间").on_select(move || {
                        let t = store.cursor_time_sec.get_untracked();
                        store.seek(t);
                    }),
                ],
            ),
            MenuItem::submenu(
                "分析",
                [
                    MenuItem::new(if alpha_on {
                        "运行无理分析（Alpha 下已禁用）"
                    } else {
                        "运行无理分析"
                    })
                    .shortcut("F5")
                    .disabled(alpha_on)
                    .on_select(move || store.run_muri_now()),
                    MenuItem::new(if alpha_on {
                        "播放器叠加无理垫片（Alpha 下已禁用）"
                    } else {
                        "播放器叠加无理垫片"
                    })
                    .checked(muri_overlay)
                    .disabled(alpha_on)
                    .on_select(move || store.toggle_muri_overlay()),
                    MenuItem::separator(),
                    MenuItem::new("启用 Alpha 扩展语法")
                        .checked(alpha_on)
                        .on_select(move || store.toggle_alpha_syntax()),
                ],
            ),
            MenuItem::submenu(
                "视图",
                [
                    MenuItem::new("显示左侧边栏")
                        .checked(sidebar_on)
                        .on_select(move || store.show_sidebar.set(!sidebar_on)),
                    MenuItem::new("显示底部波形与日志区")
                        .checked(bottom_on)
                        .on_select(move || store.show_bottom.set(!bottom_on)),
                    MenuItem::new("显示右侧统计与无理区")
                        .checked(right_bottom_on)
                        .on_select(move || store.show_right_bottom.set(!right_bottom_on)),
                    MenuItem::separator(),
                    MenuItem::new("聚焦波形与时间轴").on_select(move || {
                        store.show_bottom.set(true);
                        store.bottom_tab.set(BottomTab::Timeline);
                    }),
                    MenuItem::new("聚焦日志控制台").on_select(move || {
                        store.show_bottom.set(true);
                        store.bottom_tab.set(BottomTab::Logs);
                    }),
                    MenuItem::new("打开诊断面板").on_select(move || {
                        store.show_sidebar.set(true);
                        store.sidebar_section.set(SidebarSection::Diagnostics);
                    }),
                ],
            ),
            MenuItem::submenu(
                "设置",
                [MenuItem::new("偏好设置...")
                    .shortcut("Mod+,")
                    .on_select(move || store.settings_open.set(true))],
            ),
        ];

        set_application_menu(menus);
    });
}

/// 顶部菜单与工具栏（左：品牌 + 原生主题化菜单栏；中：工程与难度状态药丸；右：布局/导出/齿轮设置）。
pub fn top_menu_bar(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(42.0))
        .px_3p5()
        .bg(UI.bg_activity)
        .border_b_1()
        .border_color(UI.border)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    text("MapperDX")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(15.0))
                        .text_color(UI.accent),
                )
                .child(
                    menu_bar()
                        .title_class("px-3 py-1.5 text-[13.5px] font-medium rounded-md cursor-pointer text-foreground hover:bg-accent hover:text-accent-foreground aria-expanded:bg-accent aria-expanded:text-accent-foreground transition-colors")
                        .popup_class("min-w-[248px] p-1.5 rounded-xl bg-popover text-popover-foreground border border-border shadow-xl")
                        .item_class("flex flex-row items-center gap-2.5 px-3 py-2 text-[13.5px] rounded-lg cursor-pointer text-popover-foreground hover:bg-accent hover:text-accent-foreground focus:bg-accent focus:text-accent-foreground disabled:opacity-40 transition-colors")
                        .shortcut_class("ml-auto pl-6 text-xs text-muted-foreground")
                        .check_class("w-4 text-sm font-bold text-primary")
                        .separator_class("my-1.5 h-px bg-border"),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3p5()
                .py_1()
                .rounded(px(8.0))
                .bg(UI.bg_panel)
                .border_1()
                .border_color(UI.border)
                .child(
                    text(move || {
                        let doc = store.document.get();
                        let diff = store.active_difficulty.get();
                        let lv = doc.slot(diff).level.clone();
                        let dirty = if store.dirty.get() { " •" } else { "" };
                        if lv.is_empty() {
                            format!("{} — {}{dirty}", doc.title, diff.label())
                        } else {
                            format!("{} — {} Lv.{lv}{dirty}", doc.title, diff.label())
                        }
                    })
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(UI.text),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(top_icon_btn(
                    store,
                    IconKind::SidebarToggle,
                    "切换侧边栏",
                    move || store.show_sidebar.get(),
                    move || {
                        let v = store.show_sidebar.get_untracked();
                        store.show_sidebar.set(!v);
                    },
                ))
                .child(top_icon_btn(
                    store,
                    IconKind::BottomToggle,
                    "切换底部波形与日志区",
                    move || store.show_bottom.get(),
                    move || {
                        let v = store.show_bottom.get_untracked();
                        store.show_bottom.set(!v);
                    },
                ))
                .child(view().w(px(1.0)).h(px(18.0)).mx_1().bg(UI.border))
                .child(top_icon_btn(
                    store,
                    IconKind::Video,
                    "导出视频",
                    move || store.export_modal_open.get(),
                    move || store.export_modal_open.set(true),
                ))
                .child(top_icon_btn(
                    store,
                    IconKind::Settings,
                    "偏好设置",
                    move || store.settings_open.get(),
                    move || store.settings_open.set(true),
                )),
        )
}

fn top_icon_btn(
    store: AppStore,
    kind: IconKind,
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(Some(SharedString::from(label)))
        .selected(active)
        .on_press(on_press)
        .app_class("w-8 h-8 flex items-center justify-center rounded-md bg-transparent hover:bg-accent active:opacity-80 selected:bg-secondary selected:border selected:border-border selected:hover:bg-accent cursor-pointer transition-colors")
        .child(icon(kind, 16.0, move || {
            if active() {
                store.palette().accent
            } else {
                store.palette().text_muted
            }
        }))
}
