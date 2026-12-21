//! Inline images on the GPU: one texture and bind group per image, kept while a frame uses it.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gpu::{Gpu, IMAGE, Instance};
use crate::graphics::ImageData;
use crate::layout::Rect;

/// An image, or part of it, to draw in `rect`; `uv` is the normalized u0, v0, du, dv.
#[derive(Clone)]
pub struct ImageQuad {
    pub image: Arc<ImageData>,
    pub rect: Rect,
    pub uv: [f32; 4],
}

impl ImageQuad {
    pub fn instance(&self) -> Instance {
        Instance { uv: self.uv, ..Instance::shape(IMAGE, self.rect, [1.0; 4]) }
    }
}

struct Entry {
    // Held so the texture outlives the bind group's view.
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    used: bool,
}

/// The textures of the images drawn recently, by `ImageData::serial`.
#[derive(Default)]
pub struct ImageTextures {
    entries: HashMap<u64, Entry>,
}

impl ImageTextures {
    /// Makes sure every quad's image has a texture and marks it used this frame.
    pub fn prepare(&mut self, gpu: &Gpu, globals: &wgpu::Buffer, quads: &[ImageQuad]) {
        for quad in quads {
            let image = &quad.image;
            self.entries.entry(image.serial).and_modify(|e| e.used = true).or_insert_with(|| Self::upload(gpu, globals, image));
        }
    }

    pub fn bind_group(&self, serial: u64) -> Option<&wgpu::BindGroup> {
        self.entries.get(&serial).map(|e| &e.bind_group)
    }

    /// Drops the textures no quad used since the last call.
    pub fn finish_frame(&mut self) {
        self.entries.retain(|_, e| std::mem::take(&mut e.used));
    }

    fn upload(gpu: &Gpu, globals: &wgpu::Buffer, image: &ImageData) -> Entry {
        let size = wgpu::Extent3d { width: image.width, height: image.height, depth_or_array_layers: 1 };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("inline image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        gpu.queue.write_texture(
            texture.as_image_copy(),
            &image.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(image.width * 4), rows_per_image: Some(image.height) },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("inline image bind group"),
            layout: &gpu.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&gpu.sampler) },
            ],
        });
        Entry { _texture: texture, bind_group, used: true }
    }
}

/// The one bind layout every draw uses: the globals, a texture (the glyph atlas or an image) and the sampler.
pub fn bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
    let buffer = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("purr bind layout"),
        entries: &[
            entry(0, wgpu::ShaderStages::VERTEX, buffer),
            entry(1, wgpu::ShaderStages::FRAGMENT, texture),
            entry(2, wgpu::ShaderStages::FRAGMENT, sampler),
        ],
    })
}

/// Linear filtering, clamped at the edges, for images.
pub fn sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("image sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}
