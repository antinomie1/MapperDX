//! 基于 `wgpu` 的双 Pass GPU 真实皮肤精灵渲染器（4× MSAA + 5 级 Mipmap + 封面背景合成 + 全屏 Alpha 后处理）。

use std::path::Path;

use bytemuck::{Pod, Zeroable};

use crate::config::SkinPreset;
use crate::scene::FrameScene;
use crate::skin::{BackgroundImage, SkinAtlas};

const MAX_INSTANCES: usize = 4096;
const ATLAS_MIP_LEVELS: u32 = 5;
const MSAA_SAMPLES: u32 = 4;
/// Pass 1 中间场景缓冲采用线性浮点 Rgba16Float：保留真加法发光动态范围且彻底杜绝双重 sRGB Gamma 失真。
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SpriteUniforms {
    transform: [f32; 4],
    view_extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    pos: [f32; 2],
    half_size: [f32; 2],
    uv_rect: [f32; 4],
    tint: [f32; 4],
    extra: [f32; 4],
    rotation: f32,
    flags: u32,
    _pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    color0: [f32; 4],
    fx0: [f32; 4],
    fx1: [f32; 4],
    fx2: [f32; 4],
    fx3: [f32; 4],
    tint: [f32; 4],
    extra: [f32; 4],
}

/// 可复用跨平台 GPU 谱面渲染器（实时 UI 嵌入与高速离线视频导出共享同一管线）。
pub struct WgpuChartRenderer {
    format: wgpu::TextureFormat,
    // Pass 1: 4× MSAA 精灵图集批渲染
    sprite_pipeline: wgpu::RenderPipeline,
    sprite_bgl: wgpu::BindGroupLayout,
    sprite_bg: wgpu::BindGroup,
    sprite_uniform_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    atlas_sampler: wgpu::Sampler,
    _atlas_tex: wgpu::Texture,
    atlas: SkinAtlas,
    instance_scratch: Vec<InstanceRaw>,

    // Pass 2: 背景封面合成 + 完整 MajdataViewAlpha 全屏后处理
    post_pipeline: wgpu::RenderPipeline,
    post_bgl: wgpu::BindGroupLayout,
    post_uniform_buf: wgpu::Buffer,
    linear_sampler: wgpu::Sampler,
    _bg_tex: wgpu::Texture,
    bg_view: wgpu::TextureView,
    bg_aspect: f32,
    has_bg: bool,

    // 按视口分辨率缓存的 4× MSAA 颜色缓冲 + 已解析中间纹理 + Pass2 BindGroup
    rt_cache: Option<RenderTargetCache>,
}

struct RenderTargetCache {
    width: u32,
    height: u32,
    _msaa_tex: wgpu::Texture,
    msaa_view: wgpu::TextureView,
    _resolved_tex: wgpu::Texture,
    resolved_view: wgpu::TextureView,
    post_bg: wgpu::BindGroup,
}

impl WgpuChartRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        atlas: SkinAtlas,
    ) -> Self {
        // ===== Pass 1: 精灵渲染管线 =====
        let sprite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx_sprite_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sprite.wgsl").into()),
        });

        let sprite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx_sprite_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let sprite_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx_sprite_pl"),
            bind_group_layouts: &[Some(&sprite_bgl)],
            immediate_size: 0,
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 68,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Uint32,
                },
            ],
        };

        let sprite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx_sprite_pipeline"),
            layout: Some(&sprite_pl),
            vertex: wgpu::VertexState {
                module: &sprite_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(instance_layout)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sprite_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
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

        let sprite_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx_sprite_uniforms"),
            size: std::mem::size_of::<SpriteUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx_sprite_instances"),
            size: (MAX_INSTANCES * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mapperdx_atlas_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });

        let (atlas_tex, sprite_bg) = upload_atlas(
            device,
            queue,
            &sprite_bgl,
            &sprite_uniform_buf,
            &atlas_sampler,
            &atlas,
        );

        // ===== Pass 2: 全屏背景合成 + Alpha 后处理管线 =====
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx_post_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()),
        });

        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mapperdx_post_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx_post_pl"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });

        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx_post_pipeline"),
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
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let post_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx_post_uniforms"),
            size: std::mem::size_of::<PostUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mapperdx_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let (bg_tex, bg_view) = create_solid_bg_texture(device, queue);

        Self {
            format,
            sprite_pipeline,
            sprite_bgl,
            sprite_bg,
            sprite_uniform_buf,
            instance_buf,
            atlas_sampler,
            _atlas_tex: atlas_tex,
            atlas,
            instance_scratch: Vec::with_capacity(512),
            post_pipeline,
            post_bgl,
            post_uniform_buf,
            linear_sampler,
            _bg_tex: bg_tex,
            bg_view,
            bg_aspect: 1.0,
            has_bg: false,
            rt_cache: None,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn skin_key(&self) -> &str {
        &self.atlas.skin_key
    }

    /// 热切换皮肤图集（DX / SD / 自定义皮肤包）
    pub fn set_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: SkinAtlas) {
        let (tex, bg) = upload_atlas(
            device,
            queue,
            &self.sprite_bgl,
            &self.sprite_uniform_buf,
            &self.atlas_sampler,
            &atlas,
        );
        self._atlas_tex = tex;
        self.sprite_bg = bg;
        self.atlas = atlas;
    }

    /// 设置或清除曲目封面背景图（支持 `bg.jpg` / `bg.png`，实时合成于圆盘之下）。
    pub fn set_background(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bg: Option<&BackgroundImage>,
    ) {
        if let Some(img) = bg {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mapperdx_bg_cover"),
                size: wgpu::Extent3d {
                    width: img.width.max(1),
                    height: img.height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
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
                &img.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(img.width * 4),
                    rows_per_image: Some(img.height),
                },
                wgpu::Extent3d {
                    width: img.width,
                    height: img.height,
                    depth_or_array_layers: 1,
                },
            );
            self.bg_view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self._bg_tex = tex;
            self.bg_aspect = img.width as f32 / img.height.max(1) as f32;
            self.has_bg = true;
        } else {
            let (tex, view) = create_solid_bg_texture(device, queue);
            self._bg_tex = tex;
            self.bg_view = view;
            self.bg_aspect = 1.0;
            self.has_bg = false;
        }
        // 重建 Pass2 BindGroup
        self.rt_cache = None;
    }

    fn ensure_rt_cache(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        let need_new = self
            .rt_cache
            .as_ref()
            .is_none_or(|c| c.width != w || c.height != h);
        if !need_new {
            return;
        }

        let msaa_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx_msaa4_color"),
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
        let msaa_view = msaa_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let resolved_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx_scene_resolved"),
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
        let resolved_view = resolved_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let post_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mapperdx_post_bg"),
            layout: &self.post_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.post_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&resolved_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.bg_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
            ],
        });

        self.rt_cache = Some(RenderTargetCache {
            width: w,
            height: h,
            _msaa_tex: msaa_tex,
            msaa_view,
            _resolved_tex: resolved_tex,
            resolved_view,
            post_bg,
        });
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
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        let min_dim = w.min(h);
        // 240/270 ≈ 0.888，留出判定线上 Tap/Star 外缘空间，绝不裁切
        let margin = 0.88;
        let sx = (min_dim / w) * margin;
        let sy = (min_dim / h) * margin;
        let fx = &scene.post_effects;

        let sprite_u = SpriteUniforms {
            transform: [sx, sy, fx.zoom, fx.rotate_deg.to_radians()],
            view_extra: [
                fx.move_xy[0] + fx.shake_xy[0],
                fx.move_xy[1] + fx.shake_xy[1],
                if fx.flip_x { 1.0 } else { 0.0 },
                scene.time_sec as f32,
            ],
        };
        queue.write_buffer(&self.sprite_uniform_buf, 0, bytemuck::bytes_of(&sprite_u));

        let post_u = PostUniforms {
            color0: [
                fx.brightness,
                fx.saturation,
                fx.contrast,
                fx.hue_deg.to_radians(),
            ],
            fx0: [fx.flash, fx.vignette, fx.invert, fx.posterize],
            fx1: [fx.pixelate, fx.radial_blur, fx.ripple, fx.lens_distort],
            fx2: [
                fx.split,
                fx.kaleidoscope_deg.to_radians(),
                fx.glitch,
                fx.tv_noise,
            ],
            fx3: [
                fx.bloom,
                scene.time_sec as f32,
                scene.background_dim,
                if self.has_bg { 1.0 } else { 0.0 },
            ],
            tint: [
                fx.tint_color[0],
                fx.tint_color[1],
                fx.tint_color[2],
                fx.tint_strength,
            ],
            extra: [
                w / h,
                self.bg_aspect,
                if fx.kaleidoscope_active { 1.0 } else { 0.0 },
                if self.format.is_srgb() { 0.0 } else { 1.0 },
            ],
        };
        queue.write_buffer(&self.post_uniform_buf, 0, bytemuck::bytes_of(&post_u));

        self.instance_scratch.clear();
        for sp in scene.sprites.iter().take(MAX_INSTANCES) {
            let entry = self.atlas.entry(sp.sprite);
            let u0 = entry.u0 + (entry.u1 - entry.u0) * sp.uv_sub[0];
            let v0 = entry.v0 + (entry.v1 - entry.v0) * sp.uv_sub[1];
            let u1 = entry.u0 + (entry.u1 - entry.u0) * sp.uv_sub[2];
            let v1 = entry.v0 + (entry.v1 - entry.v0) * sp.uv_sub[3];
            self.instance_scratch.push(InstanceRaw {
                pos: sp.pos,
                half_size: sp.half_size,
                uv_rect: [u0, v0, u1, v1],
                tint: sp.tint,
                extra: sp.extra,
                rotation: sp.rotation,
                flags: sp.flags,
                _pad: [0; 2],
            });
        }

        let count = self.instance_scratch.len() as u32;
        if count > 0 {
            queue.write_buffer(
                &self.instance_buf,
                0,
                bytemuck::cast_slice(&self.instance_scratch),
            );
        }

        self.ensure_rt_cache(device, width, height);
        let cache = self.rt_cache.as_ref().unwrap();

        // Pass 1: 4× MSAA 渲染全部 12 层精灵到透明背景中间帧缓冲
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mapperdx_sprite_msaa_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &cache.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&cache.resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if count > 0 {
                rpass.set_pipeline(&self.sprite_pipeline);
                rpass.set_bind_group(0, &self.sprite_bg, &[]);
                rpass.set_vertex_buffer(0, self.instance_buf.slice(..));
                rpass.draw(0..6, 0..count);
            }
        }

        // Pass 2: 曲目背景封面合成 + 完整 Alpha 后处理滤镜输出至最终目标
        {
            let mut ppass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mapperdx_post_pass"),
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
            ppass.set_pipeline(&self.post_pipeline);
            ppass.set_bind_group(0, &cache.post_bg, &[]);
            ppass.draw(0..3, 0..1);
        }
    }
}

fn create_solid_bg_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mapperdx_bg_dummy"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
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
        &[8, 10, 16, 255],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn upload_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    atlas: &SkinAtlas,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mapperdx_skin_atlas_mip"),
        size: wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: ATLAS_MIP_LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    // 写入 Mip 0 并生成预乘安全盒滤 Mip 链（彻底消除缩小时锯齿与边缘黑边）
    let mut cur_w = atlas.width;
    let mut cur_h = atlas.height;
    let mut cur_data = atlas.pixels.clone();
    for mip in 0..ATLAS_MIP_LEVELS {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(cur_w * 4),
                rows_per_image: Some(cur_h),
            },
            wgpu::Extent3d {
                width: cur_w,
                height: cur_h,
                depth_or_array_layers: 1,
            },
        );
        if mip + 1 < ATLAS_MIP_LEVELS {
            let (nw, nh, next) = downsample_rgba_box(&cur_data, cur_w, cur_h);
            cur_w = nw;
            cur_h = nh;
            cur_data = next;
        }
    }

    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mapperdx_sprite_bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    (tex, bg)
}

fn downsample_rgba_box(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    let sw = w as usize;
    let sh = h as usize;
    for y in 0..nh as usize {
        let sy0 = (y * 2).min(sh - 1);
        let sy1 = (y * 2 + 1).min(sh - 1);
        for x in 0..nw as usize {
            let sx0 = (x * 2).min(sw - 1);
            let sx1 = (x * 2 + 1).min(sw - 1);
            let idx = [
                (sy0 * sw + sx0) * 4,
                (sy0 * sw + sx1) * 4,
                (sy1 * sw + sx0) * 4,
                (sy1 * sw + sx1) * 4,
            ];
            let mut r_sum = 0u32;
            let mut g_sum = 0u32;
            let mut b_sum = 0u32;
            let mut a_sum = 0u32;
            for &i in &idx {
                let a = src[i + 3] as u32;
                r_sum += src[i] as u32 * a;
                g_sum += src[i + 1] as u32 * a;
                b_sum += src[i + 2] as u32 * a;
                a_sum += a;
            }
            let out = (y * nw as usize + x) * 4;
            if let Some(r) = r_sum.checked_div(a_sum) {
                dst[out] = r.min(255) as u8;
                dst[out + 1] = (g_sum / a_sum).min(255) as u8;
                dst[out + 2] = (b_sum / a_sum).min(255) as u8;
                dst[out + 3] = (a_sum / 4).min(255) as u8;
            }
        }
    }
    (nw, nh, dst)
}

/// 无头 GPU 离屏渲染上下文（供视频导出管线与自动化截图测试复用）。
pub struct OffscreenGpuTarget {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: WgpuChartRenderer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback_buf: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
}

impl OffscreenGpuTarget {
    pub fn try_new(
        width: u32,
        height: u32,
        preset: SkinPreset,
        custom_skin_dir: Option<&Path>,
    ) -> Option<Self> {
        let atlas = SkinAtlas::load(preset, custom_skin_dir);
        Self::new(width, height, atlas).ok()
    }

    pub fn new(width: u32, height: u32, atlas: SkinAtlas) -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("未找到可用 GPU 适配器: {e}"))?;

        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| format!("创建 GPU 设备失败: {e}"))?;

        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let renderer = WgpuChartRenderer::new(&device, &queue, format, atlas);

        let w = width.max(1);
        let h = height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx_offscreen_target"),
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
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let unpadded_row = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_row.div_ceil(align) * align;

        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx_offscreen_readback"),
            size: (padded_bytes_per_row as u64) * (h as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            queue,
            renderer,
            texture,
            view,
            readback_buf,
            width: w,
            height: h,
            padded_bytes_per_row,
        })
    }

    pub fn render_to_rgba(&mut self, scene: &FrameScene, dst: &mut Vec<u8>) {
        let _ = self.render_frame_rgba(scene, dst);
    }

    pub fn render_frame_rgba(&mut self, scene: &FrameScene, dst: &mut Vec<u8>) -> Result<(), String> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mapperdx_offscreen_encoder"),
            });

        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.view,
            self.width,
            self.height,
            scene,
        );

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback_buf,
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

        let slice = self.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|_| "GPU 帧回读通道断开".to_owned())?
            .map_err(|e| format!("GPU 帧映射失败: {e:?}"))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| format!("映射 GPU 缓冲视图失败: {e:?}"))?;
        let row_bytes = (self.width * 4) as usize;
        let stride = self.padded_bytes_per_row as usize;
        dst.resize(row_bytes * self.height as usize, 0);
        for y in 0..self.height as usize {
            let src_row = &mapped[y * stride..y * stride + row_bytes];
            dst[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src_row);
        }
        drop(mapped);
        self.readback_buf.unmap();
        Ok(())
    }
}
