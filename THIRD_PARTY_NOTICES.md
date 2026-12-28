# 第三方许可与参考声明（Third-Party Notices）

MapperDX 全部自有源代码、程序化盘面视觉渲染与 DSP 合成打击音均以 **MIT License** 发布，本仓库不捆绑任何专有音频库（如 BASS）、游戏提取贴图、商业字体或 GPL 代码。

## 核心开源依赖

| 组件 | 用途 | 许可证 |
| --- | --- | --- |
| [longbridge/nsh](https://github.com/longbridge/nsh) (`nsh-core`, `nsh-base`, `nsh-gpu`, `nsh-platform-*`) | 跨平台原生 GUI 框架（显式关闭 `js` 特性） | Apache-2.0 |
| [wgpu](https://github.com/gfx-rs/wgpu) | 跨平台 GPU 谱面渲染与离屏渲染 | MIT / Apache-2.0 |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | 纯 Rust 多格式音频解码 | MPL-2.0 |
| [cpal](https://github.com/RustAudio/cpal) | 跨平台低延迟音频输出 | Apache-2.0 |
| [RustFFT](https://github.com/ejmahler/RustFFT) | STFT 频谱图快速傅里叶变换 | MIT / Apache-2.0 |
| [image-rs](https://github.com/image-rs/image) | 封面与外部皮肤图片加载 | MIT / Apache-2.0 |
| [FFmpeg](https://ffmpeg.org/)（运行时外部可执行程序，不静态链接或捆绑） | 跨平台硬件/软件视频编解码与混流 | LGPL / GPL（由用户本机环境提供） |

## UI 主题色板来源

`crates/mapperdx-app/src/theme.rs` 中的可选界面色板适配自以下 MIT 协议配色方案：

- **Catppuccin Mocha**: MIT License, Copyright (c) 2021 Catppuccin ([catppuccin/palette](https://github.com/catppuccin/palette))
- **Nord**: MIT License, Copyright (c) 2016-present Sven Greb ([nordtheme](https://www.nordtheme.com/))
- **Dracula**: MIT License ([draculatheme](https://draculatheme.com/))
- **Tokyo Night**: MIT License ([tokyo-night-vscode-theme](https://github.com/tokyo-night/tokyo-night-vscode-theme))

## 行为与格式规范参考（非源码复用）

以下开源社区项目仅作为 Simai / Alpha 语法格式、无理检测判定规则及外部皮肤/音效包目录命名约定的**行为规范参考**，本仓库不包含其源码或美术/音频资产：

- **MajdataView / MajdataEdit** ([LingFeng-bbben/MajdataView](https://github.com/LingFeng-bbben/MajdataView)) — 标准 Simai 谱面格式与制谱工作流参考
- **MajdataViewAlpha** ([Jian04/MajdataViewAlpha](https://github.com/Jian04/MajdataViewAlpha)) — Alpha 扩展语法指令、噪域与滤镜规范参考
- **MaiMuriDX** ([Minepig/MaiMuriDX](https://github.com/Minepig/MaiMuriDX)) — 五类无理检测模型与 180 TPS 判定窗口规范参考
- **MiaCode** — 外部皮肤目录（`tap.png`/`hold.png`/`star.png` 等）命名约定与无理覆盖层交互参考
- **MajdataPlay** ([TeamMajdata/MajdataPlay](https://github.com/TeamMajdata/MajdataPlay)) — 33 触控区几何与 SlideCode 路径规范参考
