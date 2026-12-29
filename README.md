# MapperDX

基于 Rust 构建的轻量级跨平台 maimaiDX 谱面编辑器与实时预览工具。

## 模块架构

```text
crates/
├── mapperdx-simai   # maidata 读写、Simai / Alpha 语法解析、33 区几何与 Slide 轨迹、统计、盘面变换
├── mapperdx-muri    # 静态与动态无理分析引擎
├── mapperdx-audio   # 纯 Rust 音频解码、实时混音、亚毫秒时钟、打击音效与波形包络
├── mapperdx-player  # 跨平台实时谱面播放器与 wgpu GPU 渲染器（含 Alpha 扩展特效）
├── mapperdx-export  # 跨平台视频生成与 FFmpeg 导出
├── mapperdx-web         # WASM 网页播放器绑定（wgpu WebGPU / WebGL2 + wasm-bindgen）
├── mapperdx-web-editor  # 完整编辑器 WebAssembly 运行时（nsh-platform-web + WebGPU / WebGL2 播放器）
└── mapperdx-app         # Rust 后端、嵌入式 TSX 原生桌面界面（longbridge/nsh）与无头 CLI
    └── ui/              # 深浅双色工作室界面、1:1 实时预览舞台、波形时间轴、谱库与中英双语 i18n
examples/
├── web-player/          # 最小单页 WASM 网页播放器示例（含 Web Audio 同步与拖拽加载）
└── web-editor/          # 完整浏览器版 MapperDX 编辑器（复用全部 TSX UI 与 Rust 后端）
assets/                  # 皮肤贴图、背景与引导资源、判定与烟花贴图、HUD 字体及打击音效
```

## 构建与运行

需要 Rust 工具链（2024 Edition）；Linux 桌面构建需要 GTK 4 与 Pango 开发包；视频导出与媒体工具需要系统 `PATH` 中存在 `ffmpeg`；构建界面字节码无需安装 Node.js。

```bash
# 运行全工作区测试
cargo test --workspace

# 启动图形界面（可选传入 maidata.txt 直接打开）
cargo run -p mapperdx-app
cargo run -p mapperdx-app -- path/to/maidata.txt

# CLI：探测本机可用硬编/软编器
cargo run -p mapperdx-app -- encoders

# CLI：谱面校验、统计与无理分析
cargo run -p mapperdx-app -- check path/to/maidata.txt --diff 5 [--alpha]

# CLI：离线渲染并导出视频
cargo run -p mapperdx-app -- export path/to/maidata.txt -o out.mp4 --aspect 16:9 --res 1080p --fps 60 --codec h264 --accel auto [--alpha]

# WASM 网页播放器示例（需安装 wasm32-unknown-unknown 目标与 wasm-bindgen-cli）
bash examples/web-player/build.sh
python3 -m http.server 8080  # 访问 http://localhost:8080/examples/web-player/

# 完整浏览器版编辑器（WASM，复用全部桌面端 TSX 界面）
bash examples/web-editor/build.sh
python3 -m http.server 8080  # 访问 http://localhost:8080/examples/web-editor/
```

推送到 `main` 后 GitHub Actions 会自动部署网页编辑器到 GitHub Pages：<https://antinomie1.github.io/MapperDX/examples/web-editor/>。

## 许可证与版权声明

Copyright (C) 2026 antinomie1.

本项目仓库地址：[https://github.com/antinomie1/MapperDX](https://github.com/antinomie1/MapperDX)。源码遵循 [GNU General Public License v3.0](LICENSE) 发布；第三方依赖、字体、媒体资产及参考实现声明详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
