# MapperDX

基于 Rust 打造的高性能、现代化、极致轻量级跨平台 maimaiDX 制谱器（MIT 协议）。

## 核心特性

- **完整 Simai 与可开关 Alpha 语法**
  - 完整支持标准 `maidata.txt`（`&inote_1..7`、`&title`/`&artist`/`&des`/`&first`/`&wholebpm`/`&lv_1..7` 及未知自定义字段无损保留）与全部 Simai 语法（Tap、Hold、Break、EX、Hanabi、Each/伪双押、Touch A-E 33 分区、TouchHold、全形态 Slide `- ^ < > v V p q pp qq s z w`、链式滑星、同头多滑星 `*`、`<HS*...>` 等）。
  - 完整支持 Alpha 扩展语法（默认关闭，可在菜单栏或设置中一键开启），覆盖 `SV`/`HS`/`COLOR`/`SIZE`/`ALPHA`/`ANGLE`/`TEXT`（支持多行字幕）、`JUDGELINE`/`JUDGELINEEXPAND`、噪域 `X...`、D 区外键 `1d..8d`、螺旋滑星 `<<`/`>>`、`SlideCode`、独立音符流 `@{...}`/`@*...*@`、块注释 `|*...*|`、皮肤覆盖 `~[...]` 及全系列画面滤镜；支持一键导出无特效纯净 Simai。
- **通用多场景高性能谱面播放器（`mapperdx-player`）**
  - `PreparedChart` + `evaluate_scene()` 与渲染后端彻底解耦，单次实例化解析 SDF `wgpu` 着色器渲染（附带纯 Rust CPU 软件光栅回退），既驱动制谱器实时 60/120fps 预览与离线视频导出，也可直接嵌入类 AstroDX 的游戏前端（支持通过 `GameplayState` 接入实时判定）。
  - 零专有或 GPL 资产捆绑：默认采用原创 MIT 程序化高辨识度 DX/SD 盘面配色与 DSP 打击音，同时完全兼容用户自定义外部皮肤目录（`tap.png`/`hold.png`/`star.png` 等）与外部 SFX 音效目录。
- **五类无理分析（`mapperdx-muri`）**
  - 180 TPS 判定精度与 33 触控区几何模型，覆盖**叠键无理**、**撞尾无理**、**外键无理**、**内屏无理**与**多押无理**，支持实时编辑器波浪线标红、侧栏一键跳转以及播放器垫片覆盖层高亮。
- **轻量原生跨平台 GUI（`longbridge/nsh`，严格关闭 JS）**
  - 支持 Linux（GTK 4）、macOS（AppKit）、Windows（Win32），`nsh` 仅启用 `shader` 与 `editor` 特性，彻底关闭 `js`（无 QuickJS）、WebView、Syntect 等重型依赖。
  - 顶部菜单栏 + 左中右三栏布局：左侧工程/难度/元数据/制谱工具/问题导航；中央 Simai 语法高亮代码编辑器 + 交互式 FFT 频谱图/波形/节拍时间轴与日志控制台；右侧 `wgpu` 实时播放器 + 物量统计密度图/无理报告/视频导出面板；独立分组设置弹窗（配置自动持久化至系统配置目录）。
- **跨平台硬解/硬编与软解/软编视频生成（`mapperdx-export`）**
  - 自动探测平台可用编码器（NVENC / VAAPI / VideoToolbox / QSV / AMF / Vulkan Video / libx264 / libx265 / VP9 / AV1 / GIF）与 PV 硬件解码，硬件初始化失败自动无缝降级软编。
  - 零临时图片落盘：GPU/CPU 离屏渲染帧经有界内存管道直推 FFmpeg，并自动混入高精度离线 BGM + 打击音轨。

## 模块架构

```text
crates/
├── mapperdx-simai   # 零 GUI 依赖：maidata 文档、Simai/Alpha 解析器、33 区几何与 Slide 轨迹、统计与变换
├── mapperdx-muri    # 零 GUI 依赖：180 TPS 静态 + 动态五类无理分析引擎
├── mapperdx-audio   # 纯 Rust：symphonia 解码、cpal 实时播放时钟、原创 DSP 打击音合成、rustfft 频谱提取
├── mapperdx-player  # 通用跨平台播放器：后端无关帧求值 + wgpu 单次实例化 SDF 着色器 + CPU 软件回退
├── mapperdx-export  # 跨平台视频生成：硬编/软编探测、PV 硬解/软解、有界通道零落盘管道与音频混流
└── mapperdx-app     # 基于 longbridge/nsh（无 JS）的桌面 GUI 与无头 CLI 入口
```

## 构建与运行

需要 Rust 工具链（`>= 1.97`，2024 Edition）；Linux 桌面构建需要 GTK 4 与 Pango 开发包；视频导出需要系统 PATH 中存在 `ffmpeg`。

```bash
# 运行全部单元测试
cargo test --workspace

# 启动图形界面
cargo run -p mapperdx-app

# 命令行工具：探测本机可用硬编/软编器
cargo run -p mapperdx-app -- encoders

# 命令行工具：谱面校验、统计与无理分析
cargo run -p mapperdx-app -- check path/to/maidata.txt --diff 5 [--alpha]

# 命令行工具：离线渲染并导出视频（自动硬件加速优先，可用 --accel hw|sw 强制指定）
cargo run -p mapperdx-app -- export path/to/maidata.txt -o out.mp4 --width 1080 --height 1080 --fps 60 --codec h264 --accel auto
```

## 许可证与第三方声明

本项目全部自有代码采用 [MIT License](LICENSE) 开源。第三方依赖、MIT 配色来源及行为规范参考项目详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
