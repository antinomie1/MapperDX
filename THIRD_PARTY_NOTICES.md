# 第三方许可、美术/音频/字体资产来源与参考声明（Third-Party Notices）

MapperDX 遵循 **GNU General Public License v3.0 (GPL-3.0)** 开源发布。

## 核心开源 Rust 依赖

| 组件 | 用途 | 许可证 |
| --- | --- | --- |
| [longbridge/nsh](https://github.com/longbridge/nsh) (`nsh-core`, `nsh-base`, `nsh-gpu`, `nsh-platform-*`) | 跨平台原生 GUI 框架（仅开启 `shader`/`editor`，显式关闭 `js`/`svg` 等冗余特性） | Apache-2.0 |
| [wgpu](https://github.com/gfx-rs/wgpu) | 跨平台 GPU 4×MSAA 谱面渲染与离屏渲染 | MIT / Apache-2.0 |
| [ttf-parser](https://github.com/RazrFalcon/ttf-parser) & [tiny-skia](https://github.com/RazrFalcon/tiny-skia) | 中央 HUD 矢量字形解析与抗锯齿三层描边阴影光栅化 | MIT / Apache-2.0 / BSD-3-Clause |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | 纯 Rust 多格式音频解码 | MPL-2.0 |
| [cpal](https://github.com/RustAudio/cpal) | 跨平台低延迟音频输出 | Apache-2.0 |
| [image-rs](https://github.com/image-rs/image) | 皮肤图集与曲目封面图片加载 | MIT / Apache-2.0 |
| [FFmpeg](https://ffmpeg.org/)（运行时外部可执行程序，不静态链接或捆绑） | 跨平台硬件/软件视频编解码与混流 | LGPL / GPL（由用户本机环境提供） |

## 渲染、语法与无理规范参考

- **MajdataViewAlpha** ([Jian04/MajdataViewAlpha](https://github.com/Jian04/MajdataViewAlpha)) — Alpha 扩展语法与画面滤镜参考
- **MiaCode** ([Team-MiaCode/MiaCode](https://github.com/Team-MiaCode/MiaCode)) — 谱面渲染参考
- **MaiMuriDX** ([Minepig/MaiMuriDX](https://github.com/Minepig/MaiMuriDX)) — 无理检测规范参考
- **MajdataPlay** ([TeamMajdata/MajdataPlay](https://github.com/TeamMajdata/MajdataPlay)) — 触控区几何与 Slide 路径参考
