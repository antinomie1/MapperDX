# MapperDX

基于 Rust 打造的高性能、现代化、轻量级跨平台 maimaiDX 制谱器。

## 模块架构

```text
crates/
├── mapperdx-simai   # 零 GUI 依赖：maidata 文档、Simai/Alpha 全语法解析、33 区几何与 Slide 轨迹、统计与变换
├── mapperdx-muri    # 零 GUI 依赖：180 TPS 静态 + 动态五类无理分析引擎
├── mapperdx-audio   # 纯 Rust：symphonia 解码、cpal 混音、亚毫秒插值时钟、街机 WAV 打击音与高密度波形包络
├── mapperdx-player  # 通用跨平台播放器：22 层场景求值、官机时序与特效、完整 Alpha 扩展渲染、4×MSAA+Mipmap wgpu 渲染器与 CPU 回退
├── mapperdx-export  # 跨平台视频生成：多比例/清晰度预设、硬编/软编探测、PV 硬解/软解、异步离屏 GPU 零落盘导出
└── mapperdx-app     # 基于 longbridge/nsh 的原生桌面 GUI 与无头 CLI
assets/
├── skin/dx/         # DX 皮肤贴图（SD 自动回退复用公共贴图）
├── skin/sd/         # SD 皮肤差异贴图
├── background/      # 判定圈与 33 触控区背景贴图
├── noteguide/       # NoteGuide 同心引导弧、Hold 尾引导与 Each 连线贴图
├── judge_effects/   # 街机判定光效与悬停贴图
├── fireworks/       # 官机标准烟花与 Modern 彩球烟花贴图
├── fonts/           # 中央 HUD 与字幕字体
└── SFX/             # 街机打击音 WAV 资产
```

## 构建与运行

需要 Rust 工具链（2024 Edition）；Linux 桌面构建需要 GTK 4 与 Pango 开发包；视频导出需要系统 PATH 中存在 `ffmpeg`。

```bash
# 运行全工作区测试
cargo test --workspace

# 启动图形界面
cargo run -p mapperdx-app

# CLI：探测本机可用硬编/软编器
cargo run -p mapperdx-app -- encoders

# CLI：谱面校验、统计与无理分析
cargo run -p mapperdx-app -- check path/to/maidata.txt --diff 5 [--alpha]

# CLI：离线渲染并导出视频（支持 --aspect 1:1|4:3|16:9|9:16、--res 720p|1080p|1440p 与 --accel auto|hw|sw）
cargo run -p mapperdx-app -- export path/to/maidata.txt -o out.mp4 --aspect 16:9 --res 1080p --fps 60 --codec h264 --accel auto [--alpha]
```

## 许可证与第三方声明

本项目遵循 [GNU General Public License v3.0](LICENSE) 发布。内置上游美术/音频资产出处、第三方依赖与规范参考详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
