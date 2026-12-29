# MapperDX 完整网页版编辑器

基于 `nsh-platform-web` + `nsh-gpu` + `mapperdx-player`，将桌面端同一套 `crates/mapperdx-app/ui/` TSX 界面、Simai 增量语法高亮编辑器、180 TPS 无理分析、波形时间轴、`1:1` 实时 WebGPU 预览舞台、33 区触控快捷盘、BPM 测速、盘面变换、封面 PNG 导出与 ZIP 打包完整编译运行在浏览器中。

## 构建与运行

```bash
# 1. 编译完整编辑器 WASM 运行时与前端资源到 examples/web-editor/dist/
bash examples/web-editor/build.sh

# 2. 在仓库根目录启动静态服务
python3 -m http.server 8080
```

在支持 WebGPU 的浏览器打开 `http://localhost:8080/examples/web-editor/` 即可使用（支持点击「打开谱面」选择整个谱面目录，或直接将谱面文件夹拖进浏览器窗口）。
