# MapperDX 最小网页播放器示例

基于 `mapperdx-web`（`wgpu` WebGPU / WebGL2 + `wasm-bindgen`）的最小单页播放器，自动加载项目内置资产与谱面目录资源：

- **自动加载项目内置资产**：启动时并行拉取 `assets/skin`（DX/SD）、`assets/fireworks`、`assets/fonts/XiaolaiMono-Regular.subset.ttf` 与 `assets/SFX/*.wav` 街机打击音效。
- **自动发现谱面目录资产**：
  - 点击「打开目录」或直接将整个谱面文件夹拖入舞台，自动识别 `maidata.txt`、音频（`track.mp3`/`ogg`/`wav`/`flac`）、封面（`bg.png`/`jpg`/`webp`）及 Alpha 自定义图片贴图。
  - 支持 URL 参数自动加载静态目录：例如 `?chart=/path/to/chart_dir/&diff=5&skin=dx&alpha=0`。
  - 若将谱面目录放在 `examples/web-player/chart/`，打开页面时会自动探测并加载。

## 构建与运行

```bash
# 1. 编译 WASM 并生成 JS 绑定到 examples/web-player/pkg/
bash examples/web-player/build.sh

# 2. 在仓库根目录启动本地静态服务（需同时提供 /assets/ 与 /examples/web-player/）
python3 -m http.server 8080
```

在浏览器打开 `http://localhost:8080/examples/web-player/` 即可使用。
