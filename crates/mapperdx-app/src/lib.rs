//! MapperDX 跨平台原生应用根组件（全可拖拽三栏布局 + Activity Bar + 顶部菜单栏 + 状态栏 + 弹窗）。

pub mod cli;
pub mod gpu_player;
pub mod highlighter;
pub mod settings;
pub mod state;
pub mod theme;
pub mod timeline_canvas;
pub mod ui;

use nsh_base::{h_resizable, resizable_panel};
use nsh_core::{element::desktop::window as app_window, prelude::*};

use crate::highlighter::register_simai_language;
use crate::state::AppStore;
use crate::theme::UI;
use crate::ui::{
    center::center_workspace,
    export_modal::export_overlay,
    menu::{register_app_menu, top_menu_bar},
    right::right_panel,
    settings_modal::settings_overlay,
    sidebar::{activity_bar, sidebar_panel},
    status_bar::status_bar,
};

#[component]
pub fn App() -> impl IntoElement {
    register_simai_language();
    let store = AppStore::init();
    register_app_menu(store);

    let content = move || {
        view()
            .flex_1()
            .flex_col()
            .relative()
            .bg(UI.bg_app)
            .child(top_menu_bar(store))
            .child(
                view()
                    .flex_1()
                    .flex_row()
                    .min_h(px(0.0))
                    .child(activity_bar(store))
                    .child(
                        h_resizable()
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .handle_class("bg-border hover:bg-primary transition-colors")
                            .child(
                                resizable_panel()
                                    .size(px(244.0))
                                    .min_size(px(196.0))
                                    .max_size(px(400.0))
                                    .visible(move || store.show_sidebar.get())
                                    .child(sidebar_panel(store)),
                            )
                            .child(
                                resizable_panel()
                                    .min_size(px(300.0))
                                    .child(center_workspace(store)),
                            )
                            .child(
                                resizable_panel()
                                    .size(px(480.0))
                                    .min_size(px(380.0))
                                    .max_size(px(920.0))
                                    .child(right_panel(store)),
                            ),
                    ),
            )
            .child(status_bar(store))
            .child(settings_overlay(store))
            .child(export_overlay(store))
    };

    app_window()
        .id("mapperdx-main")
        .title("MapperDX - maimaiDX 制谱器")
        .content(content)
}
