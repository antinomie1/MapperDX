# AGENTS.md

本文件面向在 MapperDX 仓库中协作的编码 Agent，核心目标是保持代码精简、架构单一真源，杜绝过度工程与补丁式堆砌。

## 模块边界与依赖分层（单一真源）

依赖必须严格自底向上单向流动，禁止反向依赖、跨层耦合或在宿主层复制核心逻辑：

| 模块 | 唯一职责 | 允许依赖的内部 crate | 严禁越界（不要放进来） |
| --- | --- | --- | --- |
| `mapperdx-simai` | maidata 读写、Simai / Alpha 解析、33 区几何、Slide 轨迹、统计、盘面变换、光标同步 | 无 | 文件系统/网络 I/O、音频、GPU、UI、WASM 绑定 |
| `mapperdx-muri` | 180 TPS 静态/动态五类无理分析 | `simai` | 渲染、音频、I/O、UI 状态 |
| `mapperdx-audio` | 原生音频解码、低延迟混音、亚毫秒时钟、打击音与波形包络 | `simai` | GPU、UI、WASM 兼容代码（Web 音频由浏览器 Web Audio 承担） |
| `mapperdx-player` | 跨平台谱面评估、特效/Alpha 视觉管线、皮肤/字体加载（原生路径 + 内存字节）、`wgpu` 渲染与 CPU 回退 | `simai`, `muri` | `nsh-*`、`mapperdx-audio`/`cpal`、`web-sys`、编辑器状态或文件系统强依赖（必须保持 `wasm32` 可编译） |
| `mapperdx-export` | 仅原生端离线视频渲染、混音与外部 `ffmpeg` 探测/流式编码 | `simai`, `muri`, `audio`, `player` | GUI / `nsh-*`、交互状态、WASM 逻辑 |
| `mapperdx-app/ui/` | 全部编辑器界面（TSX 组件、状态、样式令牌、i18n）；桌面与 Web 唯一真源 | 通过 RPC/事件与宿主通信 | 在 TS 中重写 Simai 解析、无理算法或渲染逻辑；禁止复制第二套 Web UI |
| `mapperdx-app` | 原生桌面宿主（`nsh` QuickJS、文件对话框、设置持久化、`nsh-gpu` 桥接、Simai 高亮）与无头 CLI | `simai`, `muri`, `audio`, `player`, `export` | 把可复用的谱面/渲染/分析算法写死在桌面后端 |
| `mapperdx-web` + `examples/web-player` | 最小可嵌入 WASM 播放器绑定（WebGPU/WebGL2）与网页音频/加载示例 | `simai`, `player` | `nsh-*`、编辑器功能、重型依赖 |
| `mapperdx-web-editor` + `examples/web-editor` | 完整浏览器编辑器宿主（直接打包 `mapperdx-app/ui/`、对齐桌面 RPC 协议、Web Audio/文件 API 桥接） | `simai`, `muri`, `player` | 复制 TSX 页面、引入原生 I/O 或 `mapperdx-audio`/`mapperdx-export` |

**跨端一致性规则**：
- 新增谱面语法、变换、无理规则或渲染特性，只改对应底层 crate（`simai` / `muri` / `player`），桌面与 Web 自动继承。
- 新增编辑器 UI 或 RPC 能力，先改 `mapperdx-app/ui/`，再同步补齐 `mapperdx-app` 与 `mapperdx-web-editor` 两端薄适配，保持协议一致。

## 核心工程准则

1. **根因修复，禁止修修补补**
   - 发现 Bug 时定位根因直接修改原逻辑，不要叠加特判、状态补丁、延时重试或兜底分支掩盖症状。
   - 若旧设计已不再适用，直接简化或重写受影响模块，不保留“新旧两套并存”。

2. **控制体积，拒绝过度膨胀**
   - 不做无实际调用方的提前抽象、泛化层、配置开关或过度拆分文件。
   - 严控新增依赖，优先复用已有 crate 或标准库，避免拉高桌面二进制与 WASM 体积。
   - 桌面与 Web 共享核心逻辑与 TSX UI，差异仅收口在最薄的宿主适配层，不复制整套界面或解析代码。

3. **改动即清理**
   - 替换功能后立即删除死代码、废弃字段、历史残留开关、未用资产与临时脚本，不用注释留尸。
   - 提交前确保工作区不含 `target/`、`examples/*/pkg`、`examples/*/dist`、截图或临时媒体文件。

4. **UI 一致性**
   - 复用 `crates/mapperdx-app/ui/` 既有控件与样式令牌，同行为使用同控件；不滥用饱和色、大圆角或无意义装饰。
   - 保持栅格对齐与侧栏/弹窗最小可用尺寸，预览舞台严格锁定 1:1 比例。

## 常用验证

```bash
# 单元测试与静态检查（改动后必跑）
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 如改动涉及 WASM 播放器或完整 Web 编辑器
bash examples/web-player/build.sh
bash examples/web-editor/build.sh
```

## 文档与沟通

- 代码注释、文档与面向用户文案默认使用简洁中文。
- 不修改现有许可证与版权声明（GPL-3.0，作者 `antinomie1`，仓库 `https://github.com/antinomie1/MapperDX`）。
