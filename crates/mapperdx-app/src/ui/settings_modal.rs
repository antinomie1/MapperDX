//! 偏好设置弹窗（现代双主题深/浅切换 + 清晰字号 + 原生悬停高亮 + Alpha 无理禁用提示）。

use mapperdx_export::{AccelPreference, VideoCodec};
use mapperdx_player::{FireworkStyle, SkinPreset};
use nsh_base::{SliderValue, button, slider, switch};
use nsh_core::prelude::*;

use crate::state::{AppStore, SettingsTab};
use crate::theme::{THEME_IDS, UI};
use crate::ui::icons::{IconKind, icon};

pub fn settings_overlay(store: AppStore) -> impl IntoElement {
    dynamic(move || {
        if !store.settings_open.get() {
            return view().into_element();
        }
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .bg(Hsla::from(nsh_core::Rgba {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.58,
            }))
            .child(
                view()
                    .w(px(780.0))
                    .h(px(580.0))
                    .flex_col()
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .shadow_2xl()
                    .bg(UI.bg_panel)
                    .border_1()
                    .border_color(UI.border)
                    .child(header(store))
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .min_h(px(0.0))
                            .child(nav_rail(store))
                            .child(
                                scroll()
                                    .flex_1()
                                    .p_6()
                                    .child(dynamic(move || match store.settings_tab.get() {
                                        SettingsTab::General => tab_general(store).into_element(),
                                        SettingsTab::Player => tab_player(store).into_element(),
                                        SettingsTab::Audio => tab_audio(store).into_element(),
                                        SettingsTab::Muri => tab_muri(store).into_element(),
                                        SettingsTab::Export => tab_export(store).into_element(),
                                    })),
                            ),
                    ),
            )
            .into_element()
    })
}

fn header(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .px_5()
        .py_3p5()
        .bg(UI.bg_activity)
        .border_b_1()
        .border_color(UI.border)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2p5()
                .child(icon(IconKind::Settings, 19.0, move || {
                    store.palette().accent
                }))
                .child(
                    text("偏好设置")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(16.0))
                        .text_color(UI.text),
                ),
        )
        .child(
            button()
                .accessibility_label(Some(SharedString::from("关闭设置")))
                .on_press(move || store.settings_open.set(false))
                .w(px(30.0))
                .h(px(30.0))
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .bg(UI.bg_elevated)
                .border_1()
                .border_color(UI.border)
                .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
                .active(|s| s.bg(UI.bg_active))
                .cursor_pointer()
                .transition_colors()
                .child(icon(IconKind::Close, 14.0, move || {
                    store.palette().text_muted
                })),
        )
}

fn nav_rail(store: AppStore) -> impl IntoElement {
    let items = [
        (SettingsTab::General, "通用与外观"),
        (SettingsTab::Player, "谱面播放器"),
        (SettingsTab::Audio, "音频与打击音"),
        (SettingsTab::Muri, "无理检测"),
        (SettingsTab::Export, "视频导出默认"),
    ];
    let mut rail = view()
        .w(px(184.0))
        .flex_col()
        .gap_1p5()
        .p_3p5()
        .bg(UI.bg_activity)
        .border_r_1()
        .border_color(UI.border);

    for (tab, label) in items {
        let is_selected = move || store.settings_tab.get() == tab;
        rail = rail.child(
            button()
                .selected(is_selected)
                .on_press(move || store.settings_tab.set(tab))
                .app_class("px-3.5 py-2.5 rounded-lg flex items-start bg-transparent hover:bg-accent active:opacity-85 selected:bg-primary selected:hover:bg-primary/90 cursor-pointer transition-colors")
                .child(
                    text(label)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if is_selected() {
                                store.palette().accent_fg
                            } else {
                                store.palette().text_muted
                            }
                        }),
                ),
        );
    }
    rail
}

fn tab_general(store: AppStore) -> impl IntoElement {
    let mut theme_grid = view().flex_row().gap_2p5();
    for &(id, label) in THEME_IDS {
        let is_selected = move || store.settings.with(|s| s.theme_id == id);
        theme_grid = theme_grid.child(
            button()
                .selected(is_selected)
                .on_press(move || {
                    store.update_settings(|s| s.theme_id = id.to_owned());
                })
                .app_class("flex-1 px-4 py-2.5 rounded-lg border border-border bg-secondary hover:bg-accent active:opacity-85 selected:bg-primary selected:border-primary selected:hover:bg-primary/90 cursor-pointer transition-colors flex flex-row items-center justify-center gap-2")
                .child(
                    view()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(UI.border)
                        .bg(if id == "light" {
                            crate::theme::hex(0xF8FAFC)
                        } else {
                            crate::theme::hex(0x0E1117)
                        }),
                )
                .child(
                    text(label)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if is_selected() {
                                store.palette().accent_fg
                            } else {
                                store.palette().text
                            }
                        }),
                ),
        );
    }

    view()
        .flex_col()
        .gap_5()
        .child(
            view()
                .flex_col()
                .gap_2p5()
                .child(group_title("外观主题"))
                .child(theme_grid),
        )
        .child(switch_row(
            "启用 Alpha 扩展语法",
            "默认关闭；开启后解析 Alpha 扩展语法与特效，并自动禁用无理检测",
            move || store.settings.with(|s| s.enable_alpha_syntax),
            move |v| {
                store.update_settings(|s| {
                    s.enable_alpha_syntax = v;
                    s.player.enable_alpha_effects = v;
                    if v {
                        s.player.show_muri_overlay = false;
                    }
                });
                store.reparse_current_chart();
            },
        ))
        .child(switch_row(
            "代码编辑器自动换行",
            "长小节自动折行显示，减少横向滚动",
            move || store.settings.with(|s| s.editor_soft_wrap),
            move |v| store.update_settings(|s| s.editor_soft_wrap = v),
        ))
        .child(slider_row(
            "编辑器字号",
            12.0,
            24.0,
            1.0,
            move || store.settings.with(|s| s.editor_font_size as f64),
            move |v| format!("{v:.0} px"),
            move |v| store.update_settings(|s| s.editor_font_size = v as f32),
        ))
}

fn tab_player(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_5()
        .child(
            view()
                .flex_col()
                .gap_2p5()
                .child(group_title("真实贴图皮肤预设"))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(choice_pill(
                            store,
                            "DX 街机皮肤",
                            move || store.settings.with(|s| s.player.skin_preset == SkinPreset::Dx),
                            move || store.update_settings(|s| s.player.skin_preset = SkinPreset::Dx),
                        ))
                        .child(choice_pill(
                            store,
                            "SD 经典皮肤",
                            move || store.settings.with(|s| s.player.skin_preset == SkinPreset::Sd),
                            move || store.update_settings(|s| s.player.skin_preset = SkinPreset::Sd),
                        )),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_2p5()
                .child(group_title("Hanabi 烟花样式"))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(choice_pill(
                            store,
                            "官机标准烟花 (Standard)",
                            move || {
                                store
                                    .settings
                                    .with(|s| s.player.firework_style == FireworkStyle::Standard)
                            },
                            move || {
                                store.update_settings(|s| {
                                    s.player.firework_style = FireworkStyle::Standard
                                })
                            },
                        ))
                        .child(choice_pill(
                            store,
                            "现代 Modern",
                            move || {
                                store
                                    .settings
                                    .with(|s| s.player.firework_style == FireworkStyle::Modern)
                            },
                            move || {
                                store.update_settings(|s| {
                                    s.player.firework_style = FireworkStyle::Modern
                                })
                            },
                        )),
                ),
        )
        .child(slider_row(
            "外圈流速 (HS)",
            1.0,
            10.0,
            0.25,
            move || store.settings.with(|s| s.player.note_speed),
            move |v| format!("{v:.2}"),
            move |v| store.update_settings(|s| s.player.note_speed = v),
        ))
        .child(slider_row(
            "内屏 Touch 流速",
            1.0,
            10.0,
            0.25,
            move || store.settings.with(|s| s.player.touch_speed),
            move |v| format!("{v:.2}"),
            move |v| store.update_settings(|s| s.player.touch_speed = v),
        ))
        .child(slider_row(
            "音符缩放比例",
            0.7,
            1.35,
            0.05,
            move || store.settings.with(|s| s.player.note_scale as f64),
            move |v| format!("{:.0}%", v * 100.0),
            move |v| store.update_settings(|s| s.player.note_scale = v as f32),
        ))
        .child(slider_row(
            "有封面时内圈亮度",
            0.0,
            0.85,
            0.05,
            move || store.settings.with(|s| s.player.background_brightness_inner as f64),
            move |v| format!("{:.0}%", v * 100.0),
            move |v| {
                store.update_settings(|s| {
                    s.player.background_brightness_inner = v as f32;
                    s.player.background_dim = (1.0 - v as f32).clamp(0.0, 1.0);
                })
            },
        ))
        .child(switch_row(
            "显示单键判定字 (CRITICAL PERFECT / BREAK)",
            "在 Tap / Hold / Touch 命中后弹出街机原版缩放判定文字",
            move || store.settings.with(|s| s.player.show_judge_text),
            move |v| store.update_settings(|s| s.player.show_judge_text = v),
        ))
        .child(switch_row(
            "显示 Slide / Wifi JUST 判定贴图",
            "在滑星与 Wifi 结束时于轨道之上、音符之下显示对应形状的 JUST 贴图",
            move || store.settings.with(|s| s.player.show_slide_judge),
            move |v| store.update_settings(|s| s.player.show_slide_judge = v),
        ))
        .child(switch_row(
            "显示 33 区触控参考网格",
            "在判定圈内叠加传感器分区参考线",
            move || store.settings.with(|s| s.player.show_touch_grid),
            move |v| store.update_settings(|s| s.player.show_touch_grid = v),
        ))
        .child(switch_row(
            "启用 Alpha 画面滤镜与特效",
            "预览镜头缩放、旋转、闪烁、暗角与字幕事件",
            move || store.settings.with(|s| s.player.enable_alpha_effects),
            move |v| store.update_settings(|s| s.player.enable_alpha_effects = v),
        ))
}

fn tab_audio(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_5()
        .child(slider_row(
            "背景音乐 (BGM) 音量",
            0.0,
            1.0,
            0.05,
            move || store.settings.with(|s| s.audio.bgm_volume as f64),
            move |v| format!("{:.0}%", v * 100.0),
            move |v| store.update_settings(|s| s.audio.bgm_volume = v as f32),
        ))
        .child(slider_row(
            "街机打击音 (Answer / Judge / Slide)",
            0.0,
            1.0,
            0.05,
            move || store.settings.with(|s| s.audio.sfx_volume as f64),
            move |v| format!("{:.0}%", v * 100.0),
            move |v| store.update_settings(|s| s.audio.sfx_volume = v as f32),
        ))
        .child(slider_row(
            "音频延迟校准 (Offset)",
            -200.0,
            200.0,
            5.0,
            move || store.settings.with(|s| s.audio.offset_ms),
            move |v| format!("{v:+.0} ms"),
            move |v| store.update_settings(|s| s.audio.offset_ms = v),
        ))
        .child(switch_row(
            "静音播放",
            "临时关闭背景音乐与街机打击音效输出",
            move || store.settings.with(|s| s.audio.muted),
            move |v| store.update_settings(|s| s.audio.muted = v),
        ))
}

fn tab_muri(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_5()
        .child(dynamic(move || {
            if store.settings.with(|s| s.enable_alpha_syntax) {
                view()
                    .p_3p5()
                    .rounded(px(8.0))
                    .bg(UI.bg_input)
                    .border_1()
                    .border_color(UI.warning)
                    .child(
                        text("当前已开启 Alpha 扩展语法，无理检测与无理叠层处于禁用状态。以下参数将在关闭 Alpha 语法后生效。")
                            .text_size(px(13.0))
                            .text_color(UI.warning),
                    )
                    .into_element()
            } else {
                view().into_element()
            }
        }))
        .child(switch_row(
            "编辑时实时自动运行无理检测",
            "修改谱面后立即以 180 TPS 精度复检 5 大类无理规则",
            move || store.settings.with(|s| s.auto_muri_analysis),
            move |v| {
                store.update_settings(|s| s.auto_muri_analysis = v);
                store.reparse_current_chart();
            },
        ))
        .child(switch_row(
            "播放器实时叠加无理触控垫片",
            "在发生冲突的传感器区域以红色半透明高亮提示（Alpha 模式下禁用）",
            move || {
                !store.settings.with(|s| s.enable_alpha_syntax)
                    && store.settings.with(|s| s.player.show_muri_overlay)
            },
            move |v| {
                if !store.settings.with_untracked(|s| s.enable_alpha_syntax) {
                    store.update_settings(|s| s.player.show_muri_overlay = v);
                }
            },
        ))
        .child(slider_row(
            "撞尾无理最大容差",
            80.0,
            280.0,
            10.0,
            move || store.settings.with(|s| s.muri.static_tap_on_slide_ms),
            move |v| format!("{v:.0} ms"),
            move |v| {
                store.update_settings(|s| s.muri.static_tap_on_slide_ms = v);
                store.reparse_current_chart();
            },
        ))
        .child(slider_row(
            "叠键判定窗口",
            20.0,
            120.0,
            5.0,
            move || store.settings.with(|s| s.muri.overlap_threshold_ms),
            move |v| format!("{v:.0} ms"),
            move |v| {
                store.update_settings(|s| s.muri.overlap_threshold_ms = v);
                store.reparse_current_chart();
            },
        ))
}

fn tab_export(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_5()
        .child(
            view()
                .flex_col()
                .gap_2p5()
                .child(group_title("默认编码器"))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(choice_pill(
                            store,
                            "H.264",
                            move || store.settings.with(|s| s.export.codec == VideoCodec::H264),
                            move || store.update_settings(|s| s.export.codec = VideoCodec::H264),
                        ))
                        .child(choice_pill(
                            store,
                            "H.265",
                            move || store.settings.with(|s| s.export.codec == VideoCodec::H265),
                            move || store.update_settings(|s| s.export.codec = VideoCodec::H265),
                        ))
                        .child(choice_pill(
                            store,
                            "VP9",
                            move || store.settings.with(|s| s.export.codec == VideoCodec::Vp9),
                            move || store.update_settings(|s| s.export.codec = VideoCodec::Vp9),
                        ))
                        .child(choice_pill(
                            store,
                            "AV1",
                            move || store.settings.with(|s| s.export.codec == VideoCodec::Av1),
                            move || store.update_settings(|s| s.export.codec = VideoCodec::Av1),
                        )),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_2p5()
                .child(group_title("默认硬件加速策略"))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(choice_pill(
                            store,
                            "自动优先硬编",
                            move || {
                                store.settings.with(|s| {
                                    s.export.accel == AccelPreference::AutoHardwareThenSoftware
                                })
                            },
                            move || {
                                store.update_settings(|s| {
                                    s.export.accel = AccelPreference::AutoHardwareThenSoftware
                                })
                            },
                        ))
                        .child(choice_pill(
                            store,
                            "仅硬件编码",
                            move || {
                                store
                                    .settings
                                    .with(|s| s.export.accel == AccelPreference::HardwareOnly)
                            },
                            move || {
                                store.update_settings(|s| {
                                    s.export.accel = AccelPreference::HardwareOnly
                                })
                            },
                        ))
                        .child(choice_pill(
                            store,
                            "仅 CPU 软编",
                            move || {
                                store
                                    .settings
                                    .with(|s| s.export.accel == AccelPreference::SoftwareOnly)
                            },
                            move || {
                                store.update_settings(|s| {
                                    s.export.accel = AccelPreference::SoftwareOnly
                                })
                            },
                        )),
                ),
        )
        .child(switch_row(
            "优先硬件解码背景 PV",
            "导出带背景视频的谱面时启用 VAAPI / NVDEC / VideoToolbox / D3D11VA 硬解",
            move || store.settings.with(|s| s.export.hw_decode_pv),
            move |v| store.update_settings(|s| s.export.hw_decode_pv = v),
        ))
}

fn group_title(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(14.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(UI.text)
}

fn switch_row(
    title: &'static str,
    desc: &'static str,
    checked: impl Fn() -> bool + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            view()
                .flex_col()
                .gap_1()
                .flex_1()
                .child(
                    text(title)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(UI.text),
                )
                .child(
                    text(desc)
                        .text_size(px(12.5))
                        .text_color(UI.text_muted),
                ),
        )
        .child(
            switch()
                .checked(checked)
                .on_change(move |v: &bool| on_change(*v))
                .track_class("w-10 h-[22px] p-0.5 flex flex-row items-center rounded-full bg-muted border border-border hover:border-ring/60 checked:bg-primary checked:border-primary checked:justify-end cursor-pointer transition-colors")
                .thumb_class("w-4 h-4 rounded-full bg-white shadow"),
        )
}

fn slider_row(
    label: &'static str,
    min: f64,
    max: f64,
    step: f64,
    get: impl Fn() -> f64 + Copy + 'static,
    fmt: impl Fn(f64) -> String + 'static,
    set: impl Fn(f64) + 'static,
) -> impl IntoElement {
    view()
        .flex_col()
        .gap_2()
        .child(
            view()
                .flex_row()
                .justify_between()
                .child(
                    text(label)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(UI.text),
                )
                .child(
                    text(move || fmt(get()))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(UI.accent),
                ),
        )
        .child(
            slider()
                .min(min)
                .max(max)
                .step(step)
                .value(move || Some(SliderValue::Single(get())))
                .on_change(move |v: &SliderValue| set(v.start()))
                .track_class("h-2 w-full rounded-full bg-muted")
                .range_class("h-2 rounded-full bg-primary")
                .thumb_class("w-4 h-4 rounded-full bg-primary border-2 border-background shadow"),
        )
}

fn choice_pill(
    store: AppStore,
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .selected(active)
        .on_press(on_press)
        .app_class("px-3.5 py-2 rounded-lg border border-border bg-secondary hover:bg-accent active:opacity-85 selected:bg-primary selected:border-primary selected:hover:bg-primary/90 cursor-pointer transition-colors")
        .child(
            text(label)
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        store.palette().accent_fg
                    } else {
                        store.palette().text
                    }
                }),
        )
}
