//! 桥接 `mapperdx-player::WgpuChartRenderer`（真实皮肤贴图图集）与 `nsh-gpu::GpuRenderer`。

use std::sync::Arc;

use mapperdx_muri::MuriReport;
use mapperdx_player::{PlayerConfig, PreparedChart, SkinAtlas, WgpuChartRenderer, evaluate_scene};
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker};
use parking_lot::Mutex;

/// 渲染线程与 UI 主线程共享的轻量级播放器快照。
pub struct PlayerRenderShared {
    pub prepared: Arc<PreparedChart>,
    pub player_config: PlayerConfig,
    pub muri_report: Option<Arc<MuriReport>>,
    pub is_playing: bool,
    pub clock_fn: Arc<dyn Fn() -> f64 + Send + Sync>,
    pub waker: Option<GpuWaker>,
}

impl PlayerRenderShared {
    pub fn wake(&self) {
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

/// 嵌入 `nsh_core::gpu_view().renderer(...)` 的实时 GPU 真实贴图谱面渲染器。
pub struct MapperDxGpuRenderer {
    shared: Arc<Mutex<PlayerRenderShared>>,
    renderer: Option<WgpuChartRenderer>,
}

impl MapperDxGpuRenderer {
    pub fn new(shared: Arc<Mutex<PlayerRenderShared>>) -> Self {
        Self {
            shared,
            renderer: None,
        }
    }
}

impl GpuRenderer for MapperDxGpuRenderer {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.shared.lock().waker = Some(cx.waker());
    }

    fn animating(&self) -> bool {
        self.shared.lock().is_playing
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let (prepared, cfg, muri, t) = {
            let st = self.shared.lock();
            let t = (st.clock_fn)();
            (
                Arc::clone(&st.prepared),
                st.player_config.clone(),
                st.muri_report.clone(),
                t,
            )
        };

        let format = frame.format();
        let wanted_key = format!(
            "{}:{}",
            match cfg.skin_preset {
                mapperdx_player::SkinPreset::Dx => "dx",
                mapperdx_player::SkinPreset::Sd => "sd",
            },
            cfg.custom_skin_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );

        let need_rebuild = self
            .renderer
            .as_ref()
            .is_none_or(|r| r.format() != format);
        if need_rebuild {
            let atlas = SkinAtlas::load(cfg.skin_preset, cfg.custom_skin_dir.as_deref());
            self.renderer = Some(WgpuChartRenderer::new(
                frame.device(),
                frame.queue(),
                format,
                atlas,
            ));
        } else if let Some(r) = self.renderer.as_mut()
            && r.skin_key() != wanted_key
        {
            let atlas = SkinAtlas::load(cfg.skin_preset, cfg.custom_skin_dir.as_deref());
            r.set_atlas(frame.device(), frame.queue(), atlas);
        }

        let scene = evaluate_scene(&prepared, t, &cfg, muri.as_deref(), None);

        let width = frame.width();
        let height = frame.height();
        let queue = frame.queue().clone();
        let target = frame.target().clone();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.render(&queue, frame.encoder(), &target, width, height, &scene);
        }
    }
}
