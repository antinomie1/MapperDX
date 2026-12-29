//! 视频导出独立弹窗（支持画面比例/清晰度/帧率/编码器/硬软加速选择、CRF 滑块、PV 硬解开关与实时进度条）。

use mapperdx_export::{AccelPreference, VideoAspectRatio, VideoCodec, VideoQualityTier};
use nsh_base::{SliderValue, button, slider, switch};
use nsh_core::prelude::*;

use crate::state::{AppStore, ExportUiStatus};
use crate::theme::UI;
use crate::ui::icons::{IconKind, icon};

pub fn export_overlay(store: AppStore) -> impl IntoElement {
    dynamic(move || {
        if !store.export_modal_open.get() {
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
                    .w(px(690.0))
                    .flex_col()
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .shadow_2xl()
                    .bg(UI.bg_panel)
                    .border_1()
                    .border_color(UI.border)
                    .child(modal_header(store))
                    .child(modal_body(store))
                    .child(modal_footer(store)),
            )
            .into_element()
    })
}

fn modal_header(store: AppStore) -> impl IntoElement {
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
                .child(icon(IconKind::Video, 19.0, move || store.palette().accent))
                .child(
                    text("导出谱面视频")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(16.0))
                        .text_color(UI.text),
                )
                .child(
                    text(move || {
                        let probe = store.encoder_probe.get();
                        if !probe.ffmpeg_available {
                            "未检测到 FFmpeg".to_owned()
                        } else {
                            let hw = probe.encoders.iter().filter(|e| e.is_hardware).count();
                            format!("FFmpeg 就绪 · {hw} 项硬件加速")
                        }
                    })
                    .text_size(px(12.5))
                    .text_color(move || {
                        if store.encoder_probe.with(|p| p.ffmpeg_available) {
                            store.palette().success
                        } else {
                            store.palette().danger
                        }
                    }),
                ),
        )
        .child(
            button()
                .accessibility_label(Some(SharedString::from("关闭导出窗口")))
                .on_press(move || store.export_modal_open.set(false))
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

fn modal_body(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .gap_4()
        .p_5()
        .child(form_row(
            "画面比例",
            segmented_bar(
                store,
                [
                    ("1:1 方屏", VideoAspectRatio::Square1x1),
                    ("4:3 经典", VideoAspectRatio::Classic4x3),
                    ("16:9 宽屏", VideoAspectRatio::Wide16x9),
                    ("9:16 竖屏", VideoAspectRatio::Vertical9x16),
                ],
                move |&aspect| {
                    store.settings.with(|s| {
                        VideoAspectRatio::infer_from_dimensions(s.export.width, s.export.height).0
                            == aspect
                    })
                },
                move |aspect| {
                    store.update_settings(|s| {
                        let (_, tier) = VideoAspectRatio::infer_from_dimensions(
                            s.export.width,
                            s.export.height,
                        );
                        let (w, h) = aspect.resolution_for(tier);
                        s.export.width = w;
                        s.export.height = h;
                    });
                },
            ),
        ))
        .child(form_row(
            "输出清晰度",
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap_2p5()
                .child(segmented_bar(
                    store,
                    [
                        ("720p", VideoQualityTier::P720),
                        ("1080p", VideoQualityTier::P1080),
                        ("1440p", VideoQualityTier::P1440),
                    ],
                    move |&tier| {
                        store.settings.with(|s| {
                            VideoAspectRatio::infer_from_dimensions(
                                s.export.width,
                                s.export.height,
                            )
                            .1 == tier
                        })
                    },
                    move |tier| {
                        store.update_settings(|s| {
                            let (aspect, _) = VideoAspectRatio::infer_from_dimensions(
                                s.export.width,
                                s.export.height,
                            );
                            let (w, h) = aspect.resolution_for(tier);
                            s.export.width = w;
                            s.export.height = h;
                        });
                    },
                ))
                .child(
                    text(move || {
                        store.settings.with(|s| {
                            let (aspect, _) = VideoAspectRatio::infer_from_dimensions(
                                s.export.width,
                                s.export.height,
                            );
                            format!("{}×{} ({})", s.export.width, s.export.height, aspect.label())
                        })
                    })
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(7.0))
                    .bg(UI.bg_input)
                    .border_1()
                    .border_color(UI.border)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(UI.accent),
                ),
        ))
        .child(form_row(
            "输出帧率",
            segmented_bar(
                store,
                [("30 FPS", 30u32), ("60 FPS", 60), ("120 FPS", 120)],
                move |&fps| store.settings.with(|s| s.export.fps == fps),
                move |fps| store.update_settings(|s| s.export.fps = fps),
            ),
        ))
        .child(form_row(
            "视频编码",
            segmented_bar(
                store,
                [
                    ("H.264", VideoCodec::H264),
                    ("H.265", VideoCodec::H265),
                    ("VP9", VideoCodec::Vp9),
                    ("AV1", VideoCodec::Av1),
                    ("GIF", VideoCodec::Gif),
                ],
                move |&c| store.settings.with(|s| s.export.codec == c),
                move |c| store.update_settings(|s| s.export.codec = c),
            ),
        ))
        .child(form_row(
            "编码加速",
            segmented_bar(
                store,
                [
                    ("自动优先硬编", AccelPreference::AutoHardwareThenSoftware),
                    ("强制硬件编码", AccelPreference::HardwareOnly),
                    ("纯 CPU 软编", AccelPreference::SoftwareOnly),
                ],
                move |&a| store.settings.with(|s| s.export.accel == a),
                move |a| store.update_settings(|s| s.export.accel = a),
            ),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    text("画质参数 (CRF)")
                        .w(px(128.0))
                        .text_size(px(13.5))
                        .text_color(UI.text_muted),
                )
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(
                            slider()
                                .min(10.0)
                                .max(32.0)
                                .step(1.0)
                                .value(move || {
                                    Some(SliderValue::Single(
                                        store.settings.with(|s| s.export.crf as f64),
                                    ))
                                })
                                .on_change(move |v: &SliderValue| {
                                    let crf = v.start().round().clamp(10.0, 32.0) as u32;
                                    store.update_settings(|s| s.export.crf = crf);
                                })
                                .track_class("h-2 w-full rounded-full bg-muted")
                                .range_class("h-2 rounded-full bg-primary")
                                .thumb_class("w-4 h-4 rounded-full bg-primary border-2 border-background shadow")
                                .flex_1(),
                        )
                        .child(
                            text(move || {
                                let crf = store.settings.with(|s| s.export.crf);
                                let hint = if crf <= 16 {
                                    "极高"
                                } else if crf <= 21 {
                                    "高清"
                                } else {
                                    "轻量"
                                };
                                format!("{crf} ({hint})")
                            })
                            .w(px(80.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(UI.text),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .child(
                            text("优先硬件解码背景 PV")
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(UI.text),
                        )
                        .child(
                            text("自动使用 VAAPI / NVDEC / VideoToolbox / D3D11VA 硬解背景视频")
                                .text_size(px(12.5))
                                .text_color(UI.text_muted),
                        ),
                )
                .child(
                    switch()
                        .checked(move || store.settings.with(|s| s.export.hw_decode_pv))
                        .on_change(move |v: &bool| {
                            let val = *v;
                            store.update_settings(|s| s.export.hw_decode_pv = val);
                        })
                        .track_class("w-10 h-[22px] p-0.5 flex flex-row items-center rounded-full bg-muted border border-border hover:border-ring/60 checked:bg-primary checked:border-primary checked:justify-end cursor-pointer transition-colors")
                        .thumb_class("w-4 h-4 rounded-full bg-white shadow"),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3p5()
                .py_2p5()
                .rounded(px(8.0))
                .bg(UI.bg_input)
                .border_1()
                .border_color(UI.border)
                .child(
                    text(move || match store.loop_range.get() {
                        Some((a, b)) => format!("导出范围：A-B 区间 ({a:.2}s – {b:.2}s)"),
                        None => format!("导出范围：整曲 ({:.2}s)", store.duration_sec.get()),
                    })
                    .text_size(px(12.5))
                    .text_color(UI.text_muted),
                )
                .child(
                    text(move || {
                        let encs: Vec<String> = store.encoder_probe.with(|p| {
                            p.encoders
                                .iter()
                                .filter(|e| e.is_hardware)
                                .take(3)
                                .map(|e| e.ffmpeg_name.clone())
                                .collect()
                        });
                        if encs.is_empty() {
                            "可用：libx264 / libx265 / vp9 / svtav1".to_owned()
                        } else {
                            format!("硬编：{}", encs.join(", "))
                        }
                    })
                    .text_size(px(12.5))
                    .text_color(UI.accent),
                ),
        )
        .child(dynamic(move || match store.export_status.get() {
            ExportUiStatus::Idle => view().into_element(),
            ExportUiStatus::Running {
                rendered,
                total,
                fps,
                stage,
                encoder,
            } => {
                let pct_val = ((rendered as f32 / total.max(1) as f32) * 100.0).clamp(0.0, 100.0);
                view()
                    .flex_col()
                    .gap_2()
                    .p_3p5()
                    .rounded(px(8.0))
                    .bg(UI.bg_elevated)
                    .border_1()
                    .border_color(UI.accent)
                    .child(
                        view()
                            .flex_row()
                            .justify_between()
                            .child(
                                text(format!("{stage} ({encoder})"))
                                    .text_size(px(13.0))
                                    .text_color(UI.text),
                            )
                            .child(
                                text(format!("{rendered}/{total} · {fps:.1} FPS"))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(UI.accent),
                            ),
                    )
                    .child(
                        view()
                            .h(px(7.0))
                            .w_full()
                            .rounded(px(4.0))
                            .overflow_hidden()
                            .bg(UI.bg_input)
                            .child(
                                view()
                                    .h_full()
                                    .w(px((pct_val / 100.0) * 620.0))
                                    .bg(UI.accent),
                            ),
                    )
                    .into_element()
            }
            ExportUiStatus::Done {
                output_path,
                elapsed_sec,
                encoder,
                hw,
            } => view()
                .px_3p5()
                .py_2p5()
                .rounded(px(8.0))
                .bg(UI.bg_elevated)
                .border_1()
                .border_color(UI.success)
                .child(
                    text(format!(
                        "导出完成（{} · {} · {:.2}s）：{}",
                        encoder,
                        if hw { "硬件编码" } else { "软件编码" },
                        elapsed_sec,
                        output_path.display()
                    ))
                    .text_size(px(12.5))
                    .text_color(UI.success),
                )
                .into_element(),
            ExportUiStatus::Failed(err) => view()
                .px_3p5()
                .py_2p5()
                .rounded(px(8.0))
                .bg(UI.bg_elevated)
                .border_1()
                .border_color(UI.danger)
                .child(
                    text(format!("导出失败：{err}"))
                        .text_size(px(12.5))
                        .text_color(UI.danger),
                )
                .into_element(),
        }))
}

fn modal_footer(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2p5()
        .px_5()
        .py_3p5()
        .bg(UI.bg_activity)
        .border_t_1()
        .border_color(UI.border)
        .child(dynamic(move || {
            let running = matches!(store.export_status.get(), ExportUiStatus::Running { .. });
            if running {
                button()
                    .on_press(move || store.cancel_video_export())
                    .px_4()
                    .py_2()
                    .rounded(px(8.0))
                    .bg(UI.danger)
                    .hover(|s| s.bg(UI.danger_hover))
                    .cursor_pointer()
                    .transition_colors()
                    .child(
                        text("中止导出")
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(UI.accent_fg),
                    )
                    .into_element()
            } else {
                view()
                    .flex_row()
                    .gap_2p5()
                    .child(
                        button()
                            .on_press(move || store.export_modal_open.set(false))
                            .px_4()
                            .py_2()
                            .rounded(px(8.0))
                            .bg(UI.bg_elevated)
                            .border_1()
                            .border_color(UI.border)
                            .hover(|s| s.bg(UI.bg_hover).border_color(UI.border_hover))
                            .active(|s| s.bg(UI.bg_active))
                            .cursor_pointer()
                            .transition_colors()
                            .child(
                                text("关闭")
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(UI.text),
                            ),
                    )
                    .child(
                        button()
                            .on_press(move || store.export_video_dialog())
                            .px_4()
                            .py_2()
                            .rounded(px(8.0))
                            .bg(UI.accent)
                            .hover(|s| s.bg(UI.accent_hover))
                            .active(|s| s.bg(UI.accent_active))
                            .cursor_pointer()
                            .transition_colors()
                            .child(
                                text("选择输出路径并导出...")
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(UI.accent_fg),
                            ),
                    )
                    .into_element()
            }
        }))
}

fn form_row(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            text(label)
                .w(px(128.0))
                .text_size(px(13.5))
                .text_color(UI.text_muted),
        )
        .child(view().flex_1().child(control))
}

trait SegItem<T>: Copy + 'static {
    fn label(self) -> &'static str;
    fn value(self) -> T;
}

impl<T: Copy + 'static> SegItem<T> for (&'static str, T) {
    fn label(self) -> &'static str {
        self.0
    }
    fn value(self) -> T {
        self.1
    }
}

fn segmented_bar<T, I, const N: usize>(
    store: AppStore,
    items: [I; N],
    is_active: impl Fn(&T) -> bool + Copy + 'static,
    on_select: impl Fn(T) + Copy + 'static,
) -> impl IntoElement
where
    T: Copy + 'static,
    I: SegItem<T>,
{
    let mut row = view()
        .flex_row()
        .items_center()
        .gap_1()
        .p_1()
        .rounded(px(8.0))
        .bg(UI.bg_input)
        .border_1()
        .border_color(UI.border);

    for item in items {
        let lbl = item.label();
        let val = item.value();
        let selected = move || is_active(&val);
        row = row.child(
            button()
                .selected(selected)
                .on_press(move || on_select(val))
                .app_class("flex-1 py-1.5 px-2.5 flex items-center justify-center rounded-md bg-transparent hover:bg-accent active:opacity-85 selected:bg-primary selected:hover:bg-primary/90 cursor-pointer transition-colors")
                .child(
                    text(lbl)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if selected() {
                                store.palette().accent_fg
                            } else {
                                store.palette().text_muted
                            }
                        }),
                ),
        );
    }
    row
}
