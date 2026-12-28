//! 完整分组设置弹窗（常规与外观、播放器与皮肤、音频与偏移、无理分析、视频导出默认）。

use mapperdx_export::{AccelPreference, RenderBackendPreference};
use mapperdx_player::{CenterDisplayMode, JudgeLineStyle, SkinPreset};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{AppStore, SettingsTab};
use crate::theme::THEME_IDS;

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
                    .w(px(660.0))
                    .h(px(480.0))
                    .flex_col()
                    .rounded(px(8.0))
                    .bg(move || store.palette().bg_panel)
                    .border_1()
                    .border_color(move || store.palette().border)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(move || store.palette().border)
                            .child(
                                text("MapperDX 偏好设置")
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(14.0))
                                    .text_color(move || store.palette().text),
                            )
                            .child(
                                button()
                                    .on_press(move || store.settings_open.set(false))
                                    .px_3()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .bg(move || store.palette().bg_elevated)
                                    .child(
                                        text("关闭")
                                            .text_size(px(12.0))
                                            .text_color(move || store.palette().text),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .child(
                                // 左侧设置分类导航
                                view()
                                    .w(px(150.0))
                                    .flex_col()
                                    .gap_1()
                                    .p_2()
                                    .border_r_1()
                                    .border_color(move || store.palette().border)
                                    .child(nav_tab(store, "常规与外观", SettingsTab::General))
                                    .child(nav_tab(store, "播放器与皮肤", SettingsTab::Player))
                                    .child(nav_tab(store, "音频与偏移", SettingsTab::Audio))
                                    .child(nav_tab(store, "无理检测", SettingsTab::Muri))
                                    .child(nav_tab(store, "视频导出", SettingsTab::Export)),
                            )
                            .child(scroll().flex_1().p_4().child(dynamic(move || {
                                match store.settings_tab.get() {
                                    SettingsTab::General => tab_general(store).into_element(),
                                    SettingsTab::Player => tab_player(store).into_element(),
                                    SettingsTab::Audio => tab_audio(store).into_element(),
                                    SettingsTab::Muri => tab_muri(store).into_element(),
                                    SettingsTab::Export => tab_export(store).into_element(),
                                }
                            }))),
                    ),
            )
            .into_element()
    })
}

fn nav_tab(store: AppStore, label: &'static str, tab: SettingsTab) -> impl IntoElement {
    button()
        .on_press(move || store.settings_tab.set(tab))
        .px_3()
        .py_2()
        .rounded(px(4.0))
        .bg(move || {
            if store.settings_tab.get() == tab {
                store.palette().bg_elevated
            } else {
                store.palette().bg_panel
            }
        })
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || {
                    if store.settings_tab.get() == tab {
                        store.palette().accent
                    } else {
                        store.palette().text
                    }
                }),
        )
}

fn tab_general(store: AppStore) -> impl IntoElement {
    let cfg = store.settings.get();
    view()
        .flex_col()
        .gap_3()
        .child(
            text("界面主题配色")
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(12.0))
                .text_color(move || store.palette().text),
        )
        .child(
            view().flex_row().flex_wrap().gap_2().children(
                THEME_IDS.iter().map(move |&(id, label)| {
                    let active = cfg.theme_id == id;
                    button()
                        .on_press(move || {
                            store.update_settings(|s| s.theme_id = id.to_owned());
                        })
                        .px_3()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(if active {
                            store.palette().accent
                        } else {
                            store.palette().bg_elevated
                        })
                        .child(
                            text(label)
                                .text_size(px(11.0))
                                .text_color(if active {
                                    store.palette().accent_fg
                                } else {
                                    store.palette().text
                                }),
                        )
                }),
            ),
        )
        .child(toggle_row(
            store,
            "启用 Alpha 扩展语法（默认关闭，兼容 MajdataViewAlpha）",
            cfg.enable_alpha_syntax,
            move || store.toggle_alpha_syntax(),
        ))
        .child(toggle_row(
            store,
            "编辑时自动实时执行无理分析",
            cfg.auto_muri_analysis,
            move || {
                store.update_settings(|s| s.auto_muri_analysis = !s.auto_muri_analysis);
                store.reparse_current_chart();
            },
        ))
        .child(toggle_row(
            store,
            "代码编辑器自动换行",
            cfg.editor_soft_wrap,
            move || {
                store.update_settings(|s| s.editor_soft_wrap = !s.editor_soft_wrap);
            },
        ))
        .child(step_row(
            store,
            "编辑器字号",
            format!("{:.1} pt", cfg.editor_font_size),
            move || {
                store.update_settings(|s| {
                    s.editor_font_size = (s.editor_font_size - 1.0).max(10.0);
                });
            },
            move || {
                store.update_settings(|s| {
                    s.editor_font_size = (s.editor_font_size + 1.0).min(24.0);
                });
            },
        ))
}

fn tab_player(store: AppStore) -> impl IntoElement {
    let p = store.settings.with(|s| s.player.clone());
    view()
        .flex_col()
        .gap_3()
        .child(step_row(
            store,
            "外圈音符流速 (Note Speed)",
            format!("{:.1}", p.note_speed),
            move || {
                store.update_settings(|s| s.player.note_speed = (s.player.note_speed - 0.5).max(1.0));
            },
            move || {
                store.update_settings(|s| s.player.note_speed = (s.player.note_speed + 0.5).min(11.0));
            },
        ))
        .child(step_row(
            store,
            "Touch 触控流速",
            format!("{:.1}", p.touch_speed),
            move || {
                store.update_settings(|s| s.player.touch_speed = (s.player.touch_speed - 0.5).max(1.0));
            },
            move || {
                store.update_settings(|s| s.player.touch_speed = (s.player.touch_speed + 0.5).min(11.0));
            },
        ))
        .child(step_row(
            store,
            "音符缩放比例",
            format!("{:.0}%", p.note_scale * 100.0),
            move || {
                store.update_settings(|s| s.player.note_scale = (s.player.note_scale - 0.1).max(0.6));
            },
            move || {
                store.update_settings(|s| s.player.note_scale = (s.player.note_scale + 0.1).min(1.5));
            },
        ))
        .child(toggle_row(
            store,
            "内置皮肤风格（DX / SD 切换）",
            p.skin_preset == SkinPreset::Dx,
            move || {
                store.update_settings(|s| {
                    s.player.skin_preset = match s.player.skin_preset {
                        SkinPreset::Dx => SkinPreset::Sd,
                        SkinPreset::Sd => SkinPreset::Dx,
                    };
                });
            },
        ))
        .child(toggle_row(
            store,
            "显示 Each 同步引导弧",
            p.show_guide_arcs,
            move || store.update_settings(|s| s.player.show_guide_arcs = !s.player.show_guide_arcs),
        ))
        .child(toggle_row(
            store,
            "旧版星星重叠层级（后出现者在上）",
            p.legacy_star_order,
            move || {
                store.update_settings(|s| s.player.legacy_star_order = !s.player.legacy_star_order);
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(format!(
                        "判定圈样式: {:?} | 中央 HUD: {:?}",
                        p.judge_line_style, p.center_display
                    ))
                    .text_size(px(11.0))
                    .text_color(move || store.palette().text_muted),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(opt_btn(store, "切换判定圈", move || {
                            store.update_settings(|s| {
                                s.player.judge_line_style = match s.player.judge_line_style {
                                    JudgeLineStyle::Default => JudgeLineStyle::SensorArea,
                                    JudgeLineStyle::SensorArea => JudgeLineStyle::Magical,
                                    JudgeLineStyle::Magical => JudgeLineStyle::Hidden,
                                    JudgeLineStyle::Hidden => JudgeLineStyle::Default,
                                };
                            });
                        }))
                        .child(opt_btn(store, "切换 HUD", move || {
                            store.update_settings(|s| {
                                s.player.center_display = match s.player.center_display {
                                    CenterDisplayMode::Combo => CenterDisplayMode::Achievement,
                                    CenterDisplayMode::Achievement => CenterDisplayMode::DxScore,
                                    CenterDisplayMode::DxScore => CenterDisplayMode::Off,
                                    CenterDisplayMode::Off => CenterDisplayMode::Combo,
                                };
                            });
                        })),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(format!(
                        "自定义皮肤目录: {}",
                        p.custom_skin_dir
                            .as_ref()
                            .map(|d| d.display().to_string())
                            .unwrap_or_else(|| "使用内置程序化 MIT 皮肤".to_owned())
                    ))
                    .text_size(px(11.0))
                    .text_color(move || store.palette().text_muted),
                )
                .child(opt_btn(store, "选择目录", move || {
                    store.pick_custom_skin_dir()
                })),
        )
}

fn tab_audio(store: AppStore) -> impl IntoElement {
    let a = store.settings.with(|s| s.audio.clone());
    let sfx_dir = store.settings.with(|s| s.custom_sfx_dir.clone());
    view()
        .flex_col()
        .gap_3()
        .child(step_row(
            store,
            "BGM 音量",
            format!("{:.0}%", a.bgm_volume * 100.0),
            move || {
                store.update_settings(|s| s.audio.bgm_volume = (s.audio.bgm_volume - 0.1).max(0.0));
            },
            move || {
                store.update_settings(|s| s.audio.bgm_volume = (s.audio.bgm_volume + 0.1).min(1.5));
            },
        ))
        .child(step_row(
            store,
            "打击音音量 (SFX)",
            format!("{:.0}%", a.sfx_volume * 100.0),
            move || {
                store.update_settings(|s| s.audio.sfx_volume = (s.audio.sfx_volume - 0.1).max(0.0));
            },
            move || {
                store.update_settings(|s| s.audio.sfx_volume = (s.audio.sfx_volume + 0.1).min(1.5));
            },
        ))
        .child(step_row(
            store,
            "全局音频延迟偏移",
            format!("{:+.0} ms", a.offset_ms),
            move || {
                store.update_settings(|s| s.audio.offset_ms -= 5.0);
            },
            move || {
                store.update_settings(|s| s.audio.offset_ms += 5.0);
            },
        ))
        .child(toggle_row(store, "静音全部音频输出", a.muted, move || {
            store.update_settings(|s| s.audio.muted = !s.audio.muted);
        }))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(format!(
                        "自定义 SFX 目录: {}",
                        sfx_dir
                            .as_ref()
                            .map(|d| d.display().to_string())
                            .unwrap_or_else(|| "使用内置 DSP 合成音效".to_owned())
                    ))
                    .text_size(px(11.0))
                    .text_color(move || store.palette().text_muted),
                )
                .child(opt_btn(store, "选择目录", move || {
                    store.pick_custom_sfx_dir()
                })),
        )
}

fn tab_muri(store: AppStore) -> impl IntoElement {
    let m = store.settings.with(|s| s.muri.clone());
    view()
        .flex_col()
        .gap_3()
        .child(step_row(
            store,
            "静态撞尾无理阈值",
            format!("{:.0} ms", m.static_tap_on_slide_ms),
            move || {
                store.update_settings(|s| {
                    s.muri.static_tap_on_slide_ms = (s.muri.static_tap_on_slide_ms - 10.0).max(100.0);
                });
                store.run_muri_now();
            },
            move || {
                store.update_settings(|s| {
                    s.muri.static_tap_on_slide_ms = (s.muri.static_tap_on_slide_ms + 10.0).min(300.0);
                });
                store.run_muri_now();
            },
        ))
        .child(step_row(
            store,
            "单手触控半径（1080p 参考像素）",
            format!("{:.0} px", m.hand_radius_px),
            move || {
                store.update_settings(|s| {
                    s.muri.hand_radius_px = (s.muri.hand_radius_px - 3.0).max(0.0);
                });
                store.run_muri_now();
            },
            move || {
                store.update_settings(|s| {
                    s.muri.hand_radius_px = (s.muri.hand_radius_px + 3.0).min(60.0);
                });
                store.run_muri_now();
            },
        ))
        .child(toggle_row(
            store,
            "启用 180 TPS 动态内屏/多押无理模拟",
            m.enable_dynamic,
            move || {
                store.update_settings(|s| s.muri.enable_dynamic = !s.muri.enable_dynamic);
                store.run_muri_now();
            },
        ))
        .child(toggle_row(
            store,
            "Wifi 滑星强制要求 C 区抬手判",
            m.wifi_need_c,
            move || {
                store.update_settings(|s| s.muri.wifi_need_c = !s.muri.wifi_need_c);
                store.run_muri_now();
            },
        ))
}

fn tab_export(store: AppStore) -> impl IntoElement {
    let e = store.settings.with(|s| s.export.clone());
    view()
        .flex_col()
        .gap_3()
        .child(step_row(
            store,
            "默认画质 CRF（越小越清晰）",
            format!("CRF {}", e.crf),
            move || {
                store.update_settings(|s| s.export.crf = s.export.crf.saturating_sub(2).max(12));
            },
            move || {
                store.update_settings(|s| s.export.crf = (s.export.crf + 2).min(36));
            },
        ))
        .child(toggle_row(
            store,
            "对背景 PV 视频启用硬件解码（失败自动回退软解）",
            e.hw_decode_pv,
            move || store.update_settings(|s| s.export.hw_decode_pv = !s.export.hw_decode_pv),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(format!(
                        "编码加速: {:?} | 渲染后端: {:?}",
                        e.accel, e.render_backend
                    ))
                    .text_size(px(11.0))
                    .text_color(move || store.palette().text_muted),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(opt_btn(store, "切换硬/软编", move || {
                            store.update_settings(|s| {
                                s.export.accel = match s.export.accel {
                                    AccelPreference::AutoHardwareThenSoftware => {
                                        AccelPreference::HardwareOnly
                                    }
                                    AccelPreference::HardwareOnly => AccelPreference::SoftwareOnly,
                                    AccelPreference::SoftwareOnly => {
                                        AccelPreference::AutoHardwareThenSoftware
                                    }
                                };
                            });
                        }))
                        .child(opt_btn(store, "切换 GPU/CPU 渲染", move || {
                            store.update_settings(|s| {
                                s.export.render_backend = match s.export.render_backend {
                                    RenderBackendPreference::AutoGpuThenCpu => {
                                        RenderBackendPreference::GpuOnly
                                    }
                                    RenderBackendPreference::GpuOnly => {
                                        RenderBackendPreference::CpuOnly
                                    }
                                    RenderBackendPreference::CpuOnly => {
                                        RenderBackendPreference::AutoGpuThenCpu
                                    }
                                };
                            });
                        })),
                ),
        )
}

fn toggle_row(
    store: AppStore,
    label: &'static str,
    checked: bool,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .p_2()
        .rounded(px(4.0))
        .bg(move || store.palette().bg_input)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || store.palette().text),
        )
        .child(
            button()
                .on_press(on_toggle)
                .px_3()
                .py_1()
                .rounded(px(4.0))
                .bg(if checked {
                    store.palette().accent
                } else {
                    store.palette().bg_elevated
                })
                .child(
                    text(if checked { "已开启" } else { "已关闭" })
                        .text_size(px(11.0))
                        .text_color(if checked {
                            store.palette().accent_fg
                        } else {
                            store.palette().text_muted
                        }),
                ),
        )
}

fn step_row(
    store: AppStore,
    label: &'static str,
    value: String,
    on_dec: impl Fn() + 'static,
    on_inc: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .p_2()
        .rounded(px(4.0))
        .bg(move || store.palette().bg_input)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || store.palette().text),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(opt_btn(store, "-", on_dec))
                .child(
                    text(value)
                        .text_size(px(12.0))
                        .text_color(move || store.palette().text),
                )
                .child(opt_btn(store, "+", on_inc)),
        )
}

fn opt_btn(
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
