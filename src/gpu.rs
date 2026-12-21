//! wgpu (Metal) renderer: every frame is one instanced draw of quads, which are
//! solid rects, glyphs from the atlas, the tab bar's slanted edges, or the purr mark.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use winit::window::Window;

use crate::glyphs::ATLAS_SIZE;
use crate::gpu_images::{ImageQuad, ImageTextures, bind_layout, sampler};
use crate::layout::Rect;

pub const RECT: u32 = 0;
pub const MASK: u32 = 1;
pub const COLOR: u32 = 2;
pub const TRIANGLE_UPPER_LEFT: u32 = 3;
pub const TRIANGLE_LOWER_RIGHT: u32 = 4;
/// The purr mark and the word beside it, drawn by the shader in one 272×110 box.
pub const LOGO: u32 = 5;
pub const WORDMARK: u32 = 6;
/// A rounded rectangle's outline: `uv` carries the corner radius and the line width, in pixels.
pub const FRAME: u32 = 7;
/// An inline image: `uv` is normalized, and the quad is drawn with its own texture bound.
pub const IMAGE: u32 = 8;

/// One frame to draw: `instances[..split]`, then the images, then `instances[split..]`.
pub struct Frame<'a> {
    pub clear: [f32; 4],
    pub instances: &'a [Instance],
    pub split: usize,
    pub images: &'a [ImageQuad],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub kind: u32,
    pub _pad: [u32; 3],
}

impl Instance {
    /// A solid rectangle.
    pub fn rect(r: Rect, color: [f32; 4]) -> Self {
        Self::shape(RECT, r, color)
    }

    /// One of the shapes the shader draws itself, such as a tab edge or the logo.
    pub fn shape(kind: u32, r: Rect, color: [f32; 4]) -> Self {
        Self { rect: [r.x, r.y, r.w, r.h], uv: [0.0; 4], color, kind, _pad: [0; 3] }
    }

    /// A rounded rectangle's outline.
    pub fn frame(r: Rect, radius: f32, thickness: f32, color: [f32; 4]) -> Self {
        Self { uv: [radius, thickness, 0.0, 0.0], ..Self::shape(FRAME, r, color) }
    }

    /// A glyph from the atlas with its top-left corner at `at`; colour glyphs (emoji) ignore `color`.
    pub fn glyph(at: [f32; 2], uv: [f32; 4], color: [f32; 4], colored: bool) -> Self {
        Self { rect: [at[0], at[1], uv[2], uv[3]], uv, color, kind: if colored { COLOR } else { MASK }, _pad: [0; 3] }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    screen: [f32; 2],
    _pad: [f32; 2],
}

/// The device and pipeline, shared by every OS window.
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    pub(crate) bind_layout: wgpu::BindGroupLayout,
    pub(crate) sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
}

impl Gpu {
    /// Built from the first window's surface, so the adapter can present to it.
    pub fn new(window: Arc<Window>) -> (Gpu, wgpu::Surface<'static>) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance.create_surface(window).expect("create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("no GPU adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("purr"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .expect("no GPU device");

        // Not sRGB: colours are blended as given, like most terminals do.
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| !f.has_srgb_suffix()).unwrap_or(caps.formats[0]);

        let (pipeline, bind_layout) = Self::pipeline(&device, format);
        let sampler = sampler(&device);
        (Gpu { instance, adapter, device, queue, pipeline, bind_layout, sampler, format }, surface)
    }

    /// The one pipeline: instanced quads whose shape the shader picks from `Instance::kind`, blended as
    /// premultiplied alpha, with the screen size and glyph atlas bound.
    fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("purr shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let bind_layout = bind_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("purr pipeline layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("purr pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Uint32],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        (pipeline, bind_layout)
    }
}

/// A frame copied out of the GPU, `row` bytes per line (padded to wgpu's alignment).
struct Readback {
    buffer: wgpu::Buffer,
    row: u32,
}

/// One OS window's surface, atlas and buffers.
pub struct Canvas {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pub atlas: wgpu::Texture,
    globals: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    capacity: usize,
    textures: ImageTextures,
}

impl Canvas {
    pub fn new(gpu: &Gpu, surface: wgpu::Surface<'static>, width: u32, height: u32) -> Canvas {
        let caps = surface.get_capabilities(&gpu.adapter);
        let alpha_mode = [wgpu::CompositeAlphaMode::PostMultiplied, wgpu::CompositeAlphaMode::PreMultiplied]
            .into_iter()
            .find(|m| caps.alpha_modes.contains(m))
            .unwrap_or(caps.alpha_modes[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            format: gpu.format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            // One frame queued, not two: a key press reaches the screen a frame sooner. `PURR_STATS` shows
            // whether that costs frames under heavy output.
            desired_maximum_frame_latency: 1,
            alpha_mode,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&gpu.device, &config);

        let atlas = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d { width: ATLAS_SIZE, height: ATLAS_SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let globals = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("purr bind group"),
            layout: &gpu.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&gpu.sampler) },
            ],
        });
        let capacity = 4096;
        let instances = Self::instance_buffer(gpu, capacity);
        Canvas { surface, config, atlas, globals, bind_group, instances, capacity, textures: ImageTextures::default() }
    }

    fn instance_buffer(gpu: &Gpu, capacity: usize) -> wgpu::Buffer {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * std::mem::size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Draws `frame.instances` over `frame.clear`, with the images between `0..split` and the rest.
    /// With `PURR_SNAPSHOT=file.bmp` set, also saves the frame there.
    pub fn render(&mut self, gpu: &Gpu, frame: Frame) {
        let snapshot = std::env::var_os("PURR_SNAPSHOT").map(std::path::PathBuf::from);
        let surface = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&gpu.device, &self.config);
                return;
            }
            _ => return,
        };
        self.upload(gpu, &frame);

        let clear = frame.clear;
        let view = surface.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let a = clear[3] as f64;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("purr pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0] as f64 * a,
                            g: clear[1] as f64 * a,
                            b: clear[2] as f64 * a,
                            a,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.draw(gpu, &mut pass, &frame);
        }
        self.textures.finish_frame();
        let readback = snapshot.as_ref().map(|_| self.copy_out(gpu, &mut encoder, &surface.texture));
        gpu.queue.submit([encoder.finish()]);
        if let (Some(path), Some(readback)) = (snapshot, readback) {
            self.save_bmp(gpu, &readback, &path);
        }
        gpu.queue.present(surface);
    }

    /// Writes the globals, the instances and then one instance per image quad (after them), and
    /// uploads the images' textures.
    fn upload(&mut self, gpu: &Gpu, frame: &Frame) {
        let total = frame.instances.len() + frame.images.len();
        if total > self.capacity {
            self.capacity = total.next_power_of_two();
            self.instances = Self::instance_buffer(gpu, self.capacity);
        }
        let globals = Globals { screen: [self.config.width as f32, self.config.height as f32], _pad: [0.0; 2] };
        gpu.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        gpu.queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(frame.instances));
        self.textures.prepare(gpu, &self.globals, frame.images);
        let quads: Vec<Instance> = frame.images.iter().map(ImageQuad::instance).collect();
        let at = std::mem::size_of_val(frame.instances) as u64;
        gpu.queue.write_buffer(&self.instances, at, bytemuck::cast_slice(&quads));
    }

    /// `0..split` with the atlas, each image with its own texture, then `split..` with the atlas.
    fn draw(&self, gpu: &Gpu, pass: &mut wgpu::RenderPass, frame: &Frame) {
        let n = frame.instances.len() as u32;
        if n == 0 && frame.images.is_empty() {
            return;
        }
        let split = (frame.split as u32).min(n);
        pass.set_pipeline(&gpu.pipeline);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, 0..split);
        for (i, quad) in frame.images.iter().enumerate() {
            if let Some(group) = self.textures.bind_group(quad.image.serial) {
                let at = n + i as u32;
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..6, at..at + 1);
            }
        }
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, split..n);
    }

    /// Debugging aid (`PURR_SNAPSHOT=file.bmp`): copies the frame out for saving.
    fn copy_out(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) -> Readback {
        let row = (self.config.width * 4).div_ceil(256) * 256;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snapshot"),
            size: (row * self.config.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            wgpu::Extent3d { width: self.config.width, height: self.config.height, depth_or_array_layers: 1 },
        );
        Readback { buffer, row }
    }

    fn save_bmp(&self, gpu: &Gpu, readback: &Readback, path: &std::path::Path) {
        let row = readback.row;
        let slice = readback.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(data) = slice.get_mapped_range() else { return };
        let (w, h) = (self.config.width, self.config.height);
        let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut out = Vec::with_capacity((54 + w * h * 4) as usize);
        let le = |v: u32| v.to_le_bytes();
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&le(54 + w * h * 4));
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&le(54));
        out.extend_from_slice(&le(40));
        out.extend_from_slice(&le(w));
        out.extend_from_slice(&(-(h as i32)).to_le_bytes());
        out.extend_from_slice(&[1, 0, 32, 0]);
        out.extend_from_slice(&[0; 24]);
        for y in 0..h {
            let line = &data[(y * row) as usize..(y * row + w * 4) as usize];
            for px in line.as_chunks::<4>().0 {
                let (b, g, r) = if bgra { (px[0], px[1], px[2]) } else { (px[2], px[1], px[0]) };
                out.extend_from_slice(&[b, g, r, 255]);
            }
        }
        let _ = std::fs::write(path, out);
    }
}
