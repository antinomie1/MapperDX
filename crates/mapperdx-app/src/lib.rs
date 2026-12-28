//! MapperDX 跨平台原生应用根组件（左中右三栏布局 + 顶部菜单栏 + 设置弹窗）。

pub mod cli;
pub mod gpu_player;
pub mod highlighter;
pub mod settings;
pub mod state;
pub mod theme;
pub mod timeline_canvas;
pub mod ui;

use nsh_core::{element::desktop::window as app_window, prelude::*};

use crate::highlighter::register_simai_language;
use crate::state::AppStore;
use crate::ui::{
    center::center_workspace,
    menu::{register_app_menu, top_menu_bar},
    right::right_panel,
    settings_modal::settings_overlay,
    sidebar::sidebar_panel,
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
            .bg(move || store.palette().bg_app)
            .child(top_menu_bar(store))
            .child(
                view()
                    .flex_1()
                    .flex_row()
                    .min_h(px(0.0))
                    .child(dynamic(move || {
                        if store.show_sidebar.get() {
                            sidebar_panel(store).into_element()
                        } else {
                            view().into_element()
                        }
                    }))
                    .child(center_workspace(store))
                    .child(right_panel(store)),
            )
            .child(settings_overlay(store))
    };

    app_window()
        .id("mapperdx-main")
        .title("MapperDX - maimaiDX 制谱器")
        .content(content)
}
