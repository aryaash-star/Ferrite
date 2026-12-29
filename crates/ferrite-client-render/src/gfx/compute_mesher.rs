//! GPU compute pipeline for packing terrain face jobs directly into the Arena vertex/record buffer.

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuFaceJob {
    pub orient_and_layer: u32,
    pub tint_and_alpha: u32,
    pub grays: u32,
    pub uv_rect: u32,
    pub light_01: u32,
    pub light_23: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DispatchParams {
    job_count: u32,
    dst_slot_offset: u32,
    _pad0: u32,
    _pad1: u32,
}

pub struct ComputeMesher {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    params_buf: wgpu::Buffer,
    jobs_buf: wgpu::Buffer,
    jobs_capacity: usize,
}

impl ComputeMesher {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Ferrite GPU Compute Mesher"),
            source: wgpu::ShaderSource::Wgsl(include_str!("compute_mesher.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ComputeMesher bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ComputeMesher pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("ComputeMesher pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("cs_pack_faces"),
            compilation_options: Default::default(),
            cache: None,
        });

        let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ComputeMesher params"),
            size: std::mem::size_of::<DispatchParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let initial_jobs = 16_384;
        let jobs_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ComputeMesher jobs"),
            size: (initial_jobs * std::mem::size_of::<GpuFaceJob>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            layout,
            params_buf,
            jobs_buf,
            jobs_capacity: initial_jobs,
        }
    }

    pub fn dispatch(
        &mut self,
        device: &wgpu::Device,
        uploads: &mut super::upload::Uploads,
        encoder: &mut wgpu::CommandEncoder,
        arena_buffer: &wgpu::Buffer,
        dst_slot_offset: u32,
        jobs: &[GpuFaceJob],
    ) {
        if jobs.is_empty() {
            return;
        }
        if jobs.len() > self.jobs_capacity {
            self.jobs_capacity = jobs.len().next_power_of_two();
            self.jobs_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ComputeMesher jobs"),
                size: (self.jobs_capacity * std::mem::size_of::<GpuFaceJob>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }

        let params = DispatchParams {
            job_count: jobs.len() as u32,
            dst_slot_offset,
            _pad0: 0,
            _pad1: 0,
        };
        uploads.buffer(encoder, &self.params_buf, 0, bytemuck::bytes_of(&params));
        uploads.buffer(encoder, &self.jobs_buf, 0, bytemuck::cast_slice(jobs));

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ComputeMesher dispatch"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.jobs_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: arena_buffer.as_entire_binding(),
                },
            ],
        });

        let workgroups = (jobs.len() as u32).div_ceil(64);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Ferrite GPU Compute Mesh"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(workgroups, 1, 1);
    }
}