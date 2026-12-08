use std::sync::Arc;

use iced::wgpu::{self, util::DeviceExt};
use iced::widget::shader;
use iced::{Rectangle, mouse};

use super::UvMap;

pub type Edges = Arc<Vec<([f32; 2], [f32; 2])>>;

#[derive(Clone, Debug)]
pub(super) struct MarchingAntsProgram {
    pub edges: Edges,
    pub draw_size: [f32; 2],
    pub pan: [f32; 2],
    pub rad: f32,
    pub mirrored: bool,
    pub phase: f32,
    /// Document-UV translation applied to every edge, used for zero-rebuild outline drags.
    pub offset_uv: [f32; 2],
}

#[derive(Debug)]
pub(super) struct Ants {
    edges: Edges,
    map: UvMap,
    phase: f32,
    offset_uv: [f32; 2],
}

impl<Message> shader::Program<Message> for MarchingAntsProgram {
    type State = ();
    type Primitive = Ants;

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, bounds: Rectangle) -> Ants {
        let (sin, cos) = self.rad.sin_cos();
        Ants {
            edges: Arc::clone(&self.edges),
            map: UvMap {
                cx: bounds.width * 0.5 + self.pan[0],
                cy: bounds.height * 0.5 + self.pan[1],
                draw_w: self.draw_size[0],
                draw_h: self.draw_size[1],
                cos,
                sin,
                mirror_h: self.mirrored,
            },
            phase: self.phase,
            offset_uv: self.offset_uv,
        }
    }
}

pub(super) struct AntsPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    edges: Option<(Edges, wgpu::Buffer)>,
}

impl shader::Pipeline for AntsPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let uniforms = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("marching ants uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(48),
                },
                count: None,
            }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("marching ants camera"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &uniforms,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&uniforms],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("marching ants shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("marching_ants.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("marching ants"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self { pipeline, uniform, bind_group, edges: None }
    }
}

impl shader::Primitive for Ants {
    type Pipeline = AntsPipeline;

    fn prepare(
        &self,
        pipeline: &mut AntsPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _viewport: &shader::Viewport,
    ) {
        if pipeline.edges.as_ref().is_none_or(|(cached, _)| !Arc::ptr_eq(cached, &self.edges)) {
            let mut bytes = Vec::with_capacity(self.edges.len() * 16);
            for &(a, b) in self.edges.iter() {
                bytes.extend(a.into_iter().chain(b).flat_map(f32::to_le_bytes));
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("marching ants edges"),
                contents: &bytes,
                usage: wgpu::BufferUsages::VERTEX,
            });
            pipeline.edges = Some((Arc::clone(&self.edges), buffer));
        }
        let map = self.map;
        let data = [
            map.cx,
            map.cy,
            map.draw_w,
            map.draw_h,
            map.cos,
            map.sin,
            if map.mirror_h { -1.0 } else { 1.0 },
            self.phase,
            bounds.width.max(1.0),
            bounds.height.max(1.0),
            self.offset_uv[0],
            self.offset_uv[1],
        ];
        let bytes: Vec<_> = data.into_iter().flat_map(f32::to_le_bytes).collect();
        queue.write_buffer(&pipeline.uniform, 0, &bytes);
    }

    fn draw(&self, pipeline: &AntsPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let Some((edges, buffer)) = &pipeline.edges
            && Arc::ptr_eq(edges, &self.edges)
        {
            pass.set_pipeline(&pipeline.pipeline);
            pass.set_bind_group(0, &pipeline.bind_group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..6, 0..edges.len() as u32);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use iced::futures::executor::block_on;
    use iced::wgpu;
    use iced::widget::shader::Pipeline;

    use super::AntsPipeline;

    #[test]
    fn wgpu_validates_the_marching_ants_pipeline() {
        block_on(async {
            let instance = wgpu::Instance::default();
            let Ok(adapter) = instance.request_adapter(&wgpu::RequestAdapterOptions::default()).await else { return };
            let Ok((device, queue)) = adapter.request_device(&wgpu::DeviceDescriptor::default()).await else { return };
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let _pipeline = AntsPipeline::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb);
            let validation = device.pop_error_scope().await;
            assert!(validation.is_none(), "{validation:?}");
        });
    }
}
