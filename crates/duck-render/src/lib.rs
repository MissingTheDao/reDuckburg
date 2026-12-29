//! Draws the game's draw list at any size and shape.
//!
//! [`frame`] decides where and in which order; this file only hands the result to the GPU. The rules (blending, what is
//! fogged, the limits) are those of the original's Direct3D driver.

pub mod figure_shadows;
pub mod frame;
mod mips;
mod rims;

use duck_seam::Texture;
use figure_shadows::Shadows;
use duck_settings::{Aspect, Filter, Resolution, Settings};
use frame::{Frame, Part, Place, Shape, State};
use osp_engine::draw::{Blend, Cull, DrawList, Fog, TextureId, Wrap};
use retro_wgpu::{
    wgpu, Address, AttrFormat, BlendEq, BlendFactor, BlendOperation, CompareFunction, DepthState, Face, FrontFace, Gpu, Indices,
    OutputSettings, PipelineState, ProgramDesc, ProgramDraw, ProgramId, Renderer, Sampler, ScaleFilter, ScaleMode,
    SceneSettings, Semantic, StencilFace, StencilOperation, StencilState, Target, TexFormat, TextureDesc, Topology, VertexLayout, Vertices,
};
use std::collections::HashMap;

/// Alpha a texel of a cut-out texture needs to be drawn.
const CUTOUT_ALPHA: f32 = 192.0 / 255.0;
/// The same for smooth edges, where the shape shall be as large as it was painted.
const HALF: f32 = 0.5;

const LOOK_BYTES: u32 = 64;
/// Of one [`frame::Corner`] on the graphics card.
const CORNER_BYTES: usize = 44;
/// Of the shader's `Figures`, without shadows and with them.
const NO_FIGURES_BYTES: u32 = 16;
const FIGURES_BYTES: u32 = 16 + (figure_shadows::MOST_ON_ONE * figure_shadows::NUMBERS * 4) as u32;

/// A texture on the graphics card.
struct Loaded {
    id: retro_wgpu::TextureId,
    /// Has holes and no other alpha.
    has_key: bool,
}

pub struct GameRenderer {
    /// The recording and presenting half; a window's presenter needs it.
    pub inner: Renderer,
    /// How much of its height and width a picture has before it is shown at its full size: 1, or less on weak graphics.
    pub part: f32,
    /// How the depth is emptied before the display: see [`empties_in_a_pass`].
    pub empties_in_a_pass: bool,
    /// For what is solid and for what has holes.
    plain: [ProgramId; 2],
    /// The same for what shadows of figures can fall on, and what draws the small pictures for it.
    shaded: [ProgramId; 2],
    small: ProgramId,
    /// Made when it is needed for the first time.
    small_pictures: Option<retro_wgpu::TextureId>,
    output: wgpu::TextureFormat,
    textures: HashMap<TextureId, Loaded>,
    settings: Settings,
}

/// Size the game is drawn at for a window, by the settings. Never narrower than the original's 4:3.
pub fn picture_size(window: (u32, u32), settings: &Settings) -> (u32, u32) {
    let (w, h) = (window.0.max(1) as f32, window.1.max(1) as f32);
    let aspect = match settings.aspect {
        Aspect::Original => 4.0 / 3.0,
        Aspect::Window => (w / h).max(4.0 / 3.0),
    };
    let lines = match settings.drawn_resolution() {
        Resolution::Original => 480.0,
        // So that 1072 lines are 2560x1072 and not one more: sizes in numbers are even.
        Resolution::Lines(n) => return (((n as f32 * aspect) as u32 / 2 * 2).max(1), n.max(1)),
        Resolution::Window => h.min(w / aspect).round(),
    };
    (((lines * aspect).round() as u32).max(1), (lines as u32).max(1))
}

/// Black takes the place of what is cut off at the sides. Never less than the original showed.
fn no_wider((w, h): (u32, u32), widest: Option<f32>) -> (u32, u32) {
    let most = widest.map_or(u32::MAX, |shape| (h as f32 * shape.max(4.0 / 3.0)).round() as u32);
    (w.min(most), h)
}

/// Before the display is drawn over the scene, the depth has to be emptied there. Written over by a triangle, AMD's cards kept old depth in some blocks of 8 x 8
/// pixels now and then, and the display had holes; it is their quick look at the depth of a whole block (with Mesa's `nohiz` there are none). Emptied in a pass
/// of its own it is always right. But graphics that share the memory of the computer write out the whole picture for that and read it back.
fn empties_in_a_pass(card: &wgpu::AdapterInfo) -> bool {
    const AMD: u32 = 0x1002;
    card.vendor == AMD || card.device_type != wgpu::DeviceType::IntegratedGpu
}

/// Never fewer lines than the original had, unless it has fewer already.
fn smaller((w, h): (u32, u32), part: f32) -> (u32, u32) {
    let lines = ((h as f32 * part).round() as u32).max(480).min(h);
    (((f64::from(w) * f64::from(lines) / f64::from(h)).round() as u32).max(1), lines)
}

impl GameRenderer {
    pub fn new(gpu: &Gpu, output: wgpu::TextureFormat, settings: &Settings) -> Result<Self, String> {
        let mut inner = Renderer::new(gpu, output, SceneSettings::default());
        let mut program = |label, wgsl: &str, layout: &[(Semantic, AttrFormat)], block_size, stages| {
            let layout = VertexLayout::packed(layout);
            let desc = ProgramDesc { label, wgsl, vertex_entry: "corner", fragment_entry: "pixel", layout, block_size, stages, instance_block_size: 0 };
            inner.create_program(gpu, &desc)
        };
        let corner = [
            (Semantic::PositionT, AttrFormat::F32x4),
            (Semantic::TexCoord(0), AttrFormat::F32x2),
            (Semantic::TexCoord(1), AttrFormat::F32x4),
            (Semantic::Color, AttrFormat::Unorm8x4),
        ];
        const HOLES: [&str; 2] = [include_str!("no_holes.wgsl"), include_str!("holes.wgsl")];
        let looks = figure_shadows::looks();
        let mut both = |label, shadows: &[&str], block, stages| -> Result<[ProgramId; 2], String> {
            let [solid, holed] = HOLES.map(|holes| [&[include_str!("shader.wgsl"), holes][..], shadows].concat().concat());
            Ok([program(label, &solid, &corner, block, stages)?, program(label, &holed, &corner, block, stages)?])
        };
        let plain = both("game", &[include_str!("no_shadows.wgsl")], LOOK_BYTES + NO_FIGURES_BYTES, 1)?;
        let shaded = both("game, with shadows", &[&looks, include_str!("figure_shadows.wgsl")], LOOK_BYTES + FIGURES_BYTES, 2)?;
        let small = program("figures from their light", include_str!("small_picture.wgsl"), &corner[..2], 16, 1)?;
        Ok(Self { inner, part: 1.0, empties_in_a_pass: empties_in_a_pass(&gpu.info), plain, shaded, small, small_pictures: None, output, textures: HashMap::new(), settings: settings.clone() })
    }

    pub fn change_settings(&mut self, settings: &Settings) {
        self.settings = settings.clone();
    }

    /// Adds or replaces a texture. Its holes are made by the settings of this moment.
    pub fn load(&mut self, gpu: &Gpu, id: TextureId, texture: &Texture) -> Result<(), String> {
        let texels = texture.width as usize * texture.height as usize;
        if texels == 0 || texture.rgba.len() != texels * 4 {
            return Err(format!("{id:?}: {}x{} with {} bytes", texture.width, texture.height, texture.rgba.len()));
        }
        let rgba = match texture.key {
            Some(key) => punch_holes(texture, key, self.settings.clean_edges),
            None => texture.rgba.clone(),
        };
        let has_key = texture.key.is_some();
        let desc = TextureDesc::new(texture.width, texture.height, TexFormat::Rgba8);
        let new = if has_key && self.settings.smooth_cutouts {
            let levels = mips::of_cut_out(rgba, texture.width as usize, texture.height as usize, HALF);
            let new = self.inner.create_texture(gpu, TextureDesc { mip_levels: levels.len() as u32, ..desc });
            for (level, texels) in levels.iter().enumerate() {
                self.inner.write_texture(gpu, new, level as u32, texels, None)?;
            }
            new
        } else {
            let new = self.inner.create_texture(gpu, TextureDesc { mip_levels: 0, ..desc });
            self.inner.write_texture(gpu, new, 0, &rgba, None)?;
            new
        };
        if let Some(old) = self.textures.insert(id, Loaded { id: new, has_key }) {
            self.inner.destroy_texture(old.id);
        }
        Ok(())
    }

    /// Forgets all textures, when a level ends.
    pub fn unload_all(&mut self) {
        for (_, texture) in self.textures.drain() {
            self.inner.destroy_texture(texture.id);
        }
    }

    /// Lets the graphics card do beforehand what would hold up the first pictures, and later ones that show something for
    /// the first time: takes in all textures and builds the pipelines for everything a material can ask for.
    pub fn prepare(&mut self, gpu: &Gpu, window: (u32, u32)) {
        // Three corners in one place: nothing to see.
        let nowhere = [0u8; 3 * CORNER_BYTES];
        self.start_scene(gpu, picture_size(window, &self.settings));
        self.inner.clear(Some([0.0, 0.0, 0.0, 1.0]), Some(0.0), None);
        self.cover(gpu, [0; 4], &pipeline(&State { depth_write: false, ..CLEARS }), 0);
        if !self.empties_in_a_pass {
            self.write_empty_depth(gpu);
        }
        for state in State::all().chain(self.filling()) {
            self.inner.draw_with_program(
                gpu,
                &ProgramDraw {
                    program: self.plain[usize::from(state.has_holes())],
                    topology: Topology::TriangleList,
                    vertices: Vertices::Slice(&nowhere),
                    indices: Indices::U32(&[0, 1, 2]),
                    range: None,
                    base_vertex: 0,
                    pipeline: &pipeline(&state),
                    stencil_reference: 0,
                    blend_constant: [0.0; 4],
                    textures: &[(None, sampler(state.wrap, self.settings.texture_filter))],
                    bones: None,
                    block: &[&[0; LOOK_BYTES as usize], &[0; NO_FIGURES_BYTES as usize]],
                    instance: None,
                },
            );
        }
        if self.settings.figure_shadows {
            self.prepare_shadows(gpu, &nowhere);
        }
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("prepare"),
            size: wgpu::Extent3d { width: window.0.max(1), height: window.1.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.output,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.inner.encode(gpu, &mut encoder, &target.create_view(&Default::default()), window);
        self.inner.end_frame();
        gpu.queue.submit([encoder.finish()]);
        // Whatever goes wrong here goes wrong again with the first picture, which reports it.
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// What a picture needs besides that is filled up at the sides.
    fn filling(&self) -> impl Iterator<Item = State> + use<> {
        let is_filled = self.settings.filled_sides && self.settings.aspect != Aspect::Original;
        is_filled.then(State::all_that_fill).into_iter().flatten()
    }

    /// The part of [`Self::prepare`] for shadows of figures.
    fn prepare_shadows(&mut self, gpu: &Gpu, nowhere: &[u8]) {
        let part = figure_shadows::Part { picture: 0, texture: None, corners: 0..3 };
        let corner = figure_shadows::SmallCorner { clip: [0.0, 0.0, 0.0, 1.0], uv: [0.0; 2] };
        self.draw_small_pictures(gpu, &Shadows { corners: vec![corner; 3], parts: vec![part], ..Shadows::default() });
        for state in State::all().chain(self.filling()).filter(|s| s.blend != Blend::Add) {
            self.inner.draw_with_program(
                gpu,
                &ProgramDraw {
                    program: self.shaded[usize::from(state.has_holes())],
                    topology: Topology::TriangleList,
                    vertices: Vertices::Slice(nowhere),
                    indices: Indices::U32(&[0, 1, 2]),
                    range: None,
                    base_vertex: 0,
                    pipeline: &pipeline(&state),
                    stencil_reference: 0,
                    blend_constant: [0.0; 4],
                    textures: &[(None, sampler(state.wrap, self.settings.texture_filter)), (self.small_pictures, Sampler::POINT_CLAMP)],
                    bones: None,
                    block: &[&[0; LOOK_BYTES as usize], &[0; FIGURES_BYTES as usize]],
                    instance: None,
                },
            );
        }
    }

    fn start_scene(&mut self, gpu: &Gpu, size: (u32, u32)) {
        self.inner.set_scene(
            gpu,
            SceneSettings { internal_size: Some(size), supersample: 1, msaa: self.settings.edge_samples },
        );
        self.inner.output = OutputSettings {
            mode: ScaleMode::Fit,
            filter: if self.settings.sharp_menus { ScaleFilter::SharpBilinear } else { ScaleFilter::Bilinear },
            ..Default::default()
        };
    }

    /// Records one picture for a window of the given size. Encoding and presenting is up to the caller.
    /// Returns how many see-through triangles the limit left out.
    ///
    /// # Panics
    /// If a material names a texture that was not loaded.
    pub fn draw(&mut self, gpu: &Gpu, list: &DrawList, window: (u32, u32)) -> usize {
        let size = smaller(no_wider(picture_size(window, &self.settings), list.widest), self.part);
        self.draw_sized(gpu, list, size, size.0 as f32 / size.1 as f32)
    }

    /// Like [`GameRenderer::draw`] at an exact size. The pixels may be other than square, as in the original's mode of
    /// 1280x1024: `aspect` is the shape the picture is meant to be seen in.
    pub fn draw_sized(&mut self, gpu: &Gpu, list: &DrawList, size: (u32, u32), aspect: f32) -> usize {
        self.start_scene(gpu, size);
        let shape = Shape {
            size,
            aspect,
            shifted_pixels: self.settings.shifted_pixels,
            smooth_cutouts: self.settings.smooth_cutouts,
            display_at_edges: self.settings.display_at_edges,
            sorted_limit: self.settings.sorted_triangles.count(),
        };
        let frame = frame::build(list, &shape);
        let vertices = vertex_bytes(&frame);
        // One buffer for all batches; freed at the end of the frame.
        let buffer = (!vertices.is_empty()).then(|| self.inner.create_vertex_buffer(gpu, &vertices));
        if let Some(shadows) = &frame.shadows {
            self.draw_small_pictures(gpu, shadows);
        }
        // The shader's `Figures`, for each choice of them.
        let mut chosen: HashMap<u32, Vec<u8>> = HashMap::new();
        // The picture begins with the colour of the first view, if that covers all of it. A card does this at once, without a shader.
        let first = frame.views.first().filter(|v| v.covers_all()).and_then(|v| v.clear);
        let [r, g, b] = first.map_or([0.0; 3], |[r, g, b, _]| [r, g, b].map(|c| f64::from(c) / 255.0));
        self.inner.clear(Some([r, g, b, 1.0]), Some(0.0), frame.has_marks.then_some(0));
        if let Some(middle) = frame.middle {
            self.mark_the_middle(gpu, middle, size);
        }
        for (number, view) in frame.views.iter().enumerate() {
            let whole = scissor(view.rect, size);
            if number > 0 || first.is_none() {
                // What was drawn before is done with its depth.
                if let Some(counts) = view.clear.map(|_| view.rect).or_else(|| frame.depth_counts_in(view)) {
                    if self.empties_in_a_pass {
                        self.inner.clear(None, Some(0.0), None);
                    } else {
                        self.inner.set_scissor(Some(within(scissor(counts, size), whole)));
                        self.write_empty_depth(gpu);
                    }
                }
                if let Some(color) = view.clear {
                    self.inner.set_scissor(Some(whole));
                    self.cover(gpu, color, &pipeline(&State { depth_write: false, ..CLEARS }), 0);
                }
            }
            self.inner.set_scissor(Some(whole));
            for batch in &view.batches {
                let texture = batch.state.texture.map(|id| {
                    self.textures.get(&id).unwrap_or_else(|| panic!("{id:?} is drawn but was never loaded"))
                });
                let has_key = texture.is_some_and(|t| t.has_key);
                let look = look(&batch.state, &frame.fogs, self.settings.smooth_fog, has_key);
                let texels = (texture.map(|t| t.id), sampler(batch.state.wrap, self.settings.texture_filter));
                let small_pictures = (self.small_pictures, Sampler::POINT_CLAMP);
                let holes = usize::from(batch.state.has_holes());
                let (program, figures, textures) = match frame.shadows.as_ref().filter(|_| batch.state.shadows != 0) {
                    Some(shadows) => (self.shaded[holes], &chosen.entry(batch.state.shadows).or_insert_with(|| figures(shadows, batch.state.shadows))[..], &[texels, small_pictures][..]),
                    None => (self.plain[holes], &[0; NO_FIGURES_BYTES as usize][..], &[texels][..]),
                };
                self.inner.draw_with_program(
                    gpu,
                    &ProgramDraw {
                        program,
                        topology: Topology::TriangleList,
                        vertices: Vertices::Buffer(buffer.expect("a batch has corners"), 0),
                        indices: Indices::U32(&frame.indices[batch.indices.start as usize..batch.indices.end as usize]),
                        range: None,
                        base_vertex: 0,
                        pipeline: &pipeline(&batch.state),
                        stencil_reference: if batch.state.place == Place::Marks { MARK } else { 0 },
                        blend_constant: [0.0; 4],
                        textures,
                        bones: None,
                        block: &[&look, figures],
                        instance: None,
                    },
                );
            }
        }
        if let Some(buffer) = buffer {
            self.inner.destroy_buffer(buffer);
        }
        frame.dropped
    }

    /// Draws each figure and the ground behind it from its light.
    fn draw_small_pictures(&mut self, gpu: &Gpu, shadows: &Shadows) {
        let texture = *self.small_pictures.get_or_insert_with(|| {
            self.inner.create_texture(gpu, TextureDesc::render_target(figure_shadows::TEXTURE, figure_shadows::TEXTURE))
        });
        self.inner.set_target(Target::Texture(texture));
        self.inner.clear(Some([1.0; 4]), Some(1.0), None);
        let bytes = packed(shadows.corners.len(), shadows.corners.iter().map(|c| {
            let ([a, b, d, e], [u, v]) = (c.clip, c.uv);
            let mut corner = [0; 24];
            for (out, number) in corner.as_chunks_mut::<4>().0.iter_mut().zip([a, b, d, e, u, v]) {
                *out = number.to_le_bytes();
            }
            corner
        }));
        let buffer = self.inner.create_vertex_buffer(gpu, &bytes);
        let pipeline = PipelineState { depth: DepthState { compare: CompareFunction::Less, write: true }, cull: None, ..Default::default() };
        for part in &shadows.parts {
            let [x, y, size] = figure_shadows::place_of(part.picture);
            let [left, top, side] = [x, y, size].map(|v| v as f32);
            self.inner.set_viewport(Some([left, top, side, side, 0.0, 1.0]));
            self.inner.set_scissor(Some([x, y, size, size]));
            let holes = part.texture.and_then(|(id, wrap)| Some((self.textures.get(&id)?.id, sampler(wrap, self.settings.texture_filter))));
            let limit: Vec<u8> = [if holes.is_some() { HALF } else { 0.0 }, 0.0, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes).collect();
            self.inner.draw_with_program(
                gpu,
                &ProgramDraw {
                    program: self.small,
                    topology: Topology::TriangleList,
                    vertices: Vertices::Buffer(buffer, 0),
                    indices: Indices::None,
                    range: Some((part.corners.start, part.corners.len() as u32)),
                    base_vertex: 0,
                    pipeline: &pipeline,
                    stencil_reference: 0,
                    blend_constant: [0.0; 4],
                    textures: &[holes.map_or((None, Sampler::POINT_CLAMP), |(id, sampler)| (Some(id), sampler))],
                    bones: None,
                    block: &[&limit],
                    instance: None,
                },
            );
        }
        self.inner.destroy_buffer(buffer);
        self.inner.set_target(Target::Scene);
    }

    /// Only inside the scissor.
    fn write_empty_depth(&mut self, gpu: &Gpu) {
        let mut state = pipeline(&CLEARS);
        state.color_mask.rgb = false;
        self.cover(gpu, [0; 4], &state, 0);
    }

    /// Marks the middle of the picture, which takes a part of its width.
    fn mark_the_middle(&mut self, gpu: &Gpu, part: f32, size: (u32, u32)) {
        let mut state = pipeline(&State { depth_write: false, ..CLEARS });
        state.color_mask.rgb = false;
        state.stencil = StencilState::both(StencilFace { pass: StencilOperation::Replace, ..StencilFace::KEEP }, 0, MIDDLE);
        self.inner.set_scissor(Some(scissor([(1.0 - part) / 2.0, 0.0, part, 1.0], size)));
        self.cover(gpu, [0; 4], &state, MIDDLE);
    }

    /// A triangle over all that the scissor leaves.
    fn cover(&mut self, gpu: &Gpu, color: [u8; 4], state: &PipelineState, stencil_reference: u8) {
        let mut bytes = vec![];
        for [x, y] in [[-1.0f32, -1.0], [3.0, -1.0], [-1.0, 3.0]] {
            for v in [x, y, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
                bytes.extend(v.to_le_bytes());
            }
            bytes.extend(color);
        }
        self.inner.draw_with_program(
            gpu,
            &ProgramDraw {
                program: self.plain[0],
                topology: Topology::TriangleList,
                vertices: Vertices::Slice(&bytes),
                indices: Indices::None,
                range: None,
                base_vertex: 0,
                pipeline: state,
                stencil_reference,
                blend_constant: [0.0; 4],
                textures: &[(None, sampler([Wrap::Repeat; 2], Filter::Original))],
                bones: None,
                block: &[&[0; LOOK_BYTES as usize], &[0; NO_FIGURES_BYTES as usize]],
                instance: None,
            },
        );
    }
}

/// The shader's `Figures` with those of a choice of bits, the nearest ones first.
fn figures(shadows: &Shadows, choice: u32) -> Vec<u8> {
    let chosen = shadows.figures.iter().enumerate().filter(|(i, _)| choice >> i & 1 != 0).take(figure_shadows::MOST_ON_ONE);
    let mut numbers = vec![0.0; 4];
    for (i, figure) in chosen {
        numbers[0] += 1.0;
        numbers.extend(figure);
        // Where its two small pictures lie.
        let [[x, y, size], [ground_x, ground_y, _]] = [0, 1].map(|k| figure_shadows::place_of(2 * i as u32 + k).map(|v| v as f32));
        let first = numbers.len() - figure_shadows::NUMBERS;
        numbers[first + 20..].copy_from_slice(&[x, y, size, 0.0]);
        numbers[first + 23] = ground_x + ground_y * figure_shadows::TEXTURE as f32;
    }
    numbers.resize(FIGURES_BYTES as usize / 4, 0.0);
    numbers.into_iter().flat_map(f32::to_le_bytes).collect()
}

fn scissor(rect: [f32; 4], size: (u32, u32)) -> [u32; 4] {
    let edge = |part: f32, whole: u32| ((part * whole as f32).round().max(0.0) as u32).min(whole);
    let (left, top) = (edge(rect[0], size.0), edge(rect[1], size.1));
    let (right, bottom) = (edge(rect[0] + rect[2], size.0), edge(rect[1] + rect[3], size.1));
    [left, top, right.saturating_sub(left), bottom.saturating_sub(top)]
}

/// The part of a rectangle, and one pixel around it, that lies in another one.
fn within([x, y, w, h]: [u32; 4], [left, top, width, height]: [u32; 4]) -> [u32; 4] {
    let (from_x, from_y) = (x.saturating_sub(1).max(left), y.saturating_sub(1).max(top));
    let (to_x, to_y) = ((x + w + 1).min(left + width), (y + h + 1).min(top + height));
    [from_x, from_y, to_x.saturating_sub(from_x), to_y.saturating_sub(from_y)]
}

/// Numbers and what follows them as bytes, one corner after the other.
fn packed<const N: usize>(corners: usize, of: impl Iterator<Item = [u8; N]>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(corners * N);
    of.for_each(|corner| bytes.extend_from_slice(&corner));
    bytes
}

fn vertex_bytes(frame: &Frame) -> Vec<u8> {
    packed(frame.corners.len(), frame.corners.iter().map(|c| {
        let ([a, b, d, e], [u, v], [x, y, z]) = (c.clip, c.uv, c.seen);
        let mut corner = [0; CORNER_BYTES];
        let (numbers, color) = corner.split_at_mut(CORNER_BYTES - 4);
        for (out, number) in numbers.as_chunks_mut::<4>().0.iter_mut().zip([a, b, d, e, u, v, x, y, z, c.fog]) {
            *out = number.to_le_bytes();
        }
        color.copy_from_slice(&c.color);
        corner
    }))
}

/// Empties what it is drawn over, and looks at nothing.
const CLEARS: State = State {
    texture: None,
    blend: Blend::Opaque,
    cull: Cull::None,
    wrap: [Wrap::Repeat; 2],
    color_key: false,
    depth_test: false,
    depth_write: true,
    fog: None,
    part: Part::Whole,
    shadows: 0,
    place: Place::Any,
};

/// Where something solid of the game's own is, in a view that is filled up.
const MARK: u8 = 1;
/// And where the middle is that some of what fills keeps out of.
const MIDDLE: u8 = 2;

fn pipeline(state: &State) -> PipelineState {
    let equation = |dst| {
        // The picture's own alpha is not used and stays 1.
        let alpha = BlendEq { src: BlendFactor::Zero, dst: BlendFactor::One, op: BlendOperation::Add };
        let color = BlendEq { src: BlendFactor::SrcAlpha, dst, op: BlendOperation::Add };
        Some(retro_wgpu::Blend { color, alpha })
    };
    PipelineState {
        blend: match state.blend {
            _ if state.part == Part::Fringe => equation(BlendFactor::OneMinusSrcAlpha),
            Blend::Opaque | Blend::Cutout => None,
            Blend::Alpha => equation(BlendFactor::OneMinusSrcAlpha),
            Blend::Add => equation(BlendFactor::One),
        },
        color_mask: retro_wgpu::ColorMask::RGB,
        depth: DepthState {
            // Nearer is larger.
            compare: if state.depth_test { CompareFunction::GreaterEqual } else { CompareFunction::Always },
            write: state.depth_write,
        },
        stencil: match state.place {
            Place::Any => StencilState::OFF,
            Place::Marks => StencilState::both(StencilFace { pass: StencilOperation::Replace, ..StencilFace::KEEP }, 0, MARK),
            Place::Unmarked => StencilState::both(StencilFace { compare: CompareFunction::Equal, ..StencilFace::KEEP }, MARK, 0),
            Place::UnmarkedBeside => StencilState::both(StencilFace { compare: CompareFunction::Equal, ..StencilFace::KEEP }, MARK | MIDDLE, 0),
        },
        cull: match state.cull {
            Cull::None => None,
            Cull::Clockwise => Some(Face::Back),
            Cull::CounterClockwise => Some(Face::Front),
        },
        front_face: FrontFace::Ccw,
        ..Default::default()
    }
}

fn sampler(wrap: [Wrap; 2], filter: Filter) -> Sampler {
    let address = |w| match w {
        Wrap::Repeat => Address::Wrap,
        Wrap::Mirror => Address::Mirror,
        Wrap::Clamp => Address::Clamp,
    };
    let (mip, anisotropy) = match filter {
        Filter::Original => (retro_wgpu::Filter::Nearest, 1),
        Filter::Best => (retro_wgpu::Filter::Linear, 16),
    };
    Sampler {
        min: retro_wgpu::Filter::Linear,
        mag: retro_wgpu::Filter::Linear,
        mip: Some(mip),
        address_u: address(wrap[0]),
        address_v: address(wrap[1]),
        anisotropy,
    }
}

/// The shader's `Look`.
fn look(state: &State, fogs: &[Fog], smooth: bool, has_key: bool) -> [u8; LOOK_BYTES as usize] {
    let mut words = [0u32; LOOK_BYTES as usize / 4];
    if let Some(fog) = state.fog.map(|i| &fogs[usize::from(i)]) {
        for (word, part) in words.iter_mut().zip(fog.color) {
            *word = part.to_bits();
        }
        let [first, last] = fog.density;
        let length = fog.far - fog.near;
        // Same line as `frame::fog_density`; a step at `far` has no slope.
        let (start, slope) = match (length == 0.0, first == 0.0) {
            (true, _) => (0.0, 0.0),
            (false, true) => (fog.near, last / length),
            (false, false) => ((last * fog.near - first * fog.far) / (last - first), (last - first) / length),
        };
        // Equal densities at both ends: the original divides by zero and gets no fog before `far`.
        let line = if start.is_finite() { [start, slope, fog.far, last] } else { [0.0, 0.0, fog.far, last] };
        for (word, part) in words[4..8].iter_mut().zip(line) {
            *word = part.to_bits();
        }
        words[8] = if smooth { 2 } else { 1 };
    }
    if state.blend == Blend::Cutout {
        words[9] = if state.part != Part::Whole && has_key { HALF } else { CUTOUT_ALPHA }.to_bits();
    }
    words[10] = state.color_key.into();
    words[11] = (state.blend == Blend::Add && state.texture.is_some()).into();
    words[12] = (state.part == Part::Fringe).into();
    words[13] = (state.part != Part::Whole && has_key).into();
    words[14] = state.blend.is_sorted().into();
    let mut bytes = [0; LOOK_BYTES as usize];
    for (out, word) in bytes.chunks_exact_mut(4).zip(words) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// Makes texels of the key colour transparent and all others solid. With `clean` the holes take the mean colour of their
/// solid neighbours, so that smoothing does not pull the key colour into the edges; the original does that only for some.
fn punch_holes(texture: &Texture, key: [u8; 3], clean: bool) -> Vec<u8> {
    let (w, h) = (texture.width as usize, texture.height as usize);
    let bright;
    let texture = if clean {
        bright = Texture { rgba: rims::without_dark_rims(texture, key), ..texture.clone() };
        &bright
    } else {
        texture
    };
    let texel = |x: usize, y: usize| &texture.rgba[(y * w + x) * 4..][..3];
    let mut out = texture.rgba.clone();
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) * 4;
            out[at + 3] = 255;
            if texel(x, y) != key {
                continue;
            }
            out[at + 3] = 0;
            if !clean {
                continue;
            }
            let mut sum = [0u32; 3];
            let mut solid = 0;
            for (dx, dy) in [(0, 1), (0, h - 1), (1, 0), (w - 1, 0), (1, 1), (1, h - 1), (w - 1, 1), (w - 1, h - 1)] {
                let near = texel((x + dx) % w, (y + dy) % h);
                if near != key {
                    solid += 1;
                    for (s, n) in sum.iter_mut().zip(near) {
                        *s += u32::from(*n);
                    }
                }
            }
            let mean = sum.map(|s| s.checked_div(solid).unwrap_or(0) as u8);
            out[at..at + 3].copy_from_slice(&mean);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_settings::Preset;

    /// The shader for solid things does not know these words: with one of them set it would draw what is to be left out.
    #[test]
    fn a_smaller_picture_keeps_its_shape_and_the_lines_of_the_original() {
        assert_eq!([1.0, 0.9, 0.7].map(|part| smaller((1920, 1080), part)), [(1920, 1080), (1728, 972), (1344, 756)]);
        assert_eq!([smaller((800, 600), 0.7), smaller((640, 480), 0.7), smaller((320, 240), 0.7)], [(640, 480), (640, 480), (320, 240)]);
    }

    #[test]
    fn nothing_solid_is_told_to_leave_pixels_out() {
        const CUTOUT_KEY_FRINGE_ROUND: [usize; 4] = [9, 10, 12, 13];
        let mut told = 0;
        for state in State::all() {
            for part in [Part::Whole, Part::Solid, Part::Fringe] {
                // Only what is cut out is drawn in parts.
                if part != Part::Whole && (state.blend.is_sorted() || !state.has_holes()) {
                    continue;
                }
                for has_key in [false, true] {
                    let state = State { part, ..state };
                    let words = look(&state, &[], true, has_key);
                    let leaves_out = CUTOUT_KEY_FRINGE_ROUND.iter().any(|w| words[w * 4..w * 4 + 4] != [0; 4]);
                    assert!(state.has_holes() || !leaves_out, "{state:?}");
                    told += usize::from(leaves_out);
                }
            }
        }
        assert!(told > 0);
    }

    #[test]
    fn a_rectangle_gets_one_pixel_of_room_but_stays_in_its_view() {
        let view = [10, 20, 100, 50];
        assert_eq!(within([30, 40, 5, 5], view), [29, 39, 7, 7]);
        assert_eq!(within([0, 0, 1000, 1000], view), view);
        assert_eq!(within([10, 20, 100, 50], view), view);
        // Beside the view there is nothing to clear.
        let beside = within([500, 25, 10, 10], view);
        assert_eq!(beside[2], 0, "{beside:?}");
    }

    #[test]
    fn where_the_scenery_ends_the_picture_does_too() {
        assert_eq!(no_wider((3440, 1440), Some(1.6)), (2304, 1440));
        assert_eq!(no_wider((2560, 1072), Some(1.6)), (1715, 1072));
        assert_eq!(no_wider((640, 480), Some(1.6)), (640, 480), "the original's picture stays as it is");
        assert_eq!(no_wider((640, 480), Some(1.0)), (640, 480));
        assert_eq!(no_wider((3440, 1440), None), (3440, 1440));
    }

    #[test]
    fn picture_sizes() {
        let original = Settings::new(Preset::Original);
        assert_eq!(picture_size((3440, 1440), &original), (640, 480));
        let modern = Settings::new(Preset::Modern);
        assert_eq!(picture_size((3440, 1440), &modern), (3440, 1440));
        assert_eq!(picture_size((1000, 1000), &modern), (1000, 750), "higher than 4:3 gets bars above and below");
        let mixed = Settings { resolution: Resolution::Original, ..modern };
        assert_eq!(picture_size((1920, 1080), &mixed), (853, 480));
    }

    /// What the menu writes for its three sizes. On a wide screen HIGH would else be less than the window has.
    #[test]
    fn high_is_the_window_in_modern_and_1024x768_in_original() {
        let chosen = |preset, lines: &str, window| {
            let mut settings = Settings::new(preset);
            assert_eq!(settings.read(&format!("resolution = {lines}\nlanguage = german\n")), []);
            picture_size(window, &settings)
        };
        for window in [(3440, 1378), (1280, 720), (900, 500)] {
            assert_eq!(chosen(Preset::Modern, "768", window), window);
            assert_eq!(chosen(Preset::Original, "768", window), (1024, 768));
            assert_eq!([480, 600].map(|n| chosen(Preset::Modern, &n.to_string(), window).1), [480, 600], "LOW and MEDIUM");
        }
    }

    #[test]
    fn holes_take_the_colour_around_them() {
        let key = [255, 0, 255];
        let mut rgba = [10, 20, 30, 7].repeat(16);
        rgba[20..23].copy_from_slice(&key);
        let texture = Texture { width: 4, height: 4, rgba, key: Some(key) };
        assert_eq!(punch_holes(&texture, key, false)[20..24], [255, 0, 255, 0]);
        let out = punch_holes(&texture, key, true);
        assert_eq!(out[20..24], [10, 20, 30, 0]);
        assert_eq!(out[..4], [10, 20, 30, 255]);
    }
}
