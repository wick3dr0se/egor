use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::fmt;

use wgpu::{
    Color, CommandEncoder, Device, Extent3d, LoadOp, Operations, Queue, RenderPass,
    RenderPassColorAttachment, RenderPassDepthStencilAttachment, RenderPassDescriptor, StoreOp,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
};

/// The name a resource or pass is addressed by in the frame graph
pub type Name = &'static str;

/// The color resource egor's 2D layer writes, and hooks draw over
pub const CANVAS: Name = "canvas";
/// The final color resource presented to the screen or offscreen target
pub const FRAME: Name = "frame";

/// Where a graph resource gets its width and height
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    /// The frame target's physical size
    Target,
    /// A fixed size in pixels
    Fixed { width: u32, height: u32 },
}

impl Extent {
    fn resolve(self, target: (u32, u32)) -> (u32, u32) {
        match self {
            Self::Target => (target.0.max(1), target.1.max(1)),
            Self::Fixed { width, height } => (width.max(1), height.max(1)),
        }
    }
}

/// Whether a graph resource is a color or depth texture
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    /// Color attachment and possibly sampled texture
    Color,
    /// Depth attachment and possibly sampled texture
    Depth,
}

/// Descriptor for a color or depth graph resource
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceDesc {
    /// Resource kind
    pub kind: ResourceKind,
    /// Texture format the resource is stored in
    pub format: TextureFormat,
    /// Resource dimensions
    pub extent: Extent,
    /// MSAA sample count
    pub samples: u32,
}

impl ResourceDesc {
    /// A color resource sized to the frame target
    pub fn color(format: TextureFormat, samples: u32) -> Self {
        Self {
            kind: ResourceKind::Color,
            format,
            extent: Extent::Target,
            samples,
        }
    }

    /// A depth resource sized to the frame target
    pub fn depth(format: TextureFormat, samples: u32) -> Self {
        Self {
            kind: ResourceKind::Depth,
            format,
            extent: Extent::Target,
            samples,
        }
    }

    /// Use a fixed pixel size instead of the frame target size
    pub fn fixed(mut self, width: u32, height: u32) -> Self {
        self.extent = Extent::Fixed { width, height };
        self
    }
}

/// How a color attachment is initialized when a pass begins
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorLoad {
    /// Keep the resource's existing texels
    Load,
    /// Clear to this color before drawing
    Clear([f64; 4]),
}

#[derive(Clone, Debug)]
struct ColorAttachment {
    resource: Name,
    load: ColorLoad,
}

/// One render pass in the frame graph
#[derive(Clone, Debug)]
pub struct PassDesc {
    /// The pass name a hook matches in its render callback
    pub name: Name,
    colors: Vec<ColorAttachment>,
    depth: Option<Name>,
    reads: Vec<Name>,
}

impl PassDesc {
    /// Start a pass descriptor with `name`
    pub fn new(name: Name) -> Self {
        Self {
            name,
            colors: Vec::new(),
            depth: None,
            reads: Vec::new(),
        }
    }

    /// Write a color resource
    pub fn color(mut self, resource: Name, load: ColorLoad) -> Self {
        self.colors.push(ColorAttachment { resource, load });
        self
    }

    /// Write and clear a depth resource
    pub fn depth(mut self, resource: Name) -> Self {
        self.depth = Some(resource);
        self
    }

    /// Sample a resource written by an earlier pass
    pub fn read(mut self, resource: Name) -> Self {
        self.reads.push(resource);
        self
    }
}

/// Why a frame graph could not be built
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    /// Two resources share a name, or a built-in name was reused
    DuplicateResource(Name),
    /// Two passes share a name
    DuplicatePass(Name),
    /// A pass named a resource that is not in the graph
    UnknownResource(Name),
    /// A pass used a color resource as depth, or depth as color
    WrongResourceKind {
        /// Resource name
        name: Name,
        /// What the pass needed
        expected: &'static str,
    },
    /// A pass read and wrote the same resource
    ReadWriteConflict {
        /// Pass name
        pass: Name,
        /// Resource name
        resource: Name,
    },
    /// The final target was read as a texture
    ExternalRead(Name),
    /// A pass read a multisampled depth resource
    SampledMultisampledDepth(Name),
    /// A resource was read without any pass writing it
    UnwrittenResource(Name),
    /// Nothing wrote the final output resource
    MissingOutput(Name),
    /// Pass dependencies form a loop
    Cycle,
    /// A resource has an invalid sample count
    InvalidSamples(u32),
    /// One pass listed the same color resource twice
    DuplicateAttachment(Name),
    /// A pass has no color or depth attachments
    EmptyPass(Name),
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateResource(name) => write!(f, "resource `{name}` already exists"),
            Self::DuplicatePass(name) => write!(f, "pass `{name}` already exists"),
            Self::UnknownResource(name) => write!(f, "resource `{name}` is not in the graph"),
            Self::WrongResourceKind { name, expected } => {
                write!(f, "resource `{name}` is not a {expected} resource")
            }
            Self::ReadWriteConflict { pass, resource } => {
                write!(f, "pass `{pass}` both reads and writes `{resource}`")
            }
            Self::ExternalRead(name) => {
                write!(
                    f,
                    "resource `{name}` is the final target and cannot be sampled"
                )
            }
            Self::SampledMultisampledDepth(name) => {
                write!(
                    f,
                    "depth resource `{name}` is multisampled and cannot be sampled"
                )
            }
            Self::UnwrittenResource(name) => {
                write!(f, "resource `{name}` is read but no pass writes it")
            }
            Self::MissingOutput(name) => write!(f, "resource `{name}` is never written"),
            Self::Cycle => write!(f, "pass dependencies form a cycle"),
            Self::InvalidSamples(samples) => {
                write!(f, "sample count {samples} is not a positive power of two")
            }
            Self::DuplicateAttachment(name) => {
                write!(f, "pass lists color resource `{name}` more than once")
            }
            Self::EmptyPass(name) => write!(f, "pass `{name}` has no attachments"),
        }
    }
}

impl std::error::Error for GraphError {}

struct ResourceDef {
    name: Name,
    desc: ResourceDesc,
    external: bool,
}

/// Builds one frame's pass graph
///
/// Resources are named and declared up front. Passes declare the resources they write
/// and sample; the graph orders them so every writer runs before a reader and writers
/// to the same resource run in registration order. A resource cannot be both read and
/// written by one pass; use separate resources for ping-pong effects.
///
/// [`CANVAS`] and [`FRAME`] start in every graph. `CANVAS` aliases `FRAME` unless a pass
/// samples it, so a 2D-only graph allocates no extra target. The first managed pass
/// writing `CANVAS` clears it with the graph's clear color when it declares
/// [`ColorLoad::Load`]; later writers load the result. A pass writing `FRAME` owns
/// initializing it, usually with [`ColorLoad::Clear`].
pub struct PassGraph {
    target_format: TextureFormat,
    target_size: (u32, u32),
    target_samples: u32,
    clear: [f64; 4],
    resources: Vec<ResourceDef>,
    passes: Vec<PassDesc>,
    error: Option<GraphError>,
}

impl PassGraph {
    /// Start a graph for a frame target with format, physical size, sample count and clear color
    pub fn new(format: TextureFormat, size: (u32, u32), samples: u32, clear: [f64; 4]) -> Self {
        let mut graph = Self {
            target_format: format,
            target_size: (size.0.max(1), size.1.max(1)),
            target_samples: samples,
            clear,
            resources: Vec::new(),
            passes: Vec::new(),
            error: None,
        };
        graph.resources.push(ResourceDef {
            name: CANVAS,
            desc: ResourceDesc::color(format, samples),
            external: false,
        });
        graph.resources.push(ResourceDef {
            name: FRAME,
            desc: ResourceDesc::color(format, samples),
            external: true,
        });
        graph
    }

    /// Target sample count
    pub fn target_samples(&self) -> u32 {
        self.target_samples
    }

    /// The app's current clear color
    pub fn clear(&self) -> [f64; 4] {
        self.clear
    }

    /// Register a color or depth resource
    pub fn resource(&mut self, name: Name, desc: ResourceDesc) {
        if self.error.is_some() {
            return;
        }
        let samples = desc.samples;
        if samples == 0 || !samples.is_power_of_two() {
            self.error = Some(GraphError::InvalidSamples(samples));
            return;
        }
        if self.resources.iter().any(|resource| resource.name == name) {
            self.error = Some(GraphError::DuplicateResource(name));
            return;
        }
        self.resources.push(ResourceDef {
            name,
            desc,
            external: false,
        });
    }

    fn find_resource(&self, name: Name) -> Option<&ResourceDef> {
        self.resources.iter().find(|resource| resource.name == name)
    }

    /// Register a pass; invalid descriptions are reported by [`Self::compile`]
    pub fn pass(&mut self, desc: PassDesc) {
        if self.error.is_some() {
            return;
        }
        if self.passes.iter().any(|pass| pass.name == desc.name) {
            self.error = Some(GraphError::DuplicatePass(desc.name));
            return;
        }
        if desc.colors.is_empty() && desc.depth.is_none() {
            self.error = Some(GraphError::EmptyPass(desc.name));
            return;
        }
        for (index, attachment) in desc.colors.iter().enumerate() {
            if desc.colors[..index]
                .iter()
                .any(|other| other.resource == attachment.resource)
            {
                self.error = Some(GraphError::DuplicateAttachment(attachment.resource));
                return;
            }
            match self.find_resource(attachment.resource) {
                None => {
                    self.error = Some(GraphError::UnknownResource(attachment.resource));
                    return;
                }
                Some(resource) if resource.desc.kind != ResourceKind::Color => {
                    self.error = Some(GraphError::WrongResourceKind {
                        name: attachment.resource,
                        expected: "color",
                    });
                    return;
                }
                Some(_) => {}
            }
        }
        if let Some(depth) = desc.depth {
            match self.find_resource(depth) {
                None => {
                    self.error = Some(GraphError::UnknownResource(depth));
                    return;
                }
                Some(resource) if resource.desc.kind != ResourceKind::Depth => {
                    self.error = Some(GraphError::WrongResourceKind {
                        name: depth,
                        expected: "depth",
                    });
                    return;
                }
                Some(_) => {}
            }
        }
        for read in &desc.reads {
            match self.find_resource(read) {
                None => {
                    self.error = Some(GraphError::UnknownResource(read));
                    return;
                }
                Some(resource) if resource.external => {
                    self.error = Some(GraphError::ExternalRead(read));
                    return;
                }
                Some(resource)
                    if resource.desc.kind == ResourceKind::Depth && resource.desc.samples != 1 =>
                {
                    self.error = Some(GraphError::SampledMultisampledDepth(read));
                    return;
                }
                Some(_) => {}
            }
            if desc
                .colors
                .iter()
                .any(|attachment| attachment.resource == *read)
                || desc.depth == Some(*read)
            {
                self.error = Some(GraphError::ReadWriteConflict {
                    pass: desc.name,
                    resource: read,
                });
                return;
            }
        }
        self.passes.push(desc);
    }

    /// Number of passes registered so far
    pub fn pass_count(&self) -> usize {
        self.passes.len()
    }

    /// Resolve resource aliases, order passes and return a compiled graph
    pub fn compile(&self) -> Result<CompiledGraph, GraphError> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let mut passes = self.passes.clone();
        let canvas_aliases_frame = !passes.iter().any(|pass| pass.reads.contains(&CANVAS));
        let canvas_target = if canvas_aliases_frame { FRAME } else { CANVAS };
        if let Some(attachment) = passes
            .iter_mut()
            .flat_map(|pass| &mut pass.colors)
            .find(|attachment| attachment.resource == canvas_target)
            && attachment.resource == CANVAS
            && matches!(attachment.load, ColorLoad::Load)
        {
            attachment.load = ColorLoad::Clear(self.clear);
        }
        let canonical = |name: Name| -> Name {
            if name == CANVAS && canvas_aliases_frame {
                FRAME
            } else {
                name
            }
        };

        let resources: Vec<CompiledResource> = self
            .resources
            .iter()
            .map(|resource| {
                let desc = resource.desc;
                CompiledResource {
                    name: resource.name,
                    desc,
                    external: resource.external,
                    alias: (resource.name == CANVAS && canvas_aliases_frame).then_some(FRAME),
                    size: desc.extent.resolve(self.target_size),
                }
            })
            .collect();

        let mut writes: BTreeMap<Name, Vec<usize>> = BTreeMap::new();
        let mut reads: BTreeMap<Name, Vec<usize>> = BTreeMap::new();
        for (index, pass) in passes.iter().enumerate() {
            for attachment in &pass.colors {
                writes
                    .entry(canonical(attachment.resource))
                    .or_default()
                    .push(index);
            }
            if let Some(depth) = pass.depth {
                writes.entry(canonical(depth)).or_default().push(index);
            }
            for read in &pass.reads {
                reads.entry(canonical(read)).or_default().push(index);
            }
        }

        let mut edges: Vec<(usize, usize)> = Vec::new();
        for writers in writes.values() {
            for pair in writers.windows(2) {
                edges.push((pair[0], pair[1]));
            }
        }
        for (name, readers) in &reads {
            let Some(writers) = writes.get(name) else {
                return Err(GraphError::UnwrittenResource(name));
            };
            let last = *writers.last().unwrap();
            for &reader in readers {
                if reader != last {
                    edges.push((last, reader));
                }
            }
        }
        if !writes.contains_key(FRAME) {
            return Err(GraphError::MissingOutput(FRAME));
        }

        edges.sort_unstable();
        edges.dedup();
        let count = passes.len();
        let mut adjacency = vec![Vec::new(); count];
        let mut indegree = vec![0usize; count];
        for (from, to) in edges {
            adjacency[from].push(to);
            indegree[to] += 1;
        }

        let mut ready: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
        for (index, degree) in indegree.iter().enumerate() {
            if *degree == 0 {
                ready.push(Reverse(index));
            }
        }
        let mut order = Vec::with_capacity(count);
        while let Some(Reverse(index)) = ready.pop() {
            order.push(index);
            for &next in &adjacency[index] {
                indegree[next] -= 1;
                if indegree[next] == 0 {
                    ready.push(Reverse(next));
                }
            }
        }
        if order.len() != count {
            return Err(GraphError::Cycle);
        }

        Ok(CompiledGraph {
            format: self.target_format,
            size: self.target_size,
            samples: self.target_samples,
            resources,
            passes,
            order,
        })
    }
}

/// A graph resource after sizes and aliases are resolved
#[derive(Clone, Copy, Debug)]
pub struct CompiledResource {
    /// Resource name
    pub name: Name,
    /// Resource descriptor
    pub desc: ResourceDesc,
    /// Whether the resource is supplied by the frame target rather than allocated
    pub external: bool,
    /// Resource name this one aliases instead of allocating its own texture
    pub alias: Option<Name>,
    /// Resolved dimensions in pixels
    pub size: (u32, u32),
}

/// An ordered, executable frame graph
#[derive(Clone, Debug)]
pub struct CompiledGraph {
    format: TextureFormat,
    size: (u32, u32),
    samples: u32,
    resources: Vec<CompiledResource>,
    passes: Vec<PassDesc>,
    order: Vec<usize>,
}

impl CompiledGraph {
    /// All declared resources
    pub fn resources(&self) -> &[CompiledResource] {
        &self.resources
    }

    /// Open and encode every pass in order, dispatching each to `handler`
    pub fn execute<P: PassHandler>(
        &self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        resources: &GraphResources,
        handler: &mut P,
    ) {
        for &id in &self.order {
            let desc = &self.passes[id];

            let color_attachments: Vec<Option<RenderPassColorAttachment<'_>>> = desc
                .colors
                .iter()
                .map(|attachment| {
                    let views = resources.view(attachment.resource).unwrap();
                    Some(RenderPassColorAttachment {
                        view: &views.attachment,
                        depth_slice: None,
                        resolve_target: views.resolve.as_ref(),
                        ops: Operations {
                            load: match attachment.load {
                                ColorLoad::Load => LoadOp::Load,
                                ColorLoad::Clear([r, g, b, a]) => {
                                    LoadOp::Clear(Color { r, g, b, a })
                                }
                            },
                            store: StoreOp::Store,
                        },
                    })
                })
                .collect();
            let depth_attachment = desc.depth.map(|resource| {
                let views = resources.view(resource).unwrap();
                RenderPassDepthStencilAttachment {
                    view: &views.attachment,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.0),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }
            });
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(desc.name),
                color_attachments: &color_attachments,
                depth_stencil_attachment: depth_attachment,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut ctx = PassContext {
                device,
                queue,
                format: self.format,
                size: self.size,
                samples: self.samples,
                pass: &mut pass,
                reads: &desc.reads,
                resources,
            };
            handler.render(id, desc, &mut ctx);
        }
    }
}

/// Dispatches graph passes to the renderer and hooks that encode them
pub trait PassHandler {
    /// Encode one managed pass
    fn render(&mut self, pass_id: usize, pass: &PassDesc, ctx: &mut PassContext<'_, '_>);
}

/// Cloned resource views indexed by graph resource name
#[derive(Default)]
pub struct GraphResources {
    resources: Vec<(Name, ResourceViews)>,
}

impl GraphResources {
    /// Create an empty resource table
    pub fn new() -> Self {
        Self::default()
    }

    /// Add views for a graph resource
    pub fn insert(&mut self, name: Name, views: ResourceViews) {
        if let Some((_, existing)) = self
            .resources
            .iter_mut()
            .find(|(resource, _)| *resource == name)
        {
            *existing = views;
        } else {
            self.resources.push((name, views));
        }
    }

    /// Views for a graph resource
    pub fn view(&self, name: Name) -> Option<&ResourceViews> {
        self.resources
            .iter()
            .find(|(resource, _)| *resource == name)
            .map(|(_, views)| views)
    }
}

/// GPU views for one graph resource
#[derive(Clone)]
pub struct ResourceViews {
    /// Attachment view, multisampled when `samples > 1`
    pub attachment: TextureView,
    /// Resolve target for a multisampled attachment
    pub resolve: Option<TextureView>,
    /// Single-sampled view a later pass can bind as a texture
    pub sample: TextureView,
}

impl ResourceViews {
    /// Views for an externally owned target such as the backbuffer
    pub fn external(view: TextureView, resolve: Option<TextureView>) -> Self {
        let sample = resolve.clone().unwrap_or_else(|| view.clone());
        Self {
            attachment: view,
            resolve,
            sample,
        }
    }
}

struct CachedResource {
    name: Name,
    desc: ResourceDesc,
    size: (u32, u32),
    views: ResourceViews,
}

/// Allocated textures backing graph resources, reused across frames
#[derive(Default)]
pub struct GraphCache {
    resources: Vec<CachedResource>,
}

impl GraphCache {
    /// Create an empty cache
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep or create the textures the compiled graph needs and drop unused ones
    pub fn sync(&mut self, device: &Device, graph: &CompiledGraph) {
        let mut old = std::mem::take(&mut self.resources);
        let mut next = Vec::with_capacity(graph.resources().len());
        for resource in graph.resources() {
            if resource.external || resource.alias.is_some() {
                continue;
            }
            let existing = old
                .iter()
                .position(|cached| {
                    cached.name == resource.name
                        && cached.desc == resource.desc
                        && cached.size == resource.size
                })
                .map(|index| old.swap_remove(index));
            let cached = existing.unwrap_or_else(|| CachedResource {
                name: resource.name,
                desc: resource.desc,
                size: resource.size,
                views: allocate_resource(device, resource),
            });
            next.push(cached);
        }
        self.resources = next;
    }

    /// Cloned views for a resource allocated by [`Self::sync`]
    pub fn views(&self, name: Name) -> Option<ResourceViews> {
        self.resources
            .iter()
            .find(|resource| resource.name == name)
            .map(|resource| resource.views.clone())
    }
}

fn allocate_resource(device: &Device, resource: &CompiledResource) -> ResourceViews {
    let size = Extent3d {
        width: resource.size.0,
        height: resource.size.1,
        depth_or_array_layers: 1,
    };
    let desc = resource.desc;
    let format = desc.format;
    let samples = desc.samples.max(1);
    let texture = |label: &str, sample_count: u32, usage: TextureUsages| {
        device.create_texture(&TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count,
            dimension: TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    match desc.kind {
        ResourceKind::Depth => {
            let usage = if samples == 1 {
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING
            } else {
                TextureUsages::RENDER_ATTACHMENT
            };
            let texture = texture(resource.name, samples, usage);
            let view = texture.create_view(&Default::default());
            ResourceViews {
                attachment: view.clone(),
                resolve: None,
                sample: view,
            }
        }
        ResourceKind::Color if samples > 1 => {
            let msaa = texture(resource.name, samples, TextureUsages::RENDER_ATTACHMENT);
            let attachment = msaa.create_view(&Default::default());
            let resolve = texture(
                resource.name,
                1,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            );
            let resolve = resolve.create_view(&Default::default());
            ResourceViews {
                attachment,
                resolve: Some(resolve.clone()),
                sample: resolve,
            }
        }
        ResourceKind::Color => {
            let texture = texture(
                resource.name,
                1,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            );
            let view = texture.create_view(&Default::default());
            ResourceViews {
                attachment: view.clone(),
                resolve: None,
                sample: view,
            }
        }
    }
}

/// GPU state and input views available while encoding a managed pass
pub struct PassContext<'a, 'p> {
    /// Device that owns the frame
    pub device: &'a Device,
    /// Queue commands are written to
    pub queue: &'a Queue,
    /// Target texture format
    pub format: TextureFormat,
    /// Target physical size
    pub size: (u32, u32),
    /// Target sample count
    pub samples: u32,
    /// The managed render pass the hook encodes into
    pub pass: &'a mut RenderPass<'p>,
    reads: &'a [Name],
    resources: &'a GraphResources,
}

impl PassContext<'_, '_> {
    /// A sampled input declared with [`PassDesc::read`]
    pub fn input(&self, name: &str) -> Option<&TextureView> {
        let read = self.reads.iter().copied().find(|read| *read == name)?;
        self.resources.view(read).map(|views| &views.sample)
    }
}
