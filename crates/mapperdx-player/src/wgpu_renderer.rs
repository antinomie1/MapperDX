//! 基于 `wgpu` 的 22 层双通道 GPU 谱面渲染器（4× MSAA + Mipmap + 4-sample Footprint + 烟花 + 矢量描边中央 HUD）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::alpha_filter::AlphaFilterFrame;
use crate::alpha_glass::{GlassUniforms, GlassVertex, build_glass_mesh};
use crate::alpha_noise::NoiseVertex;
use crate::center_hud::{
    CaptionCacheKey, CenterHudBitmap, CenterHudKey, build_center_hud_key, rasterize_caption,
    rasterize_center_hud,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::config::SkinPreset;
use crate::effects::ModernFireworkState;
use crate::scene::{FrameScene, SpriteDraw, SpriteEffect};
use crate::skin::{BackgroundImage, SkinAtlas};
use crate::standard_firework::StandardFireworkMaterial;

const STAGE_DIM_WGSL: &str = include_str!("stage_dim.wgsl");
const FIREWORK_WGSL: &str = include_str!("firework.wgsl");
const STD_FIREWORK_WGSL: &str = include_str!("standard_firework.wgsl");
const SPRITE_WGSL: &str = include_str!("sprite.wgsl");
const ALPHA_NOISE_WGSL: &str = include_str!("alpha_noise.wgsl");
const ALPHA_GLASS_WGSL: &str = include_str!("alpha_glass.wgsl");
const POST_WGSL: &str = include_str!("post.wgsl");

const MSAA_SAMPLES: u32 = 4;
const MAX_INSTANCES: usize = 8192;
const MAX_NOISE_VERTICES: usize = 4096;
const MAX_STD_FW_PARTICLES: usize = 512;
/// 感知 sRGB 空间离屏格式（Premultiplied SourceOver 混合）。
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct StageUniforms {
    viewport: [f32; 4],
    media_dim: [f32; 4],
    base_color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FireworkUniforms {
    viewport: [f32; 4],
    geom: [f32; 4],
    fw_hole: [f32; 4],
    balls: [f32; 4],
    timing: [f32; 4],
    misc: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct StdFwUniforms {
    vp: [f32; 4],
    center_clip: [f32; 4],
    fade_mat: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct StdFwParticleGpu {
    geom: [f32; 4],
    tint: [f32; 4],
    extra: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SpriteFrameUniforms {
    params: [f32; 4],
    xform_row0: [f32; 4],
    xform_row1: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct NoiseUniforms {
    params: [f32; 4],
    xform_row0: [f32; 4],
    xform_row1: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SpriteInstanceGpu {
    rect: [f32; 4],
    uv_rect: [f32; 4],
    xform: [f32; 4],
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    frame: [f32; 4],
    glow: [f32; 4],
    grade: [f32; 4],
    interference: [f32; 4],
    lens: [f32; 4],
    mosaic: [f32; 4],
    glass: [f32; 4],
    finish: [f32; 4],
    tint: [f32; 4],
    output_cfg: [f32; 4],
}

/// 跨平台 GPU 谱面渲染器（实时预览与离线视频导出 100% 共享同一管线）。
pub struct WgpuChartRenderer {
    target_format: wgpu::TextureFormat,
    atlas: Arc<SkinAtlas>,

    // Pass 1a & 1f: Stage Background + Anti-Aliased Dim Mask & Alpha Deferred Outer Cover
    stage_pipeline: wgpu::RenderPipeline,
    outer_cover_pipeline: wgpu::RenderPipeline,
    stage_bgl: wgpu::BindGroupLayout,
    stage_uniform_buf: wgpu::Buffer,
    outer_cover_uniform_buf: wgpu::Buffer,
    stage_bind_group: wgpu::BindGroup,
    outer_cover_bind_group: wgpu::BindGroup,
    bg_texture: wgpu::Texture,
    bg_dims: [f32; 2],
    bg_tex_size: (u32, u32),
    has_bg: bool,

    // Pass 1b: Alpha 33-Sensor Voronoi Noise Pipeline
    noise_pipeline: wgpu::RenderPipeline,
    noise_uniform_buf: wgpu::Buffer,
    noise_bind_group: wgpu::BindGroup,
    noise_vbuf: wgpu::Buffer,
    noise_capacity: usize,

    // Pass 1c/1e: Footprint-Supersampled Sprite Pipeline
    sprite_pipeline: wgpu::RenderPipeline,
    overlay_sprite_pipeline: wgpu::RenderPipeline,
    sprite_bgl: wgpu::BindGroupLayout,
    sprite_frame_buf: wgpu::Buffer,
    display_frame_buf: wgpu::Buffer,
    caption_frame_buf: wgpu::Buffer,
    atlas_sampler: wgpu::Sampler,
    atlas_texture: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    atlas_display_bind_group: wgpu::BindGroup,
    instance_buf: wgpu::Buffer,
    instance_capacity: usize,

    // 谱面目录相对图片覆盖缓存（~[custom.png]）
    chart_dir: Option<PathBuf>,
    custom_textures: HashMap<String, Option<(wgpu::Texture, wgpu::BindGroup, f32)>>,

    // Pass 3: Alpha <TEXT*(...)> 顶层字幕纹理缓存
    caption_cache: HashMap<CaptionCacheKey, (wgpu::Texture, wgpu::BindGroup, u32, u32)>,
    caption_inst_buf: wgpu::Buffer,

    // Pass 1c: Cached Center HUD (XiaolaiMono outlined texture, rendered under firework & outline!)
    hud_texture: wgpu::Texture,
    hud_bind_group: wgpu::BindGroup,
    cached_hud_key: Option<CenterHudKey>,
    cached_hud_bmp: Option<CenterHudBitmap>,

    // Pass 1d: Modern Firework Pipeline
    firework_pipeline: wgpu::RenderPipeline,
    firework_bgl: wgpu::BindGroupLayout,
    firework_uniform_buf: wgpu::Buffer,
    firework_bind_group: wgpu::BindGroup,
    firework_ball_tex: wgpu::Texture,
    has_firework_ball: bool,

    // Pass 1d-alt: Standard Firework Pipeline
    std_fw_bgl: wgpu::BindGroupLayout,
    std_fw_rainbow_pipeline: wgpu::RenderPipeline,
    std_fw_ring_pipeline: wgpu::RenderPipeline,
    std_fw_screen_pipeline: wgpu::RenderPipeline,
    std_fw_composite_pipeline: wgpu::RenderPipeline,
    std_fw_uniform_buf: wgpu::Buffer,
    std_fw_instance_buf: wgpu::Buffer,
    std_fw_star_bg: wgpu::BindGroup,
    std_fw_rays_bg: wgpu::BindGroup,
    std_fw_ring_bg: wgpu::BindGroup,
    _std_fw_star_tex: wgpu::Texture,
    _std_fw_rays_tex: wgpu::Texture,
    _std_fw_ring_mask_tex: wgpu::Texture,
    _std_fw_ring_color_tex: wgpu::Texture,
    std_fw_layer_tex: Option<wgpu::Texture>,
    std_fw_layer_view: Option<wgpu::TextureView>,
    std_fw_comp_bg: Option<wgpu::BindGroup>,

    // 4× MSAA Intermediate Scene Target + Resolve Target
    msaa_tex: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    resolve_tex: Option<wgpu::Texture>,
    resolve_view: Option<wgpu::TextureView>,
    cached_size: (u32, u32),

    // Alpha SHATTER 3D Glass Optical Map Pass (RGBA16F + Depth32Float)
    glass_pipeline: wgpu::RenderPipeline,
    glass_uniform_buf: wgpu::Buffer,
    glass_bind_group: wgpu::BindGroup,
    glass_vertex_buf: wgpu::Buffer,
    glass_vertex_count: u32,
    glass_tex: Option<wgpu::Texture>,
    glass_view: Option<wgpu::TextureView>,
    glass_depth_tex: Option<wgpu::Texture>,
    glass_depth_view: Option<wgpu::TextureView>,

    // Alpha TRAIL 4-Slot History Ring Buffer (rotated every 5 ticks)
    history_tex: Option<[wgpu::Texture; 4]>,
    history_rot: usize,
    trail_seeded: u32,
    trail_ticks: u32,
    last_filter_time: f64,

    // Pass 2: Alpha 29-Filter Post-Processing + Accurate Target Color Space Output
    post_pipeline: wgpu::RenderPipeline,
    post_bgl: wgpu::BindGroupLayout,
    post_uniform_buf: wgpu::Buffer,
    post_sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    /// 4 个预绑定环形轮换 BindGroup（对应 `history_rot = 0..4`，零每帧分配）
    post_bind_groups: Option<[wgpu::BindGroup; 4]>,

    // 可复用每帧实例与批次缓冲，避免播放期每帧堆分配抖动
    packed_buf: Vec<SpriteInstanceGpu>,
    note_runs_buf: Vec<(Option<u32>, u32, u32)>,
    effect_runs_buf: Vec<(Option<u32>, u32, u32)>,
    std_fw_particles_buf: Vec<StdFwParticleGpu>,
}

impl WgpuChartRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        atlas: Arc<SkinAtlas>,
    ) -> Self {
        let premul_blend = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mapperdx-linear-mip-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mapperdx-post-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mapperdx-nearest-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        // 1. Stage Dim Pipeline
        let stage_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-stage-dim-wgsl"),
            source: wgpu::ShaderSource::Wgsl(STAGE_DIM_WGSL.into()),
        });
        let stage_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-stage-bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                tex2d_entry(1, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(2, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let stage_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-stage-pl"),
            bind_group_layouts: &[Some(&stage_bgl)],
            immediate_size: 0,
        });
        let stage_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-stage-pipeline"),
            layout: Some(&stage_pl),
            vertex: wgpu::VertexState {
                module: &stage_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &stage_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        let outer_cover_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-outer-cover-pipeline"),
            layout: Some(&stage_pl),
            vertex: wgpu::VertexState {
                module: &stage_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &stage_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(premul_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        let stage_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-stage-ubuf"),
            contents: bytemuck::bytes_of(&StageUniforms {
                viewport: [1080.0, 1080.0, 0.95, 0.0],
                media_dim: [1.0, 1.0, 0.0, 1.0],
                base_color: [0.04, 0.04, 0.045, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let outer_cover_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-outer-cover-ubuf"),
            contents: bytemuck::bytes_of(&StageUniforms {
                viewport: [1080.0, 1080.0, 0.95, 0.0],
                media_dim: [1.0, 1.0, 0.5, 0.0],
                base_color: [0.0, 0.0, 0.0, 2.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let (bg_texture, bg_view) = create_rgba_texture_single_mip(device, queue, 1, 1, &[0, 0, 0, 255]);
        let stage_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-stage-bg"),
            layout: &stage_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: stage_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&bg_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&post_sampler),
                },
            ],
        });
        let outer_cover_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-outer-cover-bg"),
            layout: &stage_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: outer_cover_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&bg_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&post_sampler),
                },
            ],
        });

        // 2. Sprite Pipeline
        let sprite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-sprite-wgsl"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_WGSL.into()),
        });
        let sprite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-sprite-bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                tex2d_entry(1, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(2, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let sprite_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-sprite-pl"),
            bind_group_layouts: &[Some(&sprite_bgl)],
            immediate_size: 0,
        });
        let sprite_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SpriteInstanceGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let sprite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-sprite-pipeline"),
            layout: Some(&sprite_pl),
            vertex: wgpu::VertexState {
                module: &sprite_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(sprite_instance_layout.clone())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sprite_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(premul_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        let overlay_sprite_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mapperdx-overlay-sprite-pipeline"),
                layout: Some(&sprite_pl),
                vertex: wgpu::VertexState {
                    module: &sprite_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(sprite_instance_layout)],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &sprite_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
                        blend: Some(premul_blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
        let default_sprite_frame = SpriteFrameUniforms {
            params: [1080.0, 1080.0, 0.95, 0.0],
            xform_row0: [1.0, 0.0, 0.0, 0.0],
            xform_row1: [0.0, 1.0, 0.0, 0.0],
        };
        let sprite_frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-sprite-ubuf"),
            contents: bytemuck::bytes_of(&default_sprite_frame),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let display_frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-display-ubuf"),
            contents: bytemuck::bytes_of(&default_sprite_frame),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let caption_frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-caption-ubuf"),
            contents: bytemuck::bytes_of(&default_sprite_frame),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let (atlas_texture, atlas_view) = create_rgba_texture_with_mips(
            device,
            queue,
            atlas.width,
            atlas.height,
            &atlas.pixels,
            true,
        );
        let atlas_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-atlas-bg"),
            layout: &sprite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sprite_frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&linear_sampler),
                },
            ],
        });
        let atlas_display_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-atlas-display-bg"),
            layout: &sprite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: display_frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&linear_sampler),
                },
            ],
        });
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx-sprite-instances"),
            size: (MAX_INSTANCES * std::mem::size_of::<SpriteInstanceGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let caption_inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx-caption-instances"),
            size: (64 * std::mem::size_of::<SpriteInstanceGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // 2b. Alpha 33-Sensor Voronoi Noise Pipeline
        let noise_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-alpha-noise-wgsl"),
            source: wgpu::ShaderSource::Wgsl(ALPHA_NOISE_WGSL.into()),
        });
        let noise_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-alpha-noise-bgl"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let noise_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-alpha-noise-pl"),
            bind_group_layouts: &[Some(&noise_bgl)],
            immediate_size: 0,
        });
        let noise_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-alpha-noise-pipeline"),
            layout: Some(&noise_pl),
            vertex: wgpu::VertexState {
                module: &noise_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<NoiseVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 8,
                            shader_location: 1,
                            format: wgpu::VertexFormat::Float32x4,
                        },
                        wgpu::VertexAttribute {
                            offset: 24,
                            shader_location: 2,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &noise_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(premul_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        let noise_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-alpha-noise-ubuf"),
            contents: bytemuck::bytes_of(&NoiseUniforms {
                params: [1080.0, 1080.0, 0.95, 0.0],
                xform_row0: [1.0, 0.0, 0.0, 0.0],
                xform_row1: [0.0, 1.0, 0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let noise_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-alpha-noise-bg"),
            layout: &noise_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: noise_uniform_buf.as_entire_binding(),
            }],
        });
        let noise_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx-alpha-noise-vbuf"),
            size: (MAX_NOISE_VERTICES * std::mem::size_of::<NoiseVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // 3. Center HUD dynamic texture (binds display_frame_buf for MOVE-only transform!)
        let (hud_texture, hud_view) =
            create_rgba_texture_with_mips(device, queue, 2, 2, &[0u8; 16], false);
        let hud_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-hud-bg"),
            layout: &sprite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: display_frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&hud_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&linear_sampler),
                },
            ],
        });

        // 4. Modern Firework Pipeline
        let firework_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-firework-wgsl"),
            source: wgpu::ShaderSource::Wgsl(FIREWORK_WGSL.into()),
        });
        let firework_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-firework-bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                tex2d_entry(1, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(2, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let firework_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-firework-pl"),
            bind_group_layouts: &[Some(&firework_bgl)],
            immediate_size: 0,
        });
        let firework_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-firework-pipeline"),
            layout: Some(&firework_pl),
            vertex: wgpu::VertexState {
                module: &firework_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &firework_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(premul_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        let firework_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-firework-ubuf"),
            contents: bytemuck::bytes_of(&FireworkUniforms {
                viewport: [1080.0, 1080.0, 0.95, 0.0],
                geom: [0.0, 0.0, 270.0, 0.0],
                fw_hole: [0.0; 4],
                balls: [0.0; 4],
                timing: [0.0; 4],
                misc: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let (firework_ball_tex, firework_ball_view, has_firework_ball) =
            if let Some(ball) = &atlas.firework_color_ball {
                let (t, v) =
                    create_rgba_texture_with_mips(device, queue, ball.width, ball.height, &ball.rgba, true);
                (t, v, true)
            } else {
                let (t, v) = create_rgba_texture_with_mips(device, queue, 1, 1, &[255, 255, 255, 255], false);
                (t, v, false)
            };
        let firework_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-firework-bg"),
            layout: &firework_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: firework_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&firework_ball_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&linear_sampler),
                },
            ],
        });

        // 4b. Standard Firework Pipelines
        let std_fw_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-std-fw-wgsl"),
            source: wgpu::ShaderSource::Wgsl(STD_FIREWORK_WGSL.into()),
        });
        let std_fw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-std-fw-bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                tex2d_entry(1, wgpu::ShaderStages::FRAGMENT),
                tex2d_entry(2, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(3, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let std_fw_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-std-fw-pl"),
            bind_group_layouts: &[Some(&std_fw_bgl)],
            immediate_size: 0,
        });
        let std_fw_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<StdFwParticleGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let make_std_fw_pipe = |label: &str, fs_entry: &str, blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&std_fw_pl),
                vertex: wgpu::VertexState {
                    module: &std_fw_shader,
                    entry_point: Some("vs_particle"),
                    buffers: &[Some(std_fw_vb_layout.clone())],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &std_fw_shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let std_fw_rainbow_pipeline =
            make_std_fw_pipe("mapperdx-std-fw-rainbow", "fs_rainbow", premul_blend);
        let std_fw_ring_pipeline = make_std_fw_pipe(
            "mapperdx-std-fw-ring",
            "fs_sprite",
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            },
        );
        let std_fw_screen_pipeline = make_std_fw_pipe(
            "mapperdx-std-fw-screen",
            "fs_sprite",
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrc,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            },
        );
        let std_fw_composite_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mapperdx-std-fw-composite"),
                layout: Some(&std_fw_pl),
                vertex: wgpu::VertexState {
                    module: &std_fw_shader,
                    entry_point: Some("vs_composite"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &std_fw_shader,
                    entry_point: Some("fs_composite"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend: Some(premul_blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: MSAA_SAMPLES,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview_mask: None,
                cache: None,
            });
        let std_fw_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-std-fw-ubuf"),
            contents: bytemuck::bytes_of(&StdFwUniforms {
                vp: [1080.0, 1080.0, 0.95, 0.0],
                center_clip: [0.0, 0.0, 270.0, 0.85],
                fade_mat: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let std_fw_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx-std-fw-instances"),
            size: (MAX_STD_FW_PARTICLES * std::mem::size_of::<StdFwParticleGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let upload_std_tex = |img: Option<&BackgroundImage>| {
            if let Some(b) = img {
                create_rgba_texture_with_mips(device, queue, b.width, b.height, &b.rgba, false)
            } else {
                create_rgba_texture_with_mips(device, queue, 1, 1, &[255, 255, 255, 255], false)
            }
        };
        let (std_fw_star_tex, std_fw_star_view) =
            upload_std_tex(atlas.standard_firework.as_ref().map(|t| &t.star));
        let (std_fw_rays_tex, std_fw_rays_view) =
            upload_std_tex(atlas.standard_firework.as_ref().map(|t| &t.rays));
        let (std_fw_ring_mask_tex, std_fw_ring_mask_view) =
            upload_std_tex(atlas.standard_firework.as_ref().map(|t| &t.ring_mask));
        let (std_fw_ring_color_tex, std_fw_ring_color_view) =
            upload_std_tex(atlas.standard_firework.as_ref().map(|t| &t.ring_color));
        let make_std_bg = |label: &str, v1: &wgpu::TextureView, v2: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &std_fw_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: std_fw_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(v1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(v2),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&post_sampler),
                    },
                ],
            })
        };
        let std_fw_star_bg =
            make_std_bg("mapperdx-std-fw-star-bg", &std_fw_star_view, &std_fw_ring_color_view);
        let std_fw_rays_bg =
            make_std_bg("mapperdx-std-fw-rays-bg", &std_fw_rays_view, &std_fw_ring_color_view);
        let std_fw_ring_bg = make_std_bg(
            "mapperdx-std-fw-ring-bg",
            &std_fw_ring_mask_view,
            &std_fw_ring_color_view,
        );

        // 5. Alpha SHATTER 3D Glass Optical Map Pipeline (RGBA16F + Depth32Float)
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-alpha-glass-wgsl"),
            source: wgpu::ShaderSource::Wgsl(ALPHA_GLASS_WGSL.into()),
        });
        let glass_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-alpha-glass-bgl"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let glass_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-alpha-glass-pl"),
            bind_group_layouts: &[Some(&glass_bgl)],
            immediate_size: 0,
        });
        let glass_vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlassVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 28,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 44,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 56,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        };
        let glass_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-alpha-glass-pipeline"),
            layout: Some(&glass_pl),
            vertex: wgpu::VertexState {
                module: &glass_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(glass_vbuf_layout)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &glass_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let glass_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-alpha-glass-ubuf"),
            contents: bytemuck::bytes_of(&GlassUniforms {
                pane: [0.0, 0.0, 1.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let glass_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-alpha-glass-bg"),
            layout: &glass_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: glass_uniform_buf.as_entire_binding(),
            }],
        });
        let glass_mesh = build_glass_mesh();
        let glass_vertex_count = glass_mesh.len() as u32;
        let glass_vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-alpha-glass-vbuf"),
            contents: bytemuck::cast_slice(&glass_mesh),
            usage: wgpu::BufferUsages::VERTEX,
        });

        // 6. Post-Processing Pipeline (29 Alpha Filters + 3-Slot Trail + GlassMap)
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx-post-wgsl"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL.into()),
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx-post-bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                tex2d_entry(1, wgpu::ShaderStages::FRAGMENT),
                tex2d_entry(2, wgpu::ShaderStages::FRAGMENT),
                tex2d_entry(3, wgpu::ShaderStages::FRAGMENT),
                tex2d_entry(4, wgpu::ShaderStages::FRAGMENT),
                tex2d_unfilterable_entry(5, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(6, wgpu::ShaderStages::FRAGMENT),
                non_filtering_sampler_entry(7, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx-post-pl"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx-post-pipeline"),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let post_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx-post-ubuf"),
            contents: bytemuck::bytes_of(&PostUniforms {
                frame: [1.0 / 1080.0, 1.0 / 1080.0, 0.0, 1.0],
                glow: [0.0; 4],
                grade: [0.0; 4],
                interference: [0.0; 4],
                lens: [0.0; 4],
                mosaic: [0.0; 4],
                glass: [0.0; 4],
                finish: [0.0, 1.0, 0.0, 0.0],
                tint: [0.0; 4],
                output_cfg: [if target_format.is_srgb() { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            target_format,
            atlas,
            stage_pipeline,
            outer_cover_pipeline,
            stage_bgl,
            stage_uniform_buf,
            outer_cover_uniform_buf,
            stage_bind_group,
            outer_cover_bind_group,
            bg_texture,
            bg_dims: [1.0, 1.0],
            bg_tex_size: (1, 1),
            has_bg: false,
            noise_pipeline,
            noise_uniform_buf,
            noise_bind_group,
            noise_vbuf,
            noise_capacity: MAX_NOISE_VERTICES,
            sprite_pipeline,
            overlay_sprite_pipeline,
            sprite_bgl,
            sprite_frame_buf,
            display_frame_buf,
            caption_frame_buf,
            atlas_sampler: linear_sampler,
            atlas_texture,
            atlas_bind_group,
            atlas_display_bind_group,
            instance_buf,
            instance_capacity: MAX_INSTANCES,
            chart_dir: None,
            custom_textures: HashMap::new(),
            caption_cache: HashMap::new(),
            caption_inst_buf,
            hud_texture,
            hud_bind_group,
            cached_hud_key: None,
            cached_hud_bmp: None,
            firework_pipeline,
            firework_bgl,
            firework_uniform_buf,
            firework_bind_group,
            firework_ball_tex,
            has_firework_ball,
            std_fw_bgl,
            std_fw_rainbow_pipeline,
            std_fw_ring_pipeline,
            std_fw_screen_pipeline,
            std_fw_composite_pipeline,
            std_fw_uniform_buf,
            std_fw_instance_buf,
            std_fw_star_bg,
            std_fw_rays_bg,
            std_fw_ring_bg,
            _std_fw_star_tex: std_fw_star_tex,
            _std_fw_rays_tex: std_fw_rays_tex,
            _std_fw_ring_mask_tex: std_fw_ring_mask_tex,
            _std_fw_ring_color_tex: std_fw_ring_color_tex,
            std_fw_layer_tex: None,
            std_fw_layer_view: None,
            std_fw_comp_bg: None,
            msaa_tex: None,
            msaa_view: None,
            resolve_tex: None,
            resolve_view: None,
            cached_size: (0, 0),
            glass_pipeline,
            glass_uniform_buf,
            glass_bind_group,
            glass_vertex_buf,
            glass_vertex_count,
            glass_tex: None,
            glass_view: None,
            glass_depth_tex: None,
            glass_depth_view: None,
            history_tex: None,
            history_rot: 0,
            trail_seeded: 0,
            trail_ticks: 0,
            last_filter_time: f64::NAN,
            post_pipeline,
            post_bgl,
            post_uniform_buf,
            post_sampler,
            nearest_sampler,
            post_bind_groups: None,
            packed_buf: Vec::with_capacity(MAX_INSTANCES),
            note_runs_buf: Vec::with_capacity(32),
            effect_runs_buf: Vec::with_capacity(32),
            std_fw_particles_buf: Vec::with_capacity(64),
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.target_format
    }

    pub fn skin_key(&self) -> &str {
        &self.atlas.skin_key
    }

    pub fn set_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: Arc<SkinAtlas>) {
        let (tex, view) =
            create_rgba_texture_with_mips(device, queue, atlas.width, atlas.height, &atlas.pixels, true);
        self.atlas_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-atlas-bg"),
            layout: &self.sprite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.sprite_frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
        self.atlas_display_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-atlas-display-bg"),
            layout: &self.sprite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.display_frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
        self.atlas_texture = tex;
        if let Some(ball) = &atlas.firework_color_ball {
            let (bt, bv) =
                create_rgba_texture_with_mips(device, queue, ball.width, ball.height, &ball.rgba, true);
            self.firework_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mapperdx-firework-bg"),
                layout: &self.firework_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.firework_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&bv),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                    },
                ],
            });
            self.firework_ball_tex = bt;
            self.has_firework_ball = true;
        }
        self.atlas = atlas;
    }

    pub fn set_background(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bg: Option<&BackgroundImage>,
    ) {
        // 同尺寸 PV 视频帧零分配热更新路径（直接写显存纹理，避免 60fps 反复建纹理与 BindGroup）
        if let Some(b) = bg {
            let bw = b.width.max(1);
            let bh = b.height.max(1);
            if self.has_bg && self.bg_tex_size == (bw, bh) {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.bg_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &b.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * bw),
                        rows_per_image: Some(bh),
                    },
                    wgpu::Extent3d {
                        width: bw,
                        height: bh,
                        depth_or_array_layers: 1,
                    },
                );
                return;
            }
        }

        let (tex, view, dims, tex_sz, has_bg) = if let Some(b) = bg {
            let bw = b.width.max(1);
            let bh = b.height.max(1);
            let (t, v) = create_rgba_texture_single_mip(device, queue, bw, bh, &b.rgba);
            (t, v, [bw as f32, bh as f32], (bw, bh), true)
        } else {
            let (t, v) = create_rgba_texture_single_mip(device, queue, 1, 1, &[0, 0, 0, 255]);
            (t, v, [1.0, 1.0], (1, 1), false)
        };
        self.stage_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-stage-bg"),
            layout: &self.stage_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.stage_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.post_sampler),
                },
            ],
        });
        self.bg_texture = tex;
        self.bg_dims = dims;
        self.bg_tex_size = tex_sz;
        self.has_bg = has_bg;
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.cached_size == (w, h) && self.msaa_view.is_some() {
            return;
        }
        let msaa_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx-scene-msaa"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let resolve_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx-scene-resolve"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let msaa_view = msaa_tex.create_view(&Default::default());
        let resolve_view = resolve_tex.create_view(&Default::default());

        // Alpha SHATTER 3D 玻璃折射图（RGBA16F + Depth32Float）
        let glass_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx-alpha-glass-tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let glass_view = glass_tex.create_view(&Default::default());
        let glass_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx-alpha-glass-depth"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let glass_depth_view = glass_depth_tex.create_view(&Default::default());

        // Alpha TRAIL 4 槽位历史帧环形缓冲 + 4 组预绑定 Post BindGroup（零每帧分配）
        let history_tex: [wgpu::Texture; 4] = std::array::from_fn(|i| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(match i {
                    0 => "mapperdx-trail-hist-0",
                    1 => "mapperdx-trail-hist-1",
                    2 => "mapperdx-trail-hist-2",
                    _ => "mapperdx-trail-hist-3",
                }),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let hist_views: [wgpu::TextureView; 4] =
            std::array::from_fn(|i| history_tex[i].create_view(&Default::default()));
        let post_bind_groups: [wgpu::BindGroup; 4] = std::array::from_fn(|rot| {
            let h1 = &hist_views[rot % 4];
            let h2 = &hist_views[(rot + 1) % 4];
            let h3 = &hist_views[(rot + 2) % 4];
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mapperdx-post-bg"),
                layout: &self.post_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.post_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&resolve_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(h1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(h2),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(h3),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&glass_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(&self.post_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::Sampler(&self.nearest_sampler),
                    },
                ],
            })
        });
        self.post_bind_groups = Some(post_bind_groups);
        self.history_tex = Some(history_tex);
        self.history_rot = 0;
        self.trail_seeded = 0;
        self.trail_ticks = 0;
        self.last_filter_time = f64::NAN;
        self.glass_tex = Some(glass_tex);
        self.glass_view = Some(glass_view);
        self.glass_depth_tex = Some(glass_depth_tex);
        self.glass_depth_view = Some(glass_depth_view);
        let std_fw_layer_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx-std-fw-layer"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let std_fw_layer_view = std_fw_layer_tex.create_view(&Default::default());
        self.std_fw_comp_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-std-fw-comp-bg"),
            layout: &self.std_fw_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.std_fw_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&std_fw_layer_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&std_fw_layer_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.post_sampler),
                },
            ],
        }));
        self.std_fw_layer_tex = Some(std_fw_layer_tex);
        self.std_fw_layer_view = Some(std_fw_layer_view);
        self.msaa_tex = Some(msaa_tex);
        self.msaa_view = Some(msaa_view);
        self.resolve_tex = Some(resolve_tex);
        self.resolve_view = Some(resolve_view);
        self.cached_size = (w, h);
    }

    pub fn set_chart_dir(&mut self, dir: Option<&Path>) {
        let next = dir.map(Path::to_path_buf);
        if self.chart_dir != next {
            self.chart_dir = next;
            self.custom_textures.clear();
        }
    }

    /// 清空已注册的自定义 Alpha 贴图缓存。
    pub fn clear_custom_images(&mut self) {
        self.custom_textures.clear();
    }

    /// 从内存字节注册自定义 Alpha 贴图（专供 Web / WASM 在无文件系统环境下支持 `<IMG*...>`）。
    pub fn register_custom_image_bytes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rel_path: &str,
        bytes: &[u8],
    ) -> bool {
        let Ok(img) = image::load_from_memory(bytes) else {
            return false;
        };
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        let aspect = w.max(1) as f32 / h.max(1) as f32;
        let mut raw = rgba.into_raw();
        for px in raw.as_chunks_mut::<4>().0 {
            let a = px[3] as f32 / 255.0;
            px[0] = (px[0] as f32 * a).round().clamp(0.0, 255.0) as u8;
            px[1] = (px[1] as f32 * a).round().clamp(0.0, 255.0) as u8;
            px[2] = (px[2] as f32 * a).round().clamp(0.0, 255.0) as u8;
        }
        let (tex, view) = create_rgba_texture_with_mips(device, queue, w, h, &raw, true);
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx-custom-img-bg"),
            layout: &self.sprite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.sprite_frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
        let key = rel_path.replace('\\', "/").trim_start_matches("./").to_owned();
        self.custom_textures.insert(key, Some((tex, bg, aspect)));
        true
    }

    fn ensure_custom_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        paths: &[String],
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (device, queue, paths);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if paths.is_empty() {
                return;
            }
            let Some(base_dir) = self.chart_dir.clone() else {
                return;
            };
            for rel in paths {
                if self.custom_textures.contains_key(rel) {
                    continue;
                }
                let full = base_dir.join(rel);
                let loaded = if full.is_file() {
                    image::open(&full).ok().map(|img| {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let aspect = w.max(1) as f32 / h.max(1) as f32;
                    let mut raw = rgba.into_raw();
                    for px in raw.as_chunks_mut::<4>().0 {
                        let a = px[3] as f32 / 255.0;
                        px[0] = (px[0] as f32 * a).round().clamp(0.0, 255.0) as u8;
                        px[1] = (px[1] as f32 * a).round().clamp(0.0, 255.0) as u8;
                        px[2] = (px[2] as f32 * a).round().clamp(0.0, 255.0) as u8;
                    }
                    let (tex, view) = create_rgba_texture_with_mips(device, queue, w, h, &raw, true);
                    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("mapperdx-custom-img-bg"),
                        layout: &self.sprite_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.sprite_frame_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                            },
                        ],
                    });
                    (tex, bg, aspect)
                })
            } else {
                None
            };
                self.custom_textures.insert(rel.clone(), loaded);
            }
        }
    }

    fn sync_center_hud(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &FrameScene,
        width: u32,
        height: u32,
    ) -> Option<SpriteInstanceGpu> {
        let play_short = ((width.min(height) as f32) * scene.layout_square_scale)
            .round()
            .max(16.0) as u32;
        let next_key = build_center_hud_key(scene.center_display_mode, &scene.hud, play_short);
        if next_key != self.cached_hud_key {
            self.cached_hud_key = next_key.clone();
            self.cached_hud_bmp = next_key.as_ref().and_then(rasterize_center_hud);
            if let Some(bmp) = &self.cached_hud_bmp {
                let (tex, view) = create_rgba_texture_with_mips(
                    device,
                    queue,
                    bmp.width,
                    bmp.height,
                    &bmp.rgba_premul,
                    false,
                );
                self.hud_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mapperdx-hud-bg"),
                    layout: &self.sprite_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.display_frame_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                        },
                    ],
                });
                self.hud_texture = tex;
            }
        }

        self.cached_hud_bmp.as_ref().map(|bmp| SpriteInstanceGpu {
            rect: [
                bmp.offset_logical_x,
                bmp.offset_logical_y,
                bmp.width_logical,
                bmp.height_logical,
            ],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            xform: [0.0, scene.center_display_opacity.clamp(0.0, 1.0), 0.0, 0.0],
            tint: [1.0, 1.0, 1.0, 1.0],
        })
    }

    fn convert_sprite(&self, d: &SpriteDraw, custom_images: &[String]) -> (SpriteInstanceGpu, Option<u32>) {
        if let Some(idx) = d.custom_image_idx
            && let Some(path) = custom_images.get(idx as usize)
            && let Some(Some((_, _, aspect))) = self.custom_textures.get(path)
        {
            let w = if d.width < 0.0 {
                let entry = self.atlas.entry(d.sprite);
                entry.source_width * (-d.width)
            } else {
                d.width
            };
            let h = if d.height <= 0.0 {
                w / aspect.max(0.05)
            } else {
                d.height
            };
            let eff_id = match d.effect {
                SpriteEffect::None => 0.0,
                SpriteEffect::HoldShine => 1.0,
                SpriteEffect::BreakAnimate => 2.0,
                SpriteEffect::MineGray => 3.0,
                SpriteEffect::NoteColorTint => 4.0,
                SpriteEffect::ExOverlay => 5.0,
                SpriteEffect::ArcClip => 6.0,
            };
            return (
                SpriteInstanceGpu {
                    rect: [d.cx, d.cy, w, h],
                    uv_rect: d.sub_uv,
                    xform: [d.rot_deg.to_radians(), d.opacity, eff_id, d.extra],
                    tint: [d.tint[0], d.tint[1], d.tint[2], 1.0],
                },
                Some(idx),
            );
        }

        let entry = self.atlas.entry(d.sprite);
        let u0 = entry.u0 + (entry.u1 - entry.u0) * d.sub_uv[0];
        let v0 = entry.v0 + (entry.v1 - entry.v0) * d.sub_uv[1];
        let u1 = entry.u0 + (entry.u1 - entry.u0) * d.sub_uv[2];
        let v1 = entry.v0 + (entry.v1 - entry.v0) * d.sub_uv[3];

        let (w, h) = if d.width < 0.0 {
            let s = -d.width;
            (entry.source_width * s, entry.source_height * s)
        } else if d.height <= 0.0 {
            (d.width, d.width / entry.aspect().max(0.05))
        } else {
            (d.width, d.height)
        };

        let eff_id = match d.effect {
            SpriteEffect::None => 0.0,
            SpriteEffect::HoldShine => 1.0,
            SpriteEffect::BreakAnimate => 2.0,
            SpriteEffect::MineGray => 3.0,
            SpriteEffect::NoteColorTint => 4.0,
            SpriteEffect::ExOverlay => 5.0,
            SpriteEffect::ArcClip => 6.0,
        };

        (
            SpriteInstanceGpu {
                rect: [d.cx, d.cy, w, h],
                uv_rect: [u0, v0, u1, v1],
                xform: [d.rot_deg.to_radians(), d.opacity, eff_id, d.extra],
                tint: [d.tint[0], d.tint[1], d.tint[2], 1.0],
            },
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        scene: &FrameScene,
    ) {
        let w = width.max(1);
        let h = height.max(1);
        self.ensure_targets(device, w, h);

        // 更新各 Pass Uniform
        let (outer_dark, inner_dark) = if self.has_bg {
            (
                (1.0 - scene.bg_brightness_outer).clamp(0.0, 1.0),
                (1.0 - scene.bg_brightness_inner).clamp(0.0, 1.0),
            )
        } else {
            // 无可见媒体时内圆为不透明纯黑圆盘，与舞台底色干净区分
            (0.0, 1.0)
        };
        let defer_outer = scene.defer_outer_cover && outer_dark > 1e-5;
        queue.write_buffer(
            &self.stage_uniform_buf,
            0,
            bytemuck::bytes_of(&StageUniforms {
                viewport: [
                    w as f32,
                    h as f32,
                    scene.layout_square_scale,
                    if self.has_bg { 1.0 } else { 0.0 },
                ],
                media_dim: [self.bg_dims[0], self.bg_dims[1], outer_dark, inner_dark],
                base_color: [
                    24.0 / 255.0,
                    24.0 / 255.0,
                    27.0 / 255.0,
                    if defer_outer { 1.0 } else { 0.0 },
                ],
            }),
        );
        if defer_outer {
            queue.write_buffer(
                &self.outer_cover_uniform_buf,
                0,
                bytemuck::bytes_of(&StageUniforms {
                    viewport: [w as f32, h as f32, scene.layout_square_scale, 0.0],
                    media_dim: [1.0, 1.0, outer_dark, 0.0],
                    base_color: [0.0, 0.0, 0.0, 2.0],
                }),
            );
        }

        let (notes_r0, notes_r1, disp_r0, disp_r1) =
            chart_transforms(&scene.alpha_filter, w as f32, h as f32, scene.layout_square_scale);

        queue.write_buffer(
            &self.sprite_frame_buf,
            0,
            bytemuck::bytes_of(&SpriteFrameUniforms {
                params: [w as f32, h as f32, scene.layout_square_scale, scene.anim_wave],
                xform_row0: notes_r0,
                xform_row1: notes_r1,
            }),
        );
        queue.write_buffer(
            &self.display_frame_buf,
            0,
            bytemuck::bytes_of(&SpriteFrameUniforms {
                params: [w as f32, h as f32, scene.layout_square_scale, scene.anim_wave],
                xform_row0: disp_r0,
                xform_row1: disp_r1,
            }),
        );
        let srgb_flag = if self.target_format.is_srgb() { 1.0 } else { 0.0 };
        queue.write_buffer(
            &self.caption_frame_buf,
            0,
            bytemuck::bytes_of(&SpriteFrameUniforms {
                params: [w as f32, h as f32, scene.layout_square_scale, scene.anim_wave],
                xform_row0: [1.0, 0.0, 0.0, srgb_flag],
                xform_row1: [0.0, 1.0, 0.0, 0.0],
            }),
        );

        // 上传 Alpha 33 区 Voronoi 噪域网格顶点
        let noise_vert_count = scene.noise.vertices.len();
        if noise_vert_count > 0 {
            queue.write_buffer(
                &self.noise_uniform_buf,
                0,
                bytemuck::bytes_of(&NoiseUniforms {
                    params: [
                        w as f32,
                        h as f32,
                        scene.layout_square_scale,
                        scene.time_sec as f32,
                    ],
                    xform_row0: notes_r0,
                    xform_row1: notes_r1,
                }),
            );
            if noise_vert_count > self.noise_capacity {
                let new_cap = (noise_vert_count * 2).max(MAX_NOISE_VERTICES);
                self.noise_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("mapperdx-alpha-noise-vbuf-grown"),
                    size: (new_cap * std::mem::size_of::<NoiseVertex>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.noise_capacity = new_cap;
            }
            queue.write_buffer(
                &self.noise_vbuf,
                0,
                bytemuck::cast_slice(&scene.noise.vertices),
            );
        }

        // 懒加载本帧引用的自定义贴图 (~[xxx.png])
        self.ensure_custom_textures(device, queue, &scene.custom_images);

        if let Some(fw) = &scene.firework {
            write_firework_uniforms(
                queue,
                &self.firework_uniform_buf,
                w,
                h,
                scene.layout_square_scale,
                fw,
                self.has_firework_ball,
            );
        }

        // 同步中央 HUD 纹理（仅变化时重绘）
        let hud_inst = self.sync_center_hud(device, queue, scene, w, h);

        // 将所有实例（hud + backdrop + main sprites）打包进单个连续缓冲区
        let hud_len = usize::from(hud_inst.is_some());
        let backdrop_len = scene.backdrop_sprites.len();
        let main_len = scene.sprites.len();
        let total_inst = hud_len + backdrop_len + main_len;

        if total_inst > self.instance_capacity {
            let new_cap = (total_inst * 2).max(MAX_INSTANCES);
            self.instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mapperdx-sprite-instances-grown"),
                size: (new_cap * std::mem::size_of::<SpriteInstanceGpu>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
        }

        let mut packed = std::mem::take(&mut self.packed_buf);
        packed.clear();
        if packed.capacity() < total_inst {
            packed.reserve(total_inst - packed.capacity());
        }
        if let Some(hi) = hud_inst {
            packed.push(hi);
        }
        for d in &scene.backdrop_sprites {
            packed.push(self.convert_sprite(d, &scene.custom_images).0);
        }
        // 将主盘面精灵按纹理（内置图集 / 自定义图）连续分批；
        // 在 `judge_effect_start` 处切分，确保 Alpha 延迟外圈遮罩位于音符之上、判定特效之下
        let split_at = scene.judge_effect_start.min(scene.sprites.len());
        let mut note_runs = std::mem::take(&mut self.note_runs_buf);
        let mut effect_runs = std::mem::take(&mut self.effect_runs_buf);
        note_runs.clear();
        effect_runs.clear();
        let main_base = packed.len() as u32;
        for (i, d) in scene.sprites.iter().enumerate() {
            let (gpu_inst, custom_idx) = self.convert_sprite(d, &scene.custom_images);
            packed.push(gpu_inst);
            let slot = main_base + i as u32;
            let runs = if i < split_at {
                &mut note_runs
            } else {
                &mut effect_runs
            };
            if let Some(last) = runs.last_mut()
                && last.0 == custom_idx
            {
                last.2 = slot + 1;
            } else {
                runs.push((custom_idx, slot, slot + 1));
            }
        }
        if !packed.is_empty() {
            queue.write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&packed));
        }
        self.packed_buf = packed;

        // 更新 Alpha 29 滤镜后处理 Uniform
        let f = &scene.alpha_filter;
        let rgb = f.tint_color;
        queue.write_buffer(
            &self.post_uniform_buf,
            0,
            bytemuck::bytes_of(&PostUniforms {
                frame: [1.0 / w as f32, 1.0 / h as f32, f.second as f32, f.zoom],
                glow: [f.blur, f.neon, f.trail, f.bloom],
                grade: [f.brightness, f.saturation, f.contrast, f.rainbow],
                interference: [f.glitch, f.tv_noise, f.shake[0], f.shake[1]],
                lens: [f.lens_distort, f.ripple, f.ripple_phase, f.radial_blur],
                mosaic: [f.split, f.pixelate, f.kaleidoscope, f.kaleidoscope_angle],
                glass: [f.shatter, f.shatter_phase, f.invert, f.posterize],
                finish: [
                    f.vignette,
                    if f.gradient { 1.0 } else { 0.0 },
                    f.hue,
                    f.flash,
                ],
                tint: [
                    ((rgb >> 16) & 0xFF) as f32 / 255.0,
                    ((rgb >> 8) & 0xFF) as f32 / 255.0,
                    (rgb & 0xFF) as f32 / 255.0,
                    f.tint_amount,
                ],
                output_cfg: [
                    if self.target_format.is_srgb() { 1.0 } else { 0.0 },
                    if f.composite { 1.0 } else { 0.0 },
                    0.0,
                    0.0,
                ],
            }),
        );
        if f.shatter > 0.0001 {
            queue.write_buffer(
                &self.glass_uniform_buf,
                0,
                bytemuck::bytes_of(&GlassUniforms {
                    pane: [f.shatter, f.shatter_phase, w as f32 / h as f32, 0.0],
                }),
            );
        }

        // 若启用官机 Standard 烟花，先在离屏层依次渲染 Rainbow -> Ring(Additive) -> Star(Screen) -> Rays(Screen)
        let has_std_fw = if let Some(sfw) = &scene.standard_firework {
            queue.write_buffer(
                &self.std_fw_uniform_buf,
                0,
                bytemuck::bytes_of(&StdFwUniforms {
                    vp: [w as f32, h as f32, scene.layout_square_scale, sfw.anim_time],
                    center_clip: [sfw.center_x, sfw.center_y, sfw.clip_radius, sfw.brightness],
                    fade_mat: [sfw.burst_fade_start, sfw.burst_fade_end, 0.0, 0.0],
                }),
            );
            let mut particles = std::mem::take(&mut self.std_fw_particles_buf);
            particles.clear();
            let mut ranges = [(0u32, 0u32); 4];
            let order = [
                StandardFireworkMaterial::Rainbow,
                StandardFireworkMaterial::Ring,
                StandardFireworkMaterial::Star,
                StandardFireworkMaterial::Rays,
            ];
            for (bi, mat) in order.iter().enumerate() {
                let start = particles.len() as u32;
                for sp in &sfw.sprites {
                    if sp.material != *mat || particles.len() >= MAX_STD_FW_PARTICLES {
                        continue;
                    }
                    particles.push(StdFwParticleGpu {
                        geom: [
                            sfw.center_x + sp.offset_x,
                            sfw.center_y + sp.offset_y,
                            sp.diameter,
                            sp.rotation_rad,
                        ],
                        tint: sp.color,
                        extra: [sp.exposure, (*mat as u8) as f32, 0.0, 0.0],
                    });
                }
                ranges[bi] = (start, particles.len() as u32);
            }
            let drawn = !particles.is_empty();
            if drawn {
                queue.write_buffer(&self.std_fw_instance_buf, 0, bytemuck::cast_slice(&particles));
                if let Some(layer_view) = &self.std_fw_layer_view {
                    let mut fw_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("mapperdx-std-fw-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: layer_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    fw_pass.set_vertex_buffer(0, self.std_fw_instance_buf.slice(..));
                    // 0: Rainbow
                    if ranges[0].1 > ranges[0].0 {
                        fw_pass.set_pipeline(&self.std_fw_rainbow_pipeline);
                        fw_pass.set_bind_group(0, &self.std_fw_star_bg, &[]);
                        fw_pass.draw(0..6, ranges[0].0..ranges[0].1);
                    }
                    // 1: Ring (Additive)
                    if ranges[1].1 > ranges[1].0 {
                        fw_pass.set_pipeline(&self.std_fw_ring_pipeline);
                        fw_pass.set_bind_group(0, &self.std_fw_ring_bg, &[]);
                        fw_pass.draw(0..6, ranges[1].0..ranges[1].1);
                    }
                    // 2: Star (Screen)
                    if ranges[2].1 > ranges[2].0 {
                        fw_pass.set_pipeline(&self.std_fw_screen_pipeline);
                        fw_pass.set_bind_group(0, &self.std_fw_star_bg, &[]);
                        fw_pass.draw(0..6, ranges[2].0..ranges[2].1);
                    }
                    // 3: Rays (Screen)
                    if ranges[3].1 > ranges[3].0 {
                        fw_pass.set_pipeline(&self.std_fw_screen_pipeline);
                        fw_pass.set_bind_group(0, &self.std_fw_rays_bg, &[]);
                        fw_pass.draw(0..6, ranges[3].0..ranges[3].1);
                    }
                }
            }
            self.std_fw_particles_buf = particles;
            drawn
        } else {
            false
        };

        // ====================================================================
        // Pass 1: 单次 4× MSAA RenderPass 按 22 层顺序绘制
        // ====================================================================
        let msaa_view = self.msaa_view.as_ref().unwrap();
        let resolve_view = self.resolve_view.as_ref().unwrap();
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mapperdx-scene-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa_view,
                    depth_slice: None,
                    resolve_target: Some(resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // 1a. Layer 0: Stage Background + Anti-Aliased Dim Mask
            rpass.set_pipeline(&self.stage_pipeline);
            rpass.set_bind_group(0, &self.stage_bind_group, &[]);
            rpass.draw(0..3, 0..1);

            // 1b. Layer 1: Alpha 33-Sensor Voronoi Noise (warning + active glitch cells)
            if noise_vert_count > 0 {
                rpass.set_pipeline(&self.noise_pipeline);
                rpass.set_bind_group(0, &self.noise_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.noise_vbuf.slice(..));
                rpass.draw(0..noise_vert_count as u32, 0..1);
            }

            // 1c. Layer 2: 中央 HUD（仅跟随 MOVE 平移，在花火与外圈之下）
            if hud_len > 0 {
                rpass.set_pipeline(&self.sprite_pipeline);
                rpass.set_bind_group(0, &self.hud_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.instance_buf.slice(..));
                rpass.draw(0..6, 0..1);
            }

            // 1d. Layer 4: Standard / Modern Firework（在 outline.png 之下）
            if has_std_fw && let Some(comp_bg) = &self.std_fw_comp_bg {
                rpass.set_pipeline(&self.std_fw_composite_pipeline);
                rpass.set_bind_group(0, comp_bg, &[]);
                rpass.draw(0..3, 0..1);
            } else if scene.firework.is_some() {
                rpass.set_pipeline(&self.firework_pipeline);
                rpass.set_bind_group(0, &self.firework_bind_group, &[]);
                rpass.draw(0..6, 0..1);
            }

            // 1e-backdrop. Layer 5: 判定圈底图（仅跟随 MOVE 平移，不随 ROTATE/FLIP 旋转翻转）
            if backdrop_len > 0 {
                let start = hud_len as u32;
                rpass.set_pipeline(&self.sprite_pipeline);
                rpass.set_bind_group(0, &self.atlas_display_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.instance_buf.slice(..));
                rpass.draw(0..6, start..start + backdrop_len as u32);
            }

            // 1e-notes. Layer 6..16: 主盘面音符与轨道（完整 MOVE + ROTATE + FLIP，按纹理连续分批）
            if !note_runs.is_empty() || !effect_runs.is_empty() {
                rpass.set_pipeline(&self.sprite_pipeline);
                rpass.set_vertex_buffer(0, self.instance_buf.slice(..));
                for (custom_idx, start, end) in &note_runs {
                    let bg = custom_idx
                        .and_then(|i| scene.custom_images.get(i as usize))
                        .and_then(|p| self.custom_textures.get(p))
                        .and_then(|opt| opt.as_ref().map(|(_, bg, _)| bg))
                        .unwrap_or(&self.atlas_bind_group);
                    rpass.set_bind_group(0, bg, &[]);
                    rpass.draw(0..6, *start..*end);
                }
            }

            // 1f. Alpha 延迟外圈压暗遮罩（位于音符之上、按键判定特效之下，不遮蔽 Tap/Break/Hold 爆发特效）
            if defer_outer {
                rpass.set_pipeline(&self.outer_cover_pipeline);
                rpass.set_bind_group(0, &self.outer_cover_bind_group, &[]);
                rpass.draw(0..3, 0..1);
            }

            // 1g. Layer 17..18: 按键判定爆发特效与判定文字（永远置于外圈遮罩之上，清晰无遮蔽）
            if !effect_runs.is_empty() {
                rpass.set_pipeline(&self.sprite_pipeline);
                rpass.set_vertex_buffer(0, self.instance_buf.slice(..));
                for (custom_idx, start, end) in &effect_runs {
                    let bg = custom_idx
                        .and_then(|i| scene.custom_images.get(i as usize))
                        .and_then(|p| self.custom_textures.get(p))
                        .and_then(|opt| opt.as_ref().map(|(_, bg, _)| bg))
                        .unwrap_or(&self.atlas_bind_group);
                    rpass.set_bind_group(0, bg, &[]);
                    rpass.draw(0..6, *start..*end);
                }
            }
        }
        self.note_runs_buf = note_runs;
        self.effect_runs_buf = effect_runs;

        // ====================================================================
        // Pass 1.5a: Alpha SHATTER 3D 碎玻璃折射贴图（仅 shatter > 0.0001 时执行）
        // ====================================================================
        if f.shatter > 0.0001
            && let (Some(gview), Some(gdview)) = (&self.glass_view, &self.glass_depth_view)
        {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mapperdx-alpha-glass-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: gview,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: gdview,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpass.set_pipeline(&self.glass_pipeline);
            gpass.set_bind_group(0, &self.glass_bind_group, &[]);
            gpass.set_vertex_buffer(0, self.glass_vertex_buf.slice(..));
            gpass.draw(0..self.glass_vertex_count, 0..1);
        }

        // ====================================================================
        // Pass 1.5b: Alpha TRAIL 4 槽位历史帧预热与 5-tick 环形轮换
        // （5-tick 环形轮换与预热采样）
        // ====================================================================
        let copy_extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let mut rotate_after_post = false;
        let active_rot = self.history_rot;
        if let (Some(src_tex), Some(hist)) = (&self.resolve_tex, &self.history_tex)
            && f.second != self.last_filter_time
        {
            if !self.last_filter_time.is_finite()
                || f.second < self.last_filter_time
                || f.second - self.last_filter_time > 0.25
            {
                self.trail_seeded = 0;
                self.trail_ticks = 0;
            }
            if f.trail <= 0.001 {
                self.trail_ticks = 0;
                if !f.seed_trail {
                    self.trail_seeded = 0;
                } else if self.trail_seeded < 3 {
                    let slot = (self.history_rot + self.trail_seeded as usize) % 4;
                    encoder.copy_texture_to_texture(
                        src_tex.as_image_copy(),
                        hist[slot].as_image_copy(),
                        copy_extent,
                    );
                    self.trail_seeded += 1;
                }
            } else {
                while self.trail_seeded < 3 {
                    let slot = (self.history_rot + self.trail_seeded as usize) % 4;
                    encoder.copy_texture_to_texture(
                        src_tex.as_image_copy(),
                        hist[slot].as_image_copy(),
                        copy_extent,
                    );
                    self.trail_seeded += 1;
                }
                self.trail_ticks += 1;
                if self.trail_ticks >= 5 {
                    // 本帧 Post 仍采样 history_rot + 0..3，复制进空闲槽位 +3 后轮转供下一帧使用
                    let spare = (self.history_rot + 3) % 4;
                    encoder.copy_texture_to_texture(
                        src_tex.as_image_copy(),
                        hist[spare].as_image_copy(),
                        copy_extent,
                    );
                    self.trail_ticks = 0;
                    rotate_after_post = true;
                }
            }
            self.last_filter_time = f.second;
        }

        // ====================================================================
        // Pass 2: Alpha Post-Processing & Target Color Space Output
        // ====================================================================
        if let Some(post_bgs) = &self.post_bind_groups {
            let post_bg = &post_bgs[active_rot % 4];
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mapperdx-post-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.post_pipeline);
            rpass.set_bind_group(0, post_bg, &[]);
            rpass.draw(0..3, 0..1);
        }
        if rotate_after_post {
            self.history_rot = (self.history_rot + 3) % 4;
        }

        // ====================================================================
        // Pass 3: Alpha <TEXT*(...)> 顶层字幕叠加（位于后处理之上，保持清晰锐利）
        // ====================================================================
        if !scene.captions.is_empty() {
            if self.caption_cache.len() > 64 {
                self.caption_cache.clear();
            }
            let play_side = (w.min(h) as f32 * scene.layout_square_scale).max(1.0);
            let px_to_logical = 540.0 / play_side;
            let mut caption_draws: Vec<(CaptionCacheKey, SpriteInstanceGpu)> =
                Vec::with_capacity(scene.captions.len().min(64));

            for cap in scene.captions.iter().take(64) {
                let Some((key, bmp)) = rasterize_caption(cap, w, h) else {
                    continue;
                };
                if !self.caption_cache.contains_key(&key) {
                    let (tex, view) = create_rgba_texture_with_mips(
                        device,
                        queue,
                        bmp.width,
                        bmp.height,
                        &bmp.rgba_premul,
                        false,
                    );
                    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("mapperdx-caption-bg"),
                        layout: &self.sprite_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.caption_frame_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                            },
                        ],
                    });
                    self.caption_cache
                        .insert(key.clone(), (tex, bg, bmp.width, bmp.height));
                }
                let Some(&(_, _, bw, bh)) = self.caption_cache.get(&key) else {
                    continue;
                };
                let anchor_px_x = if cap.centered {
                    (cap.x + 0.5) * w as f32
                } else {
                    cap.x * w as f32 + bw as f32 * 0.5
                };
                let anchor_px_y = if cap.centered {
                    (cap.y + 0.5) * h as f32
                } else {
                    cap.y * h as f32 + bh as f32 * 0.5
                };
                let cx = (anchor_px_x - w as f32 * 0.5) * px_to_logical;
                let cy = (anchor_px_y - h as f32 * 0.5) * px_to_logical;
                let lw = bw as f32 * px_to_logical;
                let lh = bh as f32 * px_to_logical;
                caption_draws.push((
                    key,
                    SpriteInstanceGpu {
                        rect: [cx, cy, lw, lh],
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                        xform: [0.0, cap.opacity.clamp(0.0, 1.0), 0.0, 0.0],
                        tint: [1.0, 1.0, 1.0, 1.0],
                    },
                ));
            }

            if !caption_draws.is_empty() {
                let insts: Vec<SpriteInstanceGpu> = caption_draws.iter().map(|(_, i)| *i).collect();
                queue.write_buffer(&self.caption_inst_buf, 0, bytemuck::cast_slice(&insts));
                let mut cpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mapperdx-caption-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                cpass.set_pipeline(&self.overlay_sprite_pipeline);
                cpass.set_vertex_buffer(0, self.caption_inst_buf.slice(..));
                for (idx, (key, _)) in caption_draws.iter().enumerate() {
                    if let Some((_, bg, _, _)) = self.caption_cache.get(key) {
                        cpass.set_bind_group(0, bg, &[]);
                        cpass.draw(0..6, idx as u32..idx as u32 + 1);
                    }
                }
            }
        }
    }
}

/// 根据 Alpha `MOVE` / `ROTATE` / `FLIP` 参数生成 540 逻辑空间下的双平面 2×3 仿射矩阵：
/// - `notes`: `Mirror(mirror_angle) * Translate(dx, dy) * Rotate(-rotation)`
/// - `display`: 仅 `Translate(dx, dy)`（供中央 HUD 与判定圈使用）
fn chart_transforms(
    frame: &AlphaFilterFrame,
    vp_w: f32,
    vp_h: f32,
    layout_scale: f32,
) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4]) {
    let play_side = (vp_w.min(vp_h) * layout_scale).max(1.0);
    let px_to_log = 540.0 / play_side;
    let zoom = frame.zoom.max(1e-4);
    let dx = (vp_w * frame.movement[0] / zoom) * px_to_log;
    let dy = (-vp_h * frame.movement[1] / zoom) * px_to_log;

    let display_r0 = [1.0, 0.0, dx, 0.0];
    let display_r1 = [0.0, 1.0, dy, 0.0];

    let rot = (-frame.rotation).to_radians();
    let (rs, rc) = rot.sin_cos();
    // 先旋转 -rotation 再平移 (dx, dy)
    let mut a = rc;
    let mut b = -rs;
    let mut tx = dx;
    let mut c = rs;
    let mut d = rc;
    let mut ty = dy;

    if frame.mirrored {
        // 先 scale(1, -1) 再 rotate(-2 * mirror_angle)
        let ma = (-2.0 * frame.mirror_angle).to_radians();
        let (ms, mc) = ma.sin_cos();
        let na = mc * a + ms * c;
        let nb = mc * b + ms * d;
        let ntx = mc * tx + ms * ty;
        let nc = ms * a - mc * c;
        let nd = ms * b - mc * d;
        let nty = ms * tx - mc * ty;
        a = na;
        b = nb;
        tx = ntx;
        c = nc;
        d = nd;
        ty = nty;
    }

    ([a, b, tx, 0.0], [c, d, ty, 0.0], display_r0, display_r1)
}

fn write_firework_uniforms(
    queue: &wgpu::Queue,
    buf: &wgpu::Buffer,
    w: u32,
    h: u32,
    layout_scale: f32,
    fw: &ModernFireworkState,
    has_ball: bool,
) {
    queue.write_buffer(
        buf,
        0,
        bytemuck::bytes_of(&FireworkUniforms {
            viewport: [w as f32, h as f32, layout_scale, 0.0],
            geom: [fw.center_x, fw.center_y, fw.clip_radius, fw.outer_radius],
            fw_hole: [
                fw.firework_alpha,
                fw.firework_rot_deg,
                fw.hole_radius,
                fw.hole_mask_radius,
            ],
            balls: [
                fw.small_ball_radius,
                fw.small_ball_alpha,
                fw.big_ball_radius,
                fw.big_ball_alpha,
            ],
            timing: [fw.halo_radius, fw.anim_time, fw.palette_time, fw.brightness],
            misc: [fw.trigger_seed, if has_ball { 1.0 } else { 0.0 }, 0.0, 0.0],
        }),
    );
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn tex2d_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn tex2d_unfilterable_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn non_filtering_sampler_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
        count: None,
    }
}

fn create_rgba_texture_single_mip(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> (wgpu::Texture, wgpu::TextureView) {
    create_rgba_texture_with_mips(device, queue, width, height, rgba, false)
}

/// 创建 RGBA8Unorm 纹理并按需在 CPU 生成 Premultiplied Box-Filter Mipmap 链。
fn create_rgba_texture_with_mips(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba: &[u8],
    generate_mips: bool,
) -> (wgpu::Texture, wgpu::TextureView) {
    let w = width.max(1);
    let h = height.max(1);
    let mip_count = if generate_mips {
        ((w.max(h) as f32).log2().floor() as u32 + 1).min(7)
    } else {
        1
    };

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mapperdx-rgba-tex"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );

    if mip_count > 1 {
        let mut prev_w = w as usize;
        let mut prev_h = h as usize;
        let mut prev = rgba.to_vec();
        let downsample_rows =
            |prev_ref: &[u8], pw: usize, ph: usize, nw: usize, y_start: usize, out_chunk: &mut [u8]| {
                let chunk_rows = out_chunk.len() / (nw * 4);
                let pw_bytes = pw * 4;
                for ly in 0..chunk_rows {
                    let y = y_start + ly;
                    let sy0 = (y * 2).min(ph - 1);
                    let sy1 = (y * 2 + 1).min(ph - 1);
                    let row0 = &prev_ref[sy0 * pw_bytes..(sy0 + 1) * pw_bytes];
                    let row1 = &prev_ref[sy1 * pw_bytes..(sy1 + 1) * pw_bytes];
                    let dst_row = &mut out_chunk[ly * nw * 4..(ly + 1) * nw * 4];
                    for x in 0..nw {
                        let sx0 = (x * 2).min(pw - 1) * 4;
                        let sx1 = (x * 2 + 1).min(pw - 1) * 4;
                        let d = x * 4;
                        for c in 0..4 {
                            let sum = row0[sx0 + c] as u32
                                + row0[sx1 + c] as u32
                                + row1[sx0 + c] as u32
                                + row1[sx1 + c] as u32;
                            dst_row[d + c] = ((sum + 2) >> 2) as u8;
                        }
                    }
                }
            };
        #[cfg(not(target_arch = "wasm32"))]
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);
        for level in 1..mip_count {
            let nw = (prev_w / 2).max(1);
            let nh = (prev_h / 2).max(1);
            let mut next = vec![0u8; nw * nh * 4];
            let prev_ref = prev.as_slice();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let rows_per_chunk = nh.div_ceil(threads).max(1);
                std::thread::scope(|scope| {
                    for (ci, out_chunk) in next.chunks_mut(rows_per_chunk * nw * 4).enumerate() {
                        let y_start = ci * rows_per_chunk;
                        scope.spawn(move || {
                            downsample_rows(prev_ref, prev_w, prev_h, nw, y_start, out_chunk);
                        });
                    }
                });
            }
            #[cfg(target_arch = "wasm32")]
            {
                downsample_rows(prev_ref, prev_w, prev_h, nw, 0, &mut next);
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &next,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * nw as u32),
                    rows_per_image: Some(nh as u32),
                },
                wgpu::Extent3d {
                    width: nw as u32,
                    height: nh as u32,
                    depth_or_array_layers: 1,
                },
            );
            prev = next;
            prev_w = nw;
            prev_h = nh;
        }
    }

    let view = tex.create_view(&Default::default());
    (tex, view)
}

#[cfg(not(target_arch = "wasm32"))]
const OFFSCREEN_READBACK_SLOTS: usize = 3;

/// 无头 GPU 离屏渲染目标（专供 `mapperdx-export` 离线高帧率视频导出使用，支持 3 槽位异步环形回读与零磁盘落地）。
#[cfg(not(target_arch = "wasm32"))]
pub struct OffscreenGpuTarget {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: WgpuChartRenderer,
    pub width: u32,
    pub height: u32,
    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    readback_bufs: [wgpu::Buffer; OFFSCREEN_READBACK_SLOTS],
    next_slot: usize,
    in_flight: std::collections::VecDeque<(
        usize,
        std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    )>,
    padded_bytes_per_row: u32,
}

#[cfg(not(target_arch = "wasm32"))]
impl OffscreenGpuTarget {
    /// 便捷构造方法：自动加载指定皮肤预设与可选覆盖目录并初始化无头 GPU 目标。
    pub fn try_new(
        width: u32,
        height: u32,
        preset: SkinPreset,
        custom_dir: Option<&std::path::Path>,
    ) -> Option<Self> {
        let atlas = SkinAtlas::load_cached(preset, custom_dir);
        Self::new(width, height, atlas)
    }

    pub fn new(width: u32, height: u32, atlas: Arc<SkinAtlas>) -> Option<Self> {
        let w = width.max(16);
        let h = height.max(16);
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = WgpuChartRenderer::new(&device, &queue, format, atlas);
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx-offscreen-color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());

        let unpadded = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded.div_ceil(align) * align;
        let buf_size = (padded_bytes_per_row * h) as u64;
        let readback_bufs = std::array::from_fn(|i| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(match i {
                    0 => "mapperdx-offscreen-readback-0",
                    1 => "mapperdx-offscreen-readback-1",
                    _ => "mapperdx-offscreen-readback-2",
                }),
                size: buf_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });

        Some(Self {
            device,
            queue,
            renderer,
            width: w,
            height: h,
            color_tex,
            color_view,
            readback_bufs,
            next_slot: 0,
            in_flight: std::collections::VecDeque::with_capacity(OFFSCREEN_READBACK_SLOTS),
            padded_bytes_per_row,
        })
    }

    pub fn set_background(&mut self, bg: Option<&BackgroundImage>) {
        self.renderer.set_background(&self.device, &self.queue, bg);
    }

    pub fn set_chart_dir(&mut self, dir: Option<&Path>) {
        self.renderer.set_chart_dir(dir);
    }

    /// 异步流水线深度（默认 3 槽）。
    #[inline]
    pub fn pipeline_depth(&self) -> usize {
        OFFSCREEN_READBACK_SLOTS
    }

    /// 当前正在 GPU 渲染/回读中的在途帧数。
    #[inline]
    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    /// 提交一帧至 GPU 渲染并异步发起 staging 回读（非阻塞；调用方需确保 `in_flight_count() < pipeline_depth()`）。
    pub fn submit_frame(&mut self, scene: &FrameScene) {
        let slot = self.next_slot;
        self.next_slot = (self.next_slot + 1) % OFFSCREEN_READBACK_SLOTS;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mapperdx-offscreen-enc"),
            });
        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.color_view,
            self.width,
            self.height,
            scene,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback_bufs[slot],
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = self.readback_bufs[slot].slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.in_flight.push_back((slot, rx));
    }

    /// 取出最早提交的一帧 RGBA 像素（若 GPU 尚未写完则阻塞等待该帧并立即释放槽位）。
    pub fn pop_ready_frame(&mut self, dst: &mut Vec<u8>) -> bool {
        let Some((slot, rx)) = self.in_flight.pop_front() else {
            return false;
        };
        if rx.try_recv().is_err() {
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let _ = rx.recv();
        }
        let buf = &self.readback_bufs[slot];
        let slice = buf.slice(..);
        let Ok(data) = slice.get_mapped_range() else {
            buf.unmap();
            return false;
        };
        let row_bytes = (self.width * 4) as usize;
        let total_bytes = row_bytes * self.height as usize;
        dst.resize(total_bytes, 0);
        if self.padded_bytes_per_row as usize == row_bytes {
            // 256 字节对齐宽度的零循环整帧 memcpy 快路径（720/960/1280/1440/1920/2560 全命中）
            dst.copy_from_slice(&data[..total_bytes]);
        } else {
            let stride = self.padded_bytes_per_row as usize;
            for y in 0..self.height as usize {
                let src_off = y * stride;
                let dst_off = y * row_bytes;
                dst[dst_off..dst_off + row_bytes]
                    .copy_from_slice(&data[src_off..src_off + row_bytes]);
            }
        }
        drop(data);
        buf.unmap();
        true
    }

    pub fn render_to_rgba(&mut self, scene: &FrameScene, dst: &mut Vec<u8>) {
        self.render_frame_rgba(scene, dst);
    }

    pub fn render_frame_rgba(&mut self, scene: &FrameScene, dst: &mut Vec<u8>) {
        self.submit_frame(scene);
        let _ = self.pop_ready_frame(dst);
    }
}
