use std::collections::HashMap;
use std::num::NonZeroU64;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};

use crate::scene::{Instance, RoundedRect, Scene, SceneLayer};
use crate::{ATLAS_SIZE, Affine, AtlasKind, Color, GlyphUpload, Image, Point, Rect};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const QUAD_WGSL: &str = include_str!("shaders/quad.wgsl");
const COMPOSITE_WGSL: &str = include_str!("shaders/composite.wgsl");
const BLUR_WGSL: &str = include_str!("shaders/blur.wgsl");

const NO_CLIP: ([f32; 4], [f32; 4]) = ([0.0, 0.0, -1.0, -1.0], [0.0; 4]);
const MAX_BLUR_TAPS: f32 = 24.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct QuadUniform {
    viewport: [f32; 2],
    offset: [f32; 2],
    clip_rect: [f32; 4],
    clip_radii: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CompositeUniform {
    viewport: [f32; 2],
    size: [f32; 2],
    m0: [f32; 4],
    m1: [f32; 4],
    src_uv: [f32; 4],
    mask_rect: [f32; 4],
    mask_radii: [f32; 4],
    clip_rect: [f32; 4],
    clip_radii: [f32; 4],
    opacity: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurUniform {
    src_uv: [f32; 4],
    texel: [f32; 2],
    sigma: f32,
    taps: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tex {
    Root,
    Layer(u64),
    Scratch(usize),
    Output,
}

#[derive(Clone, Copy, Debug)]
enum Pipe {
    Composite,
    Blur,
}

#[derive(Debug)]
enum Step {
    Quads {
        uniform: u32,
        range: Range<u32>,
    },
    Sample {
        pipe: Pipe,
        uniform: u32,
        source: Tex,
    },
}

#[derive(Debug)]
struct Pass {
    target: Tex,
    clear: Option<Color>,
    steps: Vec<Step>,
}

#[derive(Default)]
struct Plan {
    passes: Vec<Pass>,
    instances: Vec<Instance>,
    uniforms: Vec<u8>,
    layers: Vec<(u64, u32, u32, u64)>,
    scratch: Vec<(u32, u32)>,
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

struct LayerTexture {
    target: Target,
    version: u64,
    used: bool,
}

/// How much of the last frame was drawn, for tests and performance checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub passes: usize,
    pub instances: usize,
    /// Isolated layers drawn again this frame; the others were reused as they were.
    pub layers_drawn: usize,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    slot: usize,
    quad: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    mask_atlas: wgpu::Texture,
    color_atlas: wgpu::Texture,
    atlas_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    uniform_group: wgpu::BindGroup,
    instance_buffer: wgpu::Buffer,
    root: Option<Target>,
    layers: HashMap<u64, LayerTexture>,
    scratch: Vec<Target>,
    stats: FrameStats,
}

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let align = device.limits().min_uniform_buffer_offset_alignment as usize;
        let slot = 256usize.max(align).next_multiple_of(align);

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("topxui uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("topxui texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("topxui linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let atlas_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("topxui atlases"),
            entries: &[atlas_entry(0), atlas_entry(1)],
        });
        let mask_atlas = atlas(device, wgpu::TextureFormat::R8Unorm, "topxui mask atlas");
        let color_atlas = atlas(
            device,
            wgpu::TextureFormat::Rgba8Unorm,
            "topxui color atlas",
        );
        let atlas_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("topxui atlases"),
            layout: &atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &mask_atlas.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &color_atlas.create_view(&Default::default()),
                    ),
                },
            ],
        });

        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("topxui quad"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&atlas_layout)],
            immediate_size: 0,
        });
        let sampled_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("topxui sampled"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let instance_attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4,
            5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Uint32x4,
        ];
        let instance_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &instance_attributes,
        })];
        let quad = pipeline(
            device,
            "quad",
            QUAD_WGSL,
            &quad_layout,
            &instance_buffers,
            format,
        );
        let composite = pipeline(
            device,
            "composite",
            COMPOSITE_WGSL,
            &sampled_layout,
            &[],
            format,
        );
        let blur = pipeline(device, "blur", BLUR_WGSL, &sampled_layout, &[], format);

        let uniform_buffer = uniform_buffer(device, 64 * slot as u64);
        let uniform_group = uniform_group(device, &uniform_layout, &uniform_buffer, slot);
        let instance_buffer = instance_buffer(device, 1024);

        Self {
            device: device.clone(),
            queue: queue.clone(),
            format,
            slot,
            quad,
            composite,
            blur,
            uniform_layout,
            texture_layout,
            sampler,
            uniform_buffer,
            uniform_group,
            instance_buffer,
            mask_atlas,
            color_atlas,
            atlas_group,
            root: None,
            layers: HashMap::new(),
            scratch: Vec::new(),
            stats: FrameStats::default(),
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// Draws `scene` and, with `output`, copies the frame there (a surface texture of the
    /// renderer's format). Without it the frame stays in the renderer for [`Self::read_frame`].
    pub fn render(&mut self, scene: &Scene, output: Option<&wgpu::TextureView>) {
        let cached: HashMap<u64, (u64, u32, u32)> = self
            .layers
            .iter()
            .map(|(id, l)| (*id, (l.version, l.target.width, l.target.height)))
            .collect();
        let mut planner = Planner::new(scene, &cached, self.slot);
        planner.frame();
        if output.is_some() {
            planner.output();
        }
        let plan = planner.plan;

        self.prepare_targets(scene, &plan);
        self.upload(&plan);
        for upload in &scene.uploads {
            self.upload_glyph(upload);
        }

        let mut groups: HashMap<Tex, wgpu::BindGroup> = HashMap::new();
        for pass in &plan.passes {
            for step in &pass.steps {
                if let Step::Sample { source, .. } = step
                    && !groups.contains_key(source)
                {
                    let group = self.texture_group(self.view_of(*source, output));
                    groups.insert(*source, group);
                }
            }
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("topxui frame"),
            });
        for pass in &plan.passes {
            let load = match pass.clear {
                Some(c) => {
                    let [r, g, b, a] = c.premultiplied();
                    wgpu::LoadOp::Clear(wgpu::Color {
                        r: r as f64,
                        g: g as f64,
                        b: b as f64,
                        a: a as f64,
                    })
                }
                None => wgpu::LoadOp::Load,
            };
            let view = self.view_of(pass.target, output);
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("topxui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for step in &pass.steps {
                match step {
                    Step::Quads { uniform, range } => {
                        rp.set_pipeline(&self.quad);
                        rp.set_bind_group(0, &self.uniform_group, &[*uniform]);
                        rp.set_bind_group(1, &self.atlas_group, &[]);
                        rp.set_vertex_buffer(0, self.instance_buffer.slice(..));
                        rp.draw(0..4, range.clone());
                    }
                    Step::Sample {
                        pipe,
                        uniform,
                        source,
                    } => {
                        rp.set_pipeline(match pipe {
                            Pipe::Composite => &self.composite,
                            Pipe::Blur => &self.blur,
                        });
                        rp.set_bind_group(0, &self.uniform_group, &[*uniform]);
                        rp.set_bind_group(1, &groups[source], &[]);
                        rp.draw(0..4, 0..1);
                    }
                }
            }
        }
        self.queue.submit([encoder.finish()]);

        self.stats = FrameStats {
            passes: plan.passes.len(),
            instances: plan.instances.len(),
            layers_drawn: plan.layers.len(),
        };
        self.layers.retain(|_, l| std::mem::take(&mut l.used));
    }

    /// Reads back the last frame drawn by [`Self::render`].
    pub fn read_frame(&self) -> Image {
        let root = self.root.as_ref().expect("a frame has been rendered");
        let (w, h) = (root.width, root.height);
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("topxui readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &root.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the GPU finished the readback");
        let data = slice
            .get_mapped_range()
            .expect("the readback buffer is mapped");
        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * row) as usize;
            for px in data[start..start + (w * 4) as usize].chunks_exact(4) {
                if bgra {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                } else {
                    rgba.extend_from_slice(px);
                }
            }
        }
        Image {
            width: w,
            height: h,
            rgba,
        }
    }

    fn upload_glyph(&self, g: &GlyphUpload) {
        let (texture, bytes) = match g.kind {
            AtlasKind::Mask => (&self.mask_atlas, 1),
            AtlasKind::Color => (&self.color_atlas, 4),
        };
        if g.width == 0 || g.height == 0 {
            return;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: g.x,
                    y: g.y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &g.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(g.width * bytes),
                rows_per_image: Some(g.height),
            },
            wgpu::Extent3d {
                width: g.width,
                height: g.height,
                depth_or_array_layers: 1,
            },
        );
    }

    fn view_of<'a>(
        &'a self,
        t: Tex,
        output: Option<&'a wgpu::TextureView>,
    ) -> &'a wgpu::TextureView {
        match t {
            Tex::Root => &self.root.as_ref().expect("root target").view,
            Tex::Layer(id) => &self.layers[&id].target.view,
            Tex::Scratch(i) => &self.scratch[i].view,
            Tex::Output => output.expect("an output view"),
        }
    }

    fn texture_group(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("topxui texture"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    fn prepare_targets(&mut self, scene: &Scene, plan: &Plan) {
        let (w, h) = (scene.width.max(1), scene.height.max(1));
        if self
            .root
            .as_ref()
            .is_none_or(|r| r.width != w || r.height != h)
        {
            self.root = Some(target(&self.device, self.format, w, h, "topxui root"));
        }
        for (id, w, h, version) in &plan.layers {
            let entry = self.layers.entry(*id);
            let layer = entry.or_insert_with(|| LayerTexture {
                target: target(&self.device, self.format, *w, *h, "topxui layer"),
                version: *version,
                used: true,
            });
            if layer.target.width != *w || layer.target.height != *h {
                layer.target = target(&self.device, self.format, *w, *h, "topxui layer");
            }
            layer.version = *version;
        }
        for (i, (w, h)) in plan.scratch.iter().enumerate() {
            if self
                .scratch
                .get(i)
                .is_none_or(|s| s.width != *w || s.height != *h)
            {
                let t = target(&self.device, self.format, *w, *h, "topxui scratch");
                if i < self.scratch.len() {
                    self.scratch[i] = t;
                } else {
                    self.scratch.push(t);
                }
            }
        }
        for pass in &plan.passes {
            if let Tex::Layer(id) = pass.target
                && let Some(l) = self.layers.get_mut(&id)
            {
                l.used = true;
            }
            for step in &pass.steps {
                if let Step::Sample {
                    source: Tex::Layer(id),
                    ..
                } = step
                    && let Some(l) = self.layers.get_mut(id)
                {
                    l.used = true;
                }
            }
        }
    }

    fn upload(&mut self, plan: &Plan) {
        let instance_bytes = bytemuck::cast_slice::<Instance, u8>(&plan.instances);
        if instance_bytes.len() as u64 > self.instance_buffer.size() {
            let count = plan.instances.len().next_power_of_two();
            self.instance_buffer = instance_buffer(&self.device, count);
        }
        if !instance_bytes.is_empty() {
            self.queue
                .write_buffer(&self.instance_buffer, 0, instance_bytes);
        }
        if plan.uniforms.len() as u64 > self.uniform_buffer.size() {
            let size = (plan.uniforms.len() as u64).next_power_of_two();
            self.uniform_buffer = uniform_buffer(&self.device, size);
            self.uniform_group = uniform_group(
                &self.device,
                &self.uniform_layout,
                &self.uniform_buffer,
                self.slot,
            );
        }
        if !plan.uniforms.is_empty() {
            self.queue
                .write_buffer(&self.uniform_buffer, 0, &plan.uniforms);
        }
    }
}

struct Planner<'a> {
    scene: &'a Scene,
    cached: &'a HashMap<u64, (u64, u32, u32)>,
    slot: usize,
    plan: Plan,
}

impl<'a> Planner<'a> {
    fn new(scene: &'a Scene, cached: &'a HashMap<u64, (u64, u32, u32)>, slot: usize) -> Self {
        Self {
            scene,
            cached,
            slot,
            plan: Plan::default(),
        }
    }

    fn frame(&mut self) {
        self.prepare_isolated_children(0);
        let mut pass = Pass {
            target: Tex::Root,
            clear: Some(self.scene.clear),
            steps: Vec::new(),
        };
        self.emit(0, Point::ZERO, None, Tex::Root, &mut pass);
        self.plan.passes.push(pass);
    }

    fn output(&mut self) {
        let (w, h) = (self.scene.width as f32, self.scene.height as f32);
        let u = CompositeUniform {
            viewport: [w, h],
            size: [w, h],
            m0: [1.0, 0.0, 0.0, 1.0],
            m1: [0.0; 4],
            src_uv: [0.0, 0.0, 1.0, 1.0],
            mask_rect: [0.0, 0.0, w, h],
            mask_radii: [0.0; 4],
            clip_rect: NO_CLIP.0,
            clip_radii: NO_CLIP.1,
            opacity: [1.0; 4],
        };
        let uniform = self.uniform(&u);
        self.plan.passes.push(Pass {
            target: Tex::Output,
            clear: Some(Color::TRANSPARENT),
            steps: vec![Step::Sample {
                pipe: Pipe::Composite,
                uniform,
                source: Tex::Root,
            }],
        });
    }

    fn uniform<T: Pod>(&mut self, value: &T) -> u32 {
        let offset = self.plan.uniforms.len();
        self.plan
            .uniforms
            .extend_from_slice(bytemuck::bytes_of(value));
        self.plan.uniforms.resize(offset + self.slot, 0);
        offset as u32
    }

    fn target_size(&self, t: Tex) -> (f32, f32) {
        match t {
            Tex::Root | Tex::Output => (self.scene.width as f32, self.scene.height as f32),
            Tex::Layer(id) => {
                let (_, w, h, _) = self
                    .plan
                    .layers
                    .iter()
                    .find(|l| l.0 == id)
                    .expect("planned layer");
                (*w as f32, *h as f32)
            }
            Tex::Scratch(i) => {
                let (w, h) = self.plan.scratch[i];
                (w as f32, h as f32)
            }
        }
    }

    fn prepare_isolated_children(&mut self, index: usize) {
        let scene = self.scene;
        for child in &scene.layers[index].children {
            if scene.layers[child.index].is_isolated() {
                self.ensure_layer(child.index);
            } else {
                self.prepare_isolated_children(child.index);
            }
        }
    }

    fn ensure_layer(&mut self, index: usize) {
        let layer = &self.scene.layers[index];
        let (w, h) = texture_size(layer);
        if self.plan.layers.iter().any(|l| l.0 == layer.id) {
            return;
        }
        let fresh = self.cached.get(&layer.id) == Some(&(layer.version, w, h));
        if fresh {
            return;
        }
        self.plan.layers.push((layer.id, w, h, layer.version));
        self.prepare_isolated_children(index);
        let target = Tex::Layer(layer.id);
        let mut pass = Pass {
            target,
            clear: Some(Color::TRANSPARENT),
            steps: Vec::new(),
        };
        self.emit(index, Point::ZERO, None, target, &mut pass);
        self.plan.passes.push(pass);
    }

    fn emit(
        &mut self,
        index: usize,
        offset: Point,
        clip: Option<RoundedRect>,
        target: Tex,
        pass: &mut Pass,
    ) {
        let scene = self.scene;
        let layer = &scene.layers[index];
        let mut drawn = 0;
        for child in &layer.children {
            let after = child.after.min(layer.instances.len());
            self.quads(layer, drawn..after, offset, clip, target, pass);
            drawn = drawn.max(after);

            let c = &scene.layers[child.index];
            let origin = offset + c.origin;
            let c_clip = combine(clip, c.clip.map(|cl| cl.translate(offset)));
            if c.is_isolated() {
                if c.backdrop_blur > 0.0 {
                    self.backdrop(c, origin, c_clip, target, pass);
                }
                self.composite(c, origin, c_clip, target, pass);
            } else {
                let origin = origin.offset(c.transform.tx, c.transform.ty);
                let own = (!c.radii.is_zero())
                    .then(|| RoundedRect::new(Rect::from_origin_size(origin, c.size), c.radii));
                self.emit(child.index, origin, combine(c_clip, own), target, pass);
            }
        }
        self.quads(
            layer,
            drawn..layer.instances.len(),
            offset,
            clip,
            target,
            pass,
        );
    }

    fn quads(
        &mut self,
        layer: &SceneLayer,
        range: Range<usize>,
        offset: Point,
        clip: Option<RoundedRect>,
        target: Tex,
        pass: &mut Pass,
    ) {
        if range.is_empty() {
            return;
        }
        let start = self.plan.instances.len() as u32;
        self.plan
            .instances
            .extend_from_slice(&layer.instances[range]);
        let end = self.plan.instances.len() as u32;
        let (w, h) = self.target_size(target);
        let (clip_rect, clip_radii) = clip_arrays(clip);
        let uniform = self.uniform(&QuadUniform {
            viewport: [w, h],
            offset: [offset.x, offset.y],
            clip_rect,
            clip_radii,
        });
        pass.steps.push(Step::Quads {
            uniform,
            range: start..end,
        });
    }

    fn composite(
        &mut self,
        layer: &SceneLayer,
        origin: Point,
        clip: Option<RoundedRect>,
        target: Tex,
        pass: &mut Pass,
    ) {
        let (vw, vh) = self.target_size(target);
        let (tw, th) = texture_size(layer);
        let m = layer.transform.then(Affine::translate(origin.x, origin.y));
        let (clip_rect, clip_radii) = clip_arrays(clip);
        let size = [layer.size.w, layer.size.h];
        let uniform = self.uniform(&CompositeUniform {
            viewport: [vw, vh],
            size,
            m0: [m.a, m.b, m.c, m.d],
            m1: [m.tx, m.ty, 0.0, 0.0],
            src_uv: [0.0, 0.0, layer.size.w / tw as f32, layer.size.h / th as f32],
            mask_rect: [0.0, 0.0, size[0], size[1]],
            mask_radii: layer.radii.to_array(),
            clip_rect,
            clip_radii,
            opacity: [layer.opacity.clamp(0.0, 1.0); 4],
        });
        pass.steps.push(Step::Sample {
            pipe: Pipe::Composite,
            uniform,
            source: Tex::Layer(layer.id),
        });
    }

    /// Blurs what the target holds behind `layer` and draws it back inside the layer's
    /// rounded bounds: downsample, a horizontal and a vertical Gaussian pass, then upsample.
    fn backdrop(
        &mut self,
        layer: &SceneLayer,
        origin: Point,
        clip: Option<RoundedRect>,
        target: Tex,
        pass: &mut Pass,
    ) {
        let (tw, th) = self.target_size(target);
        let sigma = layer.backdrop_blur;
        let shape = layer.backdrop_shape.unwrap_or(RoundedRect::new(
            Rect::from_origin_size(Point::ZERO, layer.size),
            layer.radii,
        ));
        let bounds = shape.rect.translate(origin);
        let region = bounds
            .outset((3.0 * sigma).ceil())
            .intersect(&Rect::new(0.0, 0.0, tw, th))
            .round_out();
        if region.is_empty() {
            return;
        }
        let k = (sigma / 2.0).floor().clamp(1.0, 8.0);
        let (sw, sh) = (
            ((region.w / k).ceil() as u32).max(1),
            ((region.h / k).ceil() as u32).max(1),
        );
        let a = self.scratch(sw, sh);
        let b = self.scratch(sw, sh);
        let s_sigma = sigma / k;
        let taps = (3.0 * s_sigma).ceil().min(MAX_BLUR_TAPS);

        let before = std::mem::replace(
            pass,
            Pass {
                target,
                clear: None,
                steps: Vec::new(),
            },
        );
        self.plan.passes.push(before);

        let down = self.uniform(&BlurUniform {
            src_uv: [region.x / tw, region.y / th, region.w / tw, region.h / th],
            texel: [0.0, 0.0],
            sigma: 1.0,
            taps: 0.0,
        });
        let across = self.uniform(&BlurUniform {
            src_uv: [0.0, 0.0, 1.0, 1.0],
            texel: [1.0 / sw as f32, 0.0],
            sigma: s_sigma,
            taps,
        });
        let up_down = self.uniform(&BlurUniform {
            src_uv: [0.0, 0.0, 1.0, 1.0],
            texel: [0.0, 1.0 / sh as f32],
            sigma: s_sigma,
            taps,
        });
        for (dst, src, uniform) in [
            (a, target, down),
            (b, Tex::Scratch(a), across),
            (a, Tex::Scratch(b), up_down),
        ] {
            self.plan.passes.push(Pass {
                target: Tex::Scratch(dst),
                clear: Some(Color::TRANSPARENT),
                steps: vec![Step::Sample {
                    pipe: Pipe::Blur,
                    uniform,
                    source: src,
                }],
            });
        }

        let (clip_rect, clip_radii) = clip_arrays(clip);
        let uniform = self.uniform(&CompositeUniform {
            viewport: [tw, th],
            size: [region.w, region.h],
            m0: [1.0, 0.0, 0.0, 1.0],
            m1: [region.x, region.y, 0.0, 0.0],
            src_uv: [0.0, 0.0, 1.0, 1.0],
            mask_rect: [bounds.x - region.x, bounds.y - region.y, bounds.w, bounds.h],
            mask_radii: shape.radii.to_array(),
            clip_rect,
            clip_radii,
            opacity: [1.0; 4],
        });
        pass.steps.push(Step::Sample {
            pipe: Pipe::Composite,
            uniform,
            source: Tex::Scratch(a),
        });
    }

    fn scratch(&mut self, w: u32, h: u32) -> usize {
        self.plan.scratch.push((w, h));
        self.plan.scratch.len() - 1
    }
}

fn texture_size(layer: &SceneLayer) -> (u32, u32) {
    (
        (layer.size.w.ceil() as u32).max(1),
        (layer.size.h.ceil() as u32).max(1),
    )
}

fn combine(a: Option<RoundedRect>, b: Option<RoundedRect>) -> Option<RoundedRect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.intersect(&b)),
        (a, None) => a,
        (None, b) => b,
    }
}

fn clip_arrays(clip: Option<RoundedRect>) -> ([f32; 4], [f32; 4]) {
    match clip {
        Some(c) => {
            let r = c.rect;
            ([r.x, r.y, r.w.max(0.0), r.h.max(0.0)], c.radii.to_array())
        }
        None => NO_CLIP,
    }
}

fn pipeline(
    device: &wgpu::Device,
    name: &str,
    source: &str,
    layout: &wgpu::PipelineLayout,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(name),
        source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{source}").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    w: u32,
    h: u32,
    label: &str,
) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    Target {
        texture,
        view,
        width: w,
        height: h,
    }
}

fn atlas(device: &wgpu::Device, format: wgpu::TextureFormat, label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: ATLAS_SIZE,
            height: ATLAS_SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn uniform_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("topxui uniforms"),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn uniform_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    slot: usize,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("topxui uniforms"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: NonZeroU64::new(slot as u64),
            }),
        }],
    })
}

fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("topxui instances"),
        size: (count.max(1) * size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
