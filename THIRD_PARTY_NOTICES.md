# 第三方许可与版权声明

本文件汇总 MapperDX 所使用的开源组件、外部工具、字体、媒体资源及参考项目说明。

MapperDX（[https://github.com/antinomie1/MapperDX](https://github.com/antinomie1/MapperDX)，Copyright (C) 2026 antinomie1）自身源码遵循 [GNU 通用公共许可证第三版（GPLv3）](LICENSE) 发布；第三方组件、字体与媒体资源各自保留其原有许可条款。

## 直接依赖与外部工具

| 组件 | 用途 | 许可 / 说明 |
| --- | --- | --- |
| [longbridge/nsh](https://github.com/longbridge/nsh) | 跨平台原生桌面界面框架与嵌入式 TSX 运行时 | Apache-2.0 |
| [wgpu](https://github.com/gfx-rs/wgpu) | 跨平台 GPU 谱面渲染与离屏导出 | MIT / Apache-2.0 |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | 音频解码 | MPL-2.0 |
| [cpal](https://github.com/RustAudio/cpal) | 跨平台音频输出 | Apache-2.0 |
| 图形、字体与通用 Rust 工具库（`image`、`ttf-parser`、`tiny-skia`、`zip` 等） | 图像加载、HUD 字形光栅化、打包与序列化 | MIT / Apache-2.0 / BSD-3-Clause |
| [FFmpeg](https://ffmpeg.org/) | 运行时调用的外部视频编码与媒体处理程序（不随程序捆绑或静态链接） | LGPL / GPL（由用户本机环境提供） |

## 字体

| 资源 | 位置与用途 | 许可 / 说明 |
| --- | --- | --- |
| Xiaolai Mono 子集字体 | HUD 字体，位于 [assets/fonts/XiaolaiMono-Regular.subset.ttf](assets/fonts/XiaolaiMono-Regular.subset.ttf) | SIL Open Font License 1.1；版权归属 LXGW 及 Nozomi Seto |

## 媒体与运行时资源

| 资源类别 | 位置 | 说明 |
| --- | --- | --- |
| 皮肤贴图 | [assets/skin](assets/skin) | 随仓库与发行包分发 |
| 打击音效 | [assets/SFX](assets/SFX) | 随仓库与发行包分发 |
| 背景、引导线、判定光效与烟花贴图 | [assets/background](assets/background)、[assets/noteguide](assets/noteguide)、[assets/judge_effects](assets/judge_effects)、[assets/fireworks](assets/fireworks) | 随仓库与发行包分发 |

## Alpha 扩展支持

Alpha 语法、时序与视觉效果支持参考了以下遵循 GPLv3 的社区实现与规范：

| 项目 | 参考范围 |
| --- | --- |
| [Jian04/MajdataViewAlpha](https://github.com/Jian04/MajdataViewAlpha) 与 [MajdataView](https://github.com/LingFeng-bbben/MajdataView) | Alpha 命令语法、显示层级与后处理行为 |
| [Jian04/MajdataPlayAlpha](https://github.com/Jian04/MajdataPlayAlpha) 与 [TeamMajdata/MajdataPlay](https://github.com/TeamMajdata/MajdataPlay) | Slide 几何、触控感应区与播放行为 |
| [Phira-Pro](https://github.com/Phira-Pro/Phira-Pro)（经由 MajdataViewAlpha） | 噪点区域与屏幕空间效果行为 |

## 参考实现

以下项目作为行为、设计或工程层面的参考致谢，本仓库不包含其源码或内置拷贝：

| 项目 | 参考方向 | 说明 |
| --- | --- | --- |
| [MiaCode](https://github.com/Team-MiaCode/MiaCode) | 制谱工作流与预览渲染习惯 | 行为与功能参考 |
| [Minepig/MaiMuriDX](https://github.com/Minepig/MaiMuriDX) | 无理检测规则与判定思路 | 行为参考 |
| [TeamMajdata/MajdataPlay](https://github.com/TeamMajdata/MajdataPlay) | Simai 解析与触控区几何 | 行为参考 |
