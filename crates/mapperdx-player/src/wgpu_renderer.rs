//! 基于 `wgpu` 的真实纹理精灵批次渲染器与无头离屏目标（支持热切换 DX/SD/自定义皮肤图集）。

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::config::SkinPreset;
use crate::scene::FrameScene;
use crate::skin::SkinAtlas;

const SPRITE_SHADER_WGSL: &str = include_str!("sprite.wgsl");
const MAX_INSTANCES: usize = 4096;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    transform: [f32; 4],
    view_extra: [f32; 4],
    fx0: [f32; 4],
    fx1: [f32; 4],
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    pos: [f32; 2],
    half_size: [f32; 2],
    uv_rect: [f32; 4],
    tint: [f32; 4],
    rotation: f32,
    flags: u32,
    _pad: [u32; 2],
}

/// 通用 `wgpu` 纹理精灵谱面渲染器（单次实例化 Draw Call 渲染整帧真实皮肤贴图）。
pub struct WgpuChartRenderer {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    atlas: SkinAtlas,
    instance_buf: wgpu::Buffer,
    instance_scratch: Vec<InstanceRaw>,
}

impl WgpuChartRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        atlas: SkinAtlas,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mapperdx_sprite_shader"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_SHADER_WGSL.into()),
        });

        let uniform_init = Uniforms {
            transform: [0.88, 0.88, 1.0, 0.0],
            view_extra: [0.0; 4],
            fx0: [1.0, 0.0, 0.0, 0.0],
            fx1: [0.0; 4],
            tint: [1.0, 1.0, 1.0, 0.0],
        };
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mapperdx_uniforms"),
            contents: bytemuck::bytes_of(&uniform_init),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mapperdx_atlas_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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

        let bind_group = upload_atlas_bind_group(
            device,
            queue,
            &bind_group_layout,
            &uniform_buf,
            &sampler,
            &atlas,
        );

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mapperdx_sprite_pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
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
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 52,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Uint32,
                },
            ],
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mapperdx_sprite_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(instance_layout)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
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
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx_sprite_instances"),
            size: (MAX_INSTANCES * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            format,
            pipeline,
            uniform_buf,
            bind_group_layout,
            sampler,
            bind_group,
            atlas,
            instance_buf,
            instance_scratch: Vec::with_capacity(512),
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn skin_key(&self) -> &str {
        &self.atlas.skin_key
    }

    /// 热切换皮肤图集（DX / SD / 自定义皮肤目录）。
    pub fn set_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: SkinAtlas) {
        self.bind_group = upload_atlas_bind_group(
            device,
            queue,
            &self.bind_group_layout,
            &self.uniform_buf,
            &self.sampler,
            &atlas,
        );
        self.atlas = atlas;
    }

    pub fn render(
        &mut self,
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
        let margin = 0.90;
        let sx = (min_dim / w) * margin;
        let sy = (min_dim / h) * margin;
        let fx = &scene.post_effects;

        let uniforms = Uniforms {
            transform: [sx, sy, fx.zoom, fx.rotate_deg.to_radians()],
            view_extra: [
                fx.move_xy[0] + fx.shake_xy[0],
                fx.move_xy[1] + fx.shake_xy[1],
                if fx.flip_x { 1.0 } else { 0.0 },
                scene.time_sec as f32,
            ],
            fx0: [fx.brightness, fx.flash, fx.vignette, fx.invert],
            fx1: [fx.pixelate, fx.glitch, fx.shatter, fx.posterize],
            tint: [
                fx.tint_color[0],
                fx.tint_color[1],
                fx.tint_color[2],
                fx.tint_strength,
            ],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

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

        let bg = scene.background_color;
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mapperdx_sprite_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: bg[0] as f64,
                        g: bg[1] as f64,
                        b: bg[2] as f64,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if count > 0 {
            rpass.set_pipeline(&self.pipeline);
            rpass.set_bind_group(0, &self.bind_group, &[]);
            rpass.set_vertex_buffer(0, self.instance_buf.slice(..));
            rpass.draw(0..6, 0..count);
        }
    }
}

fn upload_atlas_bind_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    atlas: &SkinAtlas,
) -> wgpu::BindGroup {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mapperdx_skin_atlas"),
        size: wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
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
        &atlas.pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas.width * 4),
            rows_per_image: Some(atlas.height),
        },
        wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mapperdx_sprite_bg"),
        layout,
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
    })
}

/// 无头离屏 GPU 渲染目标（供高速视频导出直接输出真实皮肤 RGBA8 帧）。
pub struct OffscreenGpuTarget {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: WgpuChartRenderer,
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
        custom_skin_dir: Option<&std::path::Path>,
    ) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .ok()?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("mapperdx_offscreen_device"),
            ..Default::default()
        }))
        .ok()?;

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let atlas = SkinAtlas::load(preset, custom_skin_dir);
        let renderer = WgpuChartRenderer::new(&device, &queue, format, atlas);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mapperdx_offscreen_tex"),
            size: wgpu::Extent3d {
                width,
                height,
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

        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded.div_ceil(align) * align;

        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapperdx_readback"),
            size: (padded_bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Some(Self {
            device,
            queue,
            renderer,
            texture,
            view,
            readback_buf,
            width,
            height,
            padded_bytes_per_row,
        })
    }

    pub fn render_to_rgba(&mut self, scene: &FrameScene, dst: &mut Vec<u8>) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mapperdx_offscreen_enc"),
            });

        self.renderer.render(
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
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if rx.recv().ok().and_then(Result::ok).is_some()
            && let Ok(data) = slice.get_mapped_range()
        {
            let row_bytes = (self.width * 4) as usize;
            let stride = self.padded_bytes_per_row as usize;
            dst.resize(row_bytes * self.height as usize, 0);
            for y in 0..self.height as usize {
                let src_row = &data[y * stride..y * stride + row_bytes];
                dst[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src_row);
            }
            drop(data);
            self.readback_buf.unmap();
        }
    }
}
