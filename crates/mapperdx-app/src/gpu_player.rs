//! 桥接 `mapperdx-player::WgpuChartRenderer`（22 层真实皮肤 + 烟花 + 中央描边 HUD + Alpha 后处理）与 `nsh-gpu::GpuRenderer`。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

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
    /// 至少完成一帧 GPU 提交标志（保证冷启动首屏无需点击即上屏）
    pub first_frame_rendered: Arc<AtomicBool>,
    /// 待补刷帧数（暂停态拖动进度条、加载封面或切换设置时保证 100% 刷出最新画面）
    pub dirty_frames: AtomicU8,
}

impl PlayerRenderShared {
    pub fn wake(&self) {
        self.dirty_frames.store(2, Ordering::Release);
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

/// 嵌入 `nsh_core::gpu_view().renderer(...)` 的实时 GPU 谱面渲染器。
pub struct MapperDxGpuRenderer {
    shared: Arc<Mutex<PlayerRenderShared>>,
    renderer: Option<WgpuChartRenderer>,
    preloaded_atlas: Option<Arc<SkinAtlas>>,
    uploaded_bg_id: u64,
    waker: Option<GpuWaker>,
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
        if self.preloaded_atlas.is_none() && self.renderer.is_none() {
            self.preloaded_atlas =
                Some(SkinAtlas::load_cached(cfg.skin_preset, cfg.custom_skin_dir.as_deref()));
        }
        waker.wake();
    }

    fn animating(&self) -> bool {
        if self.startup_ticks_left > 0 {
            return true;
        }
        let st = self.shared.lock();
        st.is_playing || st.dirty_frames.load(Ordering::Acquire) > 0
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let (prepared, cfg, muri, bg_img, chart_dir, t, first_rendered) = {
            let st = self.shared.lock();
            let cur_dirty = st.dirty_frames.load(Ordering::Acquire);
            if cur_dirty > 0 {
                st.dirty_frames.store(cur_dirty - 1, Ordering::Release);
            }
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
        let skin_prefix = match cfg.skin_preset {
            mapperdx_player::SkinPreset::Dx => "dx:",
            mapperdx_player::SkinPreset::Sd => "sd:",
        };
        let skin_matches = |current: &str| -> bool {
            let Some(rest) = current.strip_prefix(skin_prefix) else {
                return false;
            };
            match cfg.custom_skin_dir.as_deref() {
                Some(p) => rest == p.to_string_lossy().as_ref(),
                None => rest.is_empty(),
            }
        };

        let need_rebuild = self.renderer.as_ref().is_none_or(|r| r.format() != format);
        if need_rebuild {
            let atlas = self
                .preloaded_atlas
                .take()
                .filter(|a| skin_matches(&a.skin_key))
                .unwrap_or_else(|| {
                    SkinAtlas::load_cached(cfg.skin_preset, cfg.custom_skin_dir.as_deref())
                });
            self.renderer = Some(WgpuChartRenderer::new(
                frame.device(),
                frame.queue(),
                format,
                atlas,
            ));
            self.uploaded_bg_id = 0;
        } else if let Some(r) = self.renderer.as_mut()
            && !skin_matches(r.skin_key())
        {
            let atlas = SkinAtlas::load_cached(cfg.skin_preset, cfg.custom_skin_dir.as_deref());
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
