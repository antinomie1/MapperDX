//! 桥接 `mapperdx-player::WgpuChartRenderer`（22 层真实皮肤 + Modern Firework + 中央描边 HUD）与 `nsh-gpu::GpuRenderer`。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mapperdx_muri::MuriReport;
use mapperdx_player::{
    BackgroundImage, PlayerConfig, PreparedChart, SkinAtlas, WgpuChartRenderer, evaluate_scene,
};
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker};
use parking_lot::Mutex;

/// 渲染线程与 UI 主线程共享的轻量级播放器快照。
pub struct PlayerRenderShared {
    pub prepared: Arc<PreparedChart>,
    pub player_config: PlayerConfig,
    pub muri_report: Option<Arc<MuriReport>>,
    pub bg_image: Option<(u64, Arc<BackgroundImage>)>,
    pub chart_dir: Option<PathBuf>,
    pub is_playing: bool,
    pub clock_fn: Arc<dyn Fn() -> f64 + Send + Sync>,
    pub waker: Option<GpuWaker>,
    /// 是否已完成至少一帧 GPU 提交并通知主线程上屏（解决启动后需点击才渲染问题）
    pub first_frame_rendered: Arc<AtomicBool>,
}

impl PlayerRenderShared {
    pub fn wake(&self) {
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

/// 嵌入 `nsh_core::gpu_view().renderer(...)` 的实时 GPU 谱面渲染器。
pub struct MapperDxGpuRenderer {
    shared: Arc<Mutex<PlayerRenderShared>>,
    renderer: Option<WgpuChartRenderer>,
    preloaded_atlas: Option<SkinAtlas>,
    uploaded_bg_id: u64,
    waker: Option<GpuWaker>,
    /// 启动首几帧保持 `animating() == true`，保证读回缓冲区完成后立即上屏无需点击
    startup_ticks_left: u8,
}

impl MapperDxGpuRenderer {
    pub fn new(shared: Arc<Mutex<PlayerRenderShared>>) -> Self {
        Self {
            shared,
            renderer: None,
            preloaded_atlas: None,
            uploaded_bg_id: 0,
            waker: None,
            startup_ticks_left: 6,
        }
    }
}

impl GpuRenderer for MapperDxGpuRenderer {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        let waker = cx.waker();
        let cfg = {
            let mut st = self.shared.lock();
            st.waker = Some(waker.clone());
            st.player_config.clone()
        };
        self.waker = Some(waker.clone());
        // 在 prepare 阶段提前解码并打包皮肤图集，避免阻塞首个渲染帧
        if self.preloaded_atlas.is_none() && self.renderer.is_none() {
            self.preloaded_atlas =
                Some(SkinAtlas::load(cfg.skin_preset, cfg.custom_skin_dir.as_deref()));
        }
        waker.wake();
    }

    fn animating(&self) -> bool {
        self.startup_ticks_left > 0 || self.shared.lock().is_playing
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let (prepared, cfg, muri, bg_img, chart_dir, t, first_rendered) = {
            let st = self.shared.lock();
            let t = (st.clock_fn)();
            (
                Arc::clone(&st.prepared),
                st.player_config.clone(),
                st.muri_report.clone(),
                st.bg_image.clone(),
                st.chart_dir.clone(),
                t,
                Arc::clone(&st.first_frame_rendered),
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
            let atlas = self
                .preloaded_atlas
                .take()
                .filter(|a| a.skin_key == wanted_key)
                .unwrap_or_else(|| {
                    SkinAtlas::load(cfg.skin_preset, cfg.custom_skin_dir.as_deref())
                });
            self.renderer = Some(WgpuChartRenderer::new(
                frame.device(),
                frame.queue(),
                format,
                atlas,
            ));
            self.uploaded_bg_id = 0;
        } else if let Some(r) = self.renderer.as_mut()
            && r.skin_key() != wanted_key
        {
            let atlas = SkinAtlas::load(cfg.skin_preset, cfg.custom_skin_dir.as_deref());
            r.set_atlas(frame.device(), frame.queue(), atlas);
        }

        let target_bg_id = bg_img.as_ref().map(|(id, _)| *id).unwrap_or(0);
        if target_bg_id != self.uploaded_bg_id
            && let Some(r) = self.renderer.as_mut()
        {
            r.set_background(
                frame.device(),
                frame.queue(),
                bg_img.as_ref().map(|(_, b)| b.as_ref()),
            );
            self.uploaded_bg_id = target_bg_id;
        }

        let scene = evaluate_scene(&prepared, t, &cfg, muri.as_deref(), None);

        let width = frame.width();
        let height = frame.height();
        let device = frame.device().clone();
        let queue = frame.queue().clone();
        let target = frame.target().clone();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_chart_dir(chart_dir.as_deref());
            renderer.render(&device, &queue, frame.encoder(), &target, width, height, &scene);
        }

        if self.startup_ticks_left > 0 {
            self.startup_ticks_left -= 1;
            if let Some(w) = self.waker.clone() {
                let flag = Arc::clone(&first_rendered);
                frame.on_gpu_done(move || {
                    flag.store(true, Ordering::Release);
                    w.wake();
                });
            }
        } else {
            first_rendered.store(true, Ordering::Release);
        }
    }
}
