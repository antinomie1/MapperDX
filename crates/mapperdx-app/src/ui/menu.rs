//! 跨平台顶部应用菜单栏（macOS 使用系统菜单栏，Linux/Windows 在窗口顶部原生绘制）。

use mapperdx_simai::MirrorAxis;
use nsh_base::menu_bar;
use nsh_core::element::desktop::{MenuItem, set_application_menu};
use nsh_core::prelude::*;

use crate::state::{AppStore, BottomTab, RightBottomTab};

/// 注册应用级系统菜单（供 macOS 系统栏和 Linux/Windows `MenuBar` 共用）。
pub fn register_app_menu(store: AppStore) {
    effect(move || {
        let alpha_on = store.settings.with(|s| s.enable_alpha_syntax);
        let muri_overlay = store.settings.with(|s| s.player.show_muri_overlay);
        let sidebar_on = store.show_sidebar.get();
        let bottom_on = store.show_bottom.get();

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
                    MenuItem::new("导出视频 (硬编/软编)...")
                        .shortcut("Mod+E")
                        .on_select(move || store.export_video_dialog()),
                    MenuItem::new("导出纯净 Simai（去除 Alpha 特效）...")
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
                    MenuItem::new("顺时针旋转 +1 键")
                        .on_select(move || store.apply_rotate(1)),
                    MenuItem::new("逆时针旋转 -1 键")
                        .on_select(move || store.apply_rotate(-1)),
                    MenuItem::separator(),
                    MenuItem::new("按小节整理排版")
                        .on_select(move || store.apply_format_beats()),
                    MenuItem::new("移除当前谱面 Alpha 特效")
                        .on_select(move || store.apply_strip_alpha()),
                ],
            ),
            MenuItem::submenu(
                "播放",
                [
                    MenuItem::new("播放 / 暂停")
                        .shortcut("Space")
                        .on_select(move || store.toggle_play()),
                    MenuItem::new("停止并回到起点")
                        .on_select(move || store.stop_play()),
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
                    MenuItem::new("立即运行无理分析")
                        .shortcut("F5")
                        .on_select(move || store.run_muri_now()),
                    MenuItem::new("播放器叠加无理触控区")
                        .checked(muri_overlay)
                        .on_select(move || store.toggle_muri_overlay()),
                    MenuItem::separator(),
                    MenuItem::new("启用 Alpha 扩展语法（MajdataViewAlpha）")
                        .checked(alpha_on)
                        .on_select(move || store.toggle_alpha_syntax()),
                ],
            ),
            MenuItem::submenu(
                "视图",
                [
                    MenuItem::new("显示左侧栏")
                        .checked(sidebar_on)
                        .on_select(move || store.show_sidebar.set(!sidebar_on)),
                    MenuItem::new("显示底部频谱与日志区")
                        .checked(bottom_on)
                        .on_select(move || store.show_bottom.set(!bottom_on)),
                    MenuItem::separator(),
                    MenuItem::new("切换到频谱图与时间轴").on_select(move || {
                        store.show_bottom.set(true);
                        store.bottom_tab.set(BottomTab::Timeline);
                    }),
                    MenuItem::new("切换到日志输出").on_select(move || {
                        store.show_bottom.set(true);
                        store.bottom_tab.set(BottomTab::Logs);
                    }),
                    MenuItem::new("切换到视频导出面板").on_select(move || {
                        store.right_bottom_tab.set(RightBottomTab::Export);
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

/// 窗口顶部菜单栏 + 紧凑快捷状态条。
pub fn top_menu_bar(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(34.0))
        .px_2()
        .bg(move || store.palette().bg_panel)
        .border_b_1()
        .border_color(move || store.palette().border)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text("MapperDX")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(13.0))
                        .text_color(move || store.palette().accent),
                )
                .child(menu_bar()),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(move || {
                        let doc = store.document.get();
                        let diff = store.active_difficulty.get();
                        let dirty = if store.dirty.get() { " *" } else { "" };
                        let alpha = if store.settings.with(|s| s.enable_alpha_syntax) {
                            " | Alpha"
                        } else {
                            ""
                        };
                        format!("{} [{}]{dirty}{alpha}", doc.title, diff.label())
                    })
                    .text_size(px(12.0))
                    .text_color(move || store.palette().text_muted),
                )
                .child(top_pill_button(store, "无理检测", move || {
                    store.run_muri_now()
                }))
                .child(top_pill_button(store, "导出视频", move || {
                    store.right_bottom_tab.set(RightBottomTab::Export);
                }))
                .child(top_pill_button(store, "设置", move || {
                    store.settings_open.set(true);
                })),
        )
}

fn top_pill_button(
    store: AppStore,
    label: &'static str,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    nsh_base::button()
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
