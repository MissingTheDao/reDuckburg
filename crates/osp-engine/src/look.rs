//! How things look: meshes, their surfaces and textures. A surface can move or change its texture, reflect it, or let
//! what is behind it through.

use crate::effects::{Slide, Wave};
use crate::draw::{self, Anchor, Blend, Cull, DrawList, Mat34, Rgba8, Space, TextureId, Vertex, Wrap};
use crate::light::Lit;
use crate::math::*;
use crate::transform::Transform;
use osp_image::{orig_struct, Image, LayoutError, Link, OrigLayout};

/// A texture as a level asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureName {
    /// Path in the archive of textures, with the ending of the authors' own files.
    pub path: String,
    /// Red, green and blue of the texels that are holes.
    pub key: Option<[u8; 3]>,
    /// Whether the picture's own alpha counts.
    pub has_alpha: bool,
}

/// Flags of a surface.
pub mod surface {
    pub const OPAQUE: u32 = 1 << 3;
    pub const ONE_SIDED: u32 = 1 << 10;
    /// Not on the picture's own surface: is pulled towards the eye.
    pub const NOT_A_DECAL: u32 = 1 << 18;
    pub const FRONT_IS_COUNTER_CLOCKWISE: u32 = 1 << 19;
    pub const IS_ACTOR: u32 = 1 << 21;
    /// Otherwise the surface reflects its texture.
    pub const OWN_COORDINATES: u32 = 1 << 22;
    /// Not turned inside out by a mirror or a scale.
    pub const NOT_MIRRORED: u32 = 1 << 25;
    /// Is as opaque everywhere; otherwise each point has its own.
    pub const EVEN_OPACITY: u32 = 1 << 26;
    /// Is drawn at all, if it is not mirrored, and if it is.
    pub const SHOWS: u32 = 1 << 23;
    pub const SHOWS_MIRRORED: u32 = 1 << 24;
    pub const DEPTH_WRITE: u32 = 1 << 27;
    pub const DEPTH_TEST: u32 = 1 << 30;

    /// Whether something with these flags is drawn at all.
    pub fn shows(flags: u32) -> bool {
        flags & if flags & NOT_MIRRORED != 0 { SHOWS } else { SHOWS_MIRRORED } != 0
    }
}

/// Flags of a texture.
mod texture {
    pub const KEY: u32 = 0x02;
    pub const SMOOTH: u32 = 0x08;
    pub const SOFT_KEY: u32 = 0x10;
    pub const ADDS: u32 = 0x20;
    pub const NO_DEPTH_WRITE: u32 = 0x40;
    pub const HOLES: u32 = 0x100;
    pub const OWN_HOLES: u32 = 0x800;
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    struct RawMesh: 0x48 {
        0x00 points: u32,
        0x04 normals: u32,
        0x10 part_kinds: u32,
        0x14 parts: u32,
        0x28 turns: u8,
        0x2c point_count: i16,
        0x2e part_count: i16,
        0x34 radius: f32,
        0x38 middle: Vec3,
    }
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    struct RawTriangles: 0x20 {
        0x00 surface: u32,
        0x04 count: u16,
        0x08 corners: u32,
        0x0c coordinates: u32,
        0x14 coordinate_table: u32,
        /// The points of these triangles alone, if it says them.
        0x18 own_points: u32,
    }
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    struct RawSurface: 0x78 {
        0x00 flags: u32,
        0x04 glow: [f32; 4],
        0x14 light: [f32; 4],
        0x48 texture: u32,
        0x4c shift: [f32; 2],
        0x54 speed: [f32; 2],
        0x5c moves: u32,
        0x64 pictures: u32,
        0x6c picture_count: i32,
        0x74 stands: u8,
    }
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    struct RawTexture: 0xc8 {
        0x14 flags: u32,
        /// Blue in the lowest byte.
        0x2c key: u32,
        /// 1 and 2: repeats up and sideways; 4 and 8: mirrors sideways and up; 16: is a quarter of a picture.
        0x45 wrap: u8,
        0x46 path: [u8; 0x82],
    }
}

/// How much time went by, in pictures of the display: the original's unit for everything that moves on a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elapsed {
    pub pictures: f32,
    /// Pictures per second.
    pub rate: f32,
}

impl Elapsed {
    /// `period`: length of one picture in seconds.
    pub fn new(step_ms: u32, period: f32) -> Self {
        let pictures = step_ms as Wide / (Wide::from(period) * 1000.0);
        Self { pictures: pictures as f32, rate: (1.0 / Wide::from(period)) as f32 }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Texture {
    name: TextureName,
    /// As they are after loading, when a key colour has become holes.
    flags: u32,
    wrap: u8,
    plate: Option<draw::PlatePart>,
    /// Lava, light and lightning: no shadow is seen on them.
    is_light: bool,
    /// A soft dark disc that the scene has below the first boss. The game puts it flat on the ground, which is a hill there.
    is_shadow: bool,
}

/// Textures that a surface shows in turn.
#[derive(Clone, Debug, PartialEq)]
struct Sequence {
    /// And for how many seconds.
    pictures: Vec<(Option<TextureId>, f32)>,
    at: usize,
    /// Pictures of the display since this one is shown.
    shown_for: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceId(u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub flags: u32,
    glow: Vec3,
    light: Vec3,
    texture: Option<TextureId>,
    shift: [f32; 2],
    /// Per picture of the display.
    speed: Option<[f32; 2]>,
    sequence: Option<Sequence>,
}

impl Surface {
    /// It may shine by itself, like lava. Most surfaces have a glow of a tenth.
    fn glows(&self) -> bool {
        const HOT: f32 = 0.45;
        self.glow.iter().any(|c| *c >= HOT)
    }

    /// Sprites are not lit.
    pub(crate) fn color_of_a_sprite(&self, manner: Manner) -> Rgba8 {
        if self.flags & manner.flags & surface::OPAQUE != 0 || manner.opacity == 1.0 {
            return Rgba8::WHITE;
        }
        let [r, g, b] = self.glow.map(|c| byte(c * 255.0));
        Rgba8([r, g, b, byte((manner.opacity * 256.0).round_ties_even())])
    }

    fn advance(&mut self, by: Elapsed) {
        if let Some(speed) = self.speed {
            for (shift, speed) in self.shift.iter_mut().zip(speed) {
                let moved = (mul(speed, by.pictures) + Wide::from(*shift)) as f32;
                *shift = moved - moved.trunc();
            }
        }
        if let Some(sequence) = &mut self.sequence {
            sequence.shown_for += by.pictures;
            // A picture without a length would never end.
            while let Some((_, seconds)) = sequence.pictures.get(sequence.at).filter(|p| p.1 > 0.0) {
                let length = seconds * by.rate;
                if sequence.shown_for <= length {
                    break;
                }
                sequence.shown_for -= length;
                sequence.at = (sequence.at + 1) % sequence.pictures.len();
            }
            self.texture = sequence.pictures[sequence.at].0;
        }
    }
}

/// All surfaces and textures of a level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surfaces {
    /// [`TextureId`] is the place in this list.
    textures: Vec<Texture>,
    surfaces: Vec<Surface>,
}

impl Surfaces {
    pub fn textures(&self) -> impl ExactSizeIterator<Item = &TextureName> {
        self.textures.iter().map(|t| &t.name)
    }

    /// What it shows now.
    pub fn texture_of(&self, id: SurfaceId) -> Option<TextureId> {
        self.surface(id).texture
    }

    pub fn surface(&self, id: SurfaceId) -> &Surface {
        &self.surfaces[id.0 as usize]
    }

    /// See [`Texture::is_shadow`].
    pub(crate) fn is_shadow(&self, id: TextureId) -> bool {
        self.textures[id.0 as usize].is_shadow
    }

    /// Whether one surface shows both of these textures in turn.
    pub fn take_turns(&self, a: &str, b: &str) -> bool {
        self.surfaces.iter().filter_map(|s| s.sequence.as_ref()).any(|s| {
            let has = |name: &str| s.pictures.iter().any(|(t, _)| t.is_some_and(|t| self.textures[t.0 as usize].name.path == name));
            has(a) && has(b)
        })
    }

    /// How often a surface shows its texture on the way from 0 to 1: a quarter of a picture is mirrored to a whole one.
    pub(crate) fn repeats(&self, id: SurfaceId) -> f32 {
        let wrap = self.surface(id).texture.map_or(0, |t| self.textures[t.0 as usize].wrap);
        if wrap & 0x10 != 0 { 2.0 } else { 1.0 }
    }

    /// A surface that only shines by itself, as nothing else lights it.
    pub(crate) fn unlit(&self, id: SurfaceId, opacity: f32, brighter: f32) -> Rgba8 {
        let [r, g, b] = self.surface(id).glow.map(|c| lit(0.0, 0.0, c + brighter));
        Rgba8([r, g, b, lit(0.0, 0.0, opacity * 0.5)])
    }

    /// A script put the texture of a surface into motion.
    pub fn slide(&mut self, id: SurfaceId, slide: Slide) {
        let surface = &mut self.surfaces[id.0 as usize];
        surface.shift = slide.shift;
        surface.speed = (slide.moves == 1).then_some(slide.speed);
    }

    pub fn moving(&self) -> usize {
        self.surfaces.iter().filter(|s| s.speed.is_some() || s.sequence.is_some()).count()
    }

    /// Moves everything that moves by itself. The original moves only what it draws in a step, so what comes into sight
    /// again goes on where it was; that only shows in a comparison.
    pub fn advance(&mut self, by: Elapsed) {
        self.surfaces.iter_mut().for_each(|s| s.advance(by));
    }
}

/// How a mesh is drawn as a whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    /// Surface flags that may count.
    pub flags: u32,
    /// Of surfaces that let light through. 1 is opaque.
    pub opacity: f32,
    /// Light that is the same everywhere, on top of each point's.
    pub ambient: Vec3,
    /// Which fog of the list it stands in.
    pub fog: Option<u8>,
    /// A flash of light: without textures, and white at every point. What has a list of its own points keeps its light.
    pub flashes: bool,
    /// How much brighter than usual, see [`crate::session::Session::brighter`].
    pub brighter: f32,
    /// It trembles.
    pub wave: Option<Wave>,
}

impl Manner {
    pub const PLAIN: Self = Self { flags: u32::MAX, opacity: 1.0, ambient: [0.0; 3], fog: None, flashes: false, brighter: 0.0, wave: None };
}

/// The driver sorts and blends below this opacity.
const NEARLY_OPAQUE: Wide = 0.98;

impl Surfaces {
    fn material(&self, id: SurfaceId, manner: Manner) -> draw::Material {
        self.material_with(id, manner, self.surface(id).texture)
    }

    /// The material of a surface that shows one certain picture of its sequence.
    pub(crate) fn material_at(&self, id: SurfaceId, manner: Manner, picture: Option<usize>) -> draw::Material {
        let surface = self.surface(id);
        let picture = surface.sequence.as_ref().zip(picture).and_then(|(s, i)| s.pictures.get(i));
        self.material_with(id, manner, picture.map_or(surface.texture, |p| p.0))
    }

    fn material_with(&self, id: SurfaceId, manner: Manner, shown: Option<TextureId>) -> draw::Material {
        let shown = shown.filter(|_| !manner.flashes);
        let surface = self.surface(id);
        let has = |flag: u32| surface.flags & manner.flags & flag != 0;
        let mut depth_write = has(surface::DEPTH_WRITE);
        let mut one_sided = has(surface::ONE_SIDED);
        let texture = shown.map(|t| &self.textures[t.0 as usize]);
        if let (Some(texture), Some(_)) = (texture, &surface.sequence) {
            // A new texture brings these along.
            depth_write = texture.flags & texture::NO_DEPTH_WRITE == 0;
            one_sided &= texture.flags & texture::SMOOTH == 0;
        }
        let turned = has(surface::FRONT_IS_COUNTER_CLOCKWISE) != (manner.flags & surface::NOT_MIRRORED == 0);
        let flags = texture.map_or(0, |t| t.flags);
        let see_through = !has(surface::OPAQUE) && Wide::from(manner.opacity) < NEARLY_OPAQUE;
        let wrap = texture.map_or(0, |t| t.wrap);
        let is_quarter = wrap & 0x10 != 0;
        let side = |repeats: u8, mirrors: u8| match () {
            _ if is_quarter || wrap & mirrors != 0 => Wrap::Mirror,
            _ if wrap & repeats != 0 || texture.is_none() => Wrap::Repeat,
            _ => Wrap::Clamp,
        };
        draw::Material {
            texture: shown,
            blend: match () {
                _ if flags & texture::ADDS != 0 => Blend::Add,
                _ if flags & (texture::SMOOTH | texture::SOFT_KEY) != 0 || see_through => Blend::Alpha,
                _ if flags & texture::HOLES != 0 => Blend::Cutout,
                _ => Blend::Opaque,
            },
            cull: match (one_sided, turned) {
                (false, _) => Cull::None,
                (true, true) => Cull::Clockwise,
                (true, false) => Cull::CounterClockwise,
            },
            wrap: [side(2, 4), side(1, 8)],
            color_key: false,
            depth_test: has(surface::DEPTH_TEST),
            depth_write,
            fog: manner.fog,
            decal: manner.flags & surface::NOT_A_DECAL == 0,
        }
    }
}

impl Surfaces {
    /// Adds a surface to the last view that covers all of it, behind everything.
    pub fn draw_backdrop(&self, id: SurfaceId, list: &mut DrawList) {
        /// It is drawn first and leaves no depth, so any depth would do.
        const DEPTH: f32 = 0.25;
        let material = draw::Material { cull: Cull::None, depth_write: false, fog: None, decal: false, ..self.material(id, Manner::PLAIN) };
        let [w, h] = list.screen;
        let corner = |x: f32, y: f32| Vertex { pos: [x * w, y * h, 0.0], uv: [1.0 - x, y], color: Rgba8::WHITE };
        let corners = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
        list.push(Space::Screen { anchor: Anchor::Stretch, depth: DEPTH }, material, &corners, &[[0, 1, 2], [3, 2, 0]]);
    }
}

/// Triangles of one surface, three corners each: which point, and where on the texture.
#[derive(Clone, Debug, PartialEq)]
struct Patch {
    surface: SurfaceId,
    has_own_points: bool,
    corners: Vec<(u16, [f32; 2])>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turns {
    No,
    /// Always shows its front to the eye.
    ToTheEye,
    /// Only around its own z.
    Upright,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    points: Vec<Vec3>,
    normals: Vec<Vec3>,
    patches: Vec<Patch>,
    turns: Turns,
    middle: Vec3,
    radius: f32,
    sprites: Vec<Sprite>,
    /// What is not drawn: parts of another kind than triangles and sprites, and sprites of kinds that no level was seen to need, with a
    /// fixed size or stretched along something.
    pub unknown_parts: usize,
}

/// A picture that stands on a point and always looks to the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sprite {
    surface: SurfaceId,
    point: u16,
    /// From its middle to its sides, and to its top.
    size: [f32; 2],
}

fn between(a: f32, b: f32, share: f32) -> f32 {
    ((Wide::from(b) - Wide::from(a)) * Wide::from(share) + Wide::from(a)) as f32
}

/// A ball around all points, not the smallest: it grows from the first point to each that lies outside.
fn ball(points: &[Vec3]) -> (Vec3, f32) {
    let Some((first, others)) = points.split_first() else { return ([0.0; 3], 0.0) };
    others.iter().fold((*first, 0.0), |(middle, radius), point| {
        // Rounded here and there, as the original stores them.
        let distance = length_squared(add(*point, scale(middle, -1.0))).sqrt();
        if distance <= Wide::from(radius) {
            return (middle, radius);
        }
        let distance = distance as f32;
        let share = ((1.0 - Wide::from(radius) / Wide::from(distance)) * 0.5) as f32;
        let middle = std::array::from_fn(|i| between(middle[i], point[i], share));
        (middle, ((Wide::from(distance) + Wide::from(radius)) * 0.5) as f32)
    })
}

/// A number as the original turns light into a byte: half is already the brightest.
fn lit(light: f32, by: f32, glow: f32) -> u8 {
    // The sum lands where a float's lowest bits count 1/512. The glow is rounded to that first.
    const SHIFT: f32 = 24576.0;
    let bits = ((mul(light, by) + Wide::from(glow + SHIFT)) as f32).to_bits();
    match bits {
        _ if bits & 0x40_0000 == 0 => 0,
        _ if bits & 0xff00 == 0 => bits as u8,
        _ => 0xff,
    }
}

impl Mesh {
    /// All surfaces it has.
    pub fn surfaces(&self) -> impl Iterator<Item = SurfaceId> + '_ {
        self.patches.iter().map(|p| p.surface).chain(self.sprites.iter().map(|s| s.surface))
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    /// Between this mesh and another one with the same points: 0 is this one, 1 the other. Faces and surfaces stay.
    pub fn mixed(&self, other: &Self, share: f32) -> Self {
        let mut mesh = self.clone();
        for (own, other) in mesh.points.iter_mut().zip(&other.points) {
            *own = std::array::from_fn(|i| between(own[i], other[i], share));
        }
        mesh.set_normals();
        (mesh.middle, mesh.radius) = ball(&mesh.points);
        mesh
    }

    /// From the faces around each point; larger ones count for more.
    fn set_normals(&mut self) {
        self.normals.fill([0.0; 3]);
        for corners in self.patches.iter().flat_map(|p| p.corners.as_chunks::<3>().0) {
            let points = corners.map(|(point, _)| usize::from(point));
            let [a, b, c] = points.map(|i| self.points[i]);
            let from_a = |p: Vec3| add(p, scale(a, -1.0));
            let normal = cross(from_a(b), from_a(c));
            points.iter().for_each(|i| self.normals[*i] = add(self.normals[*i], normal));
        }
        for normal in &mut self.normals {
            *normal = if *normal == [0.0; 3] { [0.0, 0.0, 1.0] } else { normalized(*normal) };
        }
    }

    /// Its points in the world, where a wave takes them.
    pub(crate) fn moved_there(&self, wave: &Wave, place: &Transform, view: &Mat34) -> Vec<Vec3> {
        self.points.iter().map(|p| moved_in_the_world(wave, place.point(*p), view)).collect()
    }

    /// Its points in its own space, where a wave takes them that moves them as the camera sees them.
    fn moved_by(&self, wave: &Wave, place: &Transform, view: &Mat34) -> Vec<Vec3> {
        let back = place.inverse();
        self.moved_there(wave, place, view).into_iter().map(|p| back.point(p)).collect()
    }

    /// For the lamps that shine on it.
    pub fn lit<'a>(&'a self, place: &'a Transform) -> Lit<'a> {
        Lit { points: &self.points, normals: &self.normals, place, middle: self.middle, radius: self.radius, moved: None }
    }

    /// Adds the mesh to the last view of a list. `light` is the light on each point.
    pub fn draw(&self, surfaces: &Surfaces, place: &Transform, light: &[Vec3], manner: Manner, list: &mut DrawList) {
        let view = list.views.last().expect("a view before the first mesh").camera.world_to_view;
        let place = match self.turns {
            Turns::No => *place,
            Turns::ToTheEye => facing(place, &view, false),
            Turns::Upright => facing(place, &view, true),
        };
        let object_to_world = matrix(&place);
        let moved = manner.wave.map(|wave| self.moved_by(&wave, &place, &view));
        let points = moved.as_ref().unwrap_or(&self.points);
        let takes_shadows = list.takes_shadows;
        list.is_ground = takes_shadows;
        for patch in &self.patches {
            let surface = surfaces.surface(patch.surface);
            let is_light = surface.texture.is_none_or(|t| surfaces.textures[t.0 as usize].is_light);
            list.takes_shadows = takes_shadows && !(surface.glows() && is_light);
            list.plate = surface.texture.and_then(|t| surfaces.textures[t.0 as usize].plate);
            let material = surfaces.material(patch.surface, manner);
            let scale = surfaces.repeats(patch.surface);
            let [du, dv] = surface.shift;
            let reflects = surface.flags & surface::OWN_COORDINATES == 0;
            let alpha = match surface.flags & manner.flags & surface::OPAQUE {
                0 => lit(0.0, 0.0, manner.opacity * 0.5),
                _ => 0xff,
            };
            let glow =
                std::array::from_fn::<f32, 3, _>(|c| (mul(manner.ambient[c], surface.light[c]) + Wide::from(surface.glow[c])) as f32)
                    .map(|glow| glow + manner.brighter);
            let lights = surface.light.map(|l| l + manner.brighter);
            let flashes = manner.flashes && !patch.has_own_points && surface.flags & manner.flags & surface::EVEN_OPACITY != 0;
            let corner = |&(point, own): &(u16, [f32; 2])| {
                let i = usize::from(point);
                let [u, v] = if reflects { reflection(&view, place.turn(self.normals[i])) } else { own };
                let color = |c: usize| lit(light[i][c], lights[c], glow[c]);
                Vertex {
                    pos: points[i],
                    // The original keeps pictures with the lowest row first.
                    uv: [u * scale + du, 1.0 - v * scale - dv],
                    color: if flashes { Rgba8::WHITE } else { Rgba8([color(0), color(1), color(2), alpha]) },
                }
            };
            // Triangles are counted in 16 bits, so three corners each may need more than one round.
            for corners in patch.corners.chunks(3 * (usize::from(u16::MAX) / 3)) {
                let vertices: Vec<Vertex> = corners.iter().map(corner).collect();
                let triangles: Vec<_> = (0..corners.len() as u16 / 3).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
                list.push(Space::World { object_to_world }, material, &vertices, &triangles);
            }
        }
        list.plate = None;
        // A flat picture that turns to the eye would turn away from its shadows.
        list.takes_shadows = false;
        for sprite in &self.sprites {
            let own = surfaces.surface(sprite.surface);
            let material = surfaces.material(sprite.surface, manner);
            let color = own.color_of_a_sprite(manner);
            let [mut w, mut h] = sprite.size;
            if place.kind == crate::transform::Kind::Scaled {
                // How long the thing's axes are together, measured across and up the picture.
                let across = |row: &[f32; 4]| {
                    let part = |axis: Vec3| (0..3).map(|i| mul(row[i], axis[i])).sum::<Wide>();
                    place.linear.iter().map(|axis| part(*axis).powi(2)).sum::<Wide>().sqrt()
                };
                w = (Wide::from(w) * across(&view[0])) as f32;
                h = (Wide::from(h) * across(&view[1])) as f32;
            }
            // The view's x points to the left.
            let corner = |x: f32, y: f32| Vertex { pos: [-x * w, y * h, 0.0], uv: [(x + 1.0) * 0.5, (1.0 - y) * 0.5], color };
            let corners = [corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0)];
            let space = Space::Billboard { center: place.point(points[usize::from(sprite.point)]) };
            list.push(space, draw::Material { cull: Cull::None, decal: false, ..material }, &corners, &[[0, 1, 2], [3, 2, 0]]);
        }
        (list.takes_shadows, list.is_ground) = (takes_shadows, false);
    }
}

/// Where a wave takes a point of the world that a camera sees.
pub(crate) fn moved_in_the_world(wave: &Wave, at: Vec3, view: &Mat34) -> Vec3 {
    static TABLE: std::sync::OnceLock<[f32; 64]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(Wave::table);
    let seen = view.map(|r| (mul(r[0], at[0]) + mul(r[1], at[1]) + mul(r[2], at[2]) + Wide::from(r[3])) as f32);
    let way = add(wave.moved(table, seen), scale(seen, -1.0));
    // The axes of a view stand upright on each other.
    add(at, std::array::from_fn(|i| (0..3).map(|r| mul(view[r][i], way[r])).sum::<Wide>() as f32))
}

fn byte(x: f32) -> u8 {
    x as u8
}

/// Where a texture shows on a surface that reflects it: only the direction of the surface counts.
fn reflection(view: &Mat34, normal: Vec3) -> [f32; 2] {
    let along = |row: &[f32; 4]| mul(row[2], normal[2]) + mul(row[0], normal[0]) + mul(row[1], normal[1]);
    [((along(&view[0]) + 1.0) * 0.5) as f32, ((1.0 - along(&view[1])) * 0.5) as f32]
}

/// Turns a thing so that its x axis points to the eye. Its z axis stays (`upright`) or becomes the picture's up.
fn facing(place: &Transform, view: &Mat34, upright: bool) -> Transform {
    let moved: Vec3 = std::array::from_fn(|i| view[i][3]);
    let eye: Vec3 = std::array::from_fn(|i| -(0..3).map(|r| mul(view[r][i], moved[r])).sum::<Wide>() as f32);
    let up = if upright { place.rotation[2] } else { std::array::from_fn(|i| view[1][i]) };
    let to_eye = normalized(add(eye, crate::math::scale(place.position, -1.0)));
    let side = cross(up, to_eye);
    if length_squared(side) == 0.0 {
        return *place;
    }
    let side = normalized(side);
    let mut turned = *place;
    turned.set_rotation([cross(side, up), side, up]);
    turned
}

/// A transform as the renderer takes it.
pub fn matrix(transform: &Transform) -> Mat34 {
    let origin = transform.point([0.0; 3]);
    let axes = IDENTITY.map(|axis| transform.direction(axis));
    std::array::from_fn(|row| [axes[0][row], axes[1][row], axes[2][row], origin[row]])
}

/// Reads looks from an original image. Surfaces that several meshes use are read once.
pub struct Reader<'a> {
    pub image: &'a Image,
    pub link: &'a mut Link,
    pub surfaces: Surfaces,
    texture_places: Vec<u32>,
    surface_places: Vec<u32>,
}

type Read<T> = Result<T, LayoutError>;

impl<'a> Reader<'a> {
    pub fn new(image: &'a Image, link: &'a mut Link) -> Self {
        Self { image, link, surfaces: Surfaces::default(), texture_places: vec![], surface_places: vec![] }
    }

    /// Where the original has a texture, by the number that it has in [`Surfaces::textures`].
    pub fn texture_places(&self) -> &[u32] {
        &self.texture_places
    }

    pub fn read<T: OrigLayout>(&mut self, at: u32) -> Read<T> {
        T::from_image(self.image, at, self.link)
    }

    /// The elements of a list in which each one leads to the following.
    pub fn list(&mut self, first: u32, next: u32) -> Read<Vec<u32>> {
        let mut all = vec![];
        let mut at = first;
        while at != 0 {
            all.push(at);
            at = self.read(at + next)?;
        }
        Ok(all)
    }

    fn texture(&mut self, at: u32) -> Read<Option<TextureId>> {
        if at == 0 {
            return Ok(None);
        }
        if let Some(i) = self.texture_places.iter().position(|t| *t == at) {
            return Ok(Some(TextureId(i as u32)));
        }
        let texture: RawTexture = self.read(at)?;
        let mut flags = texture.flags;
        let mut key = None;
        let has_alpha = flags & (texture::SMOOTH | texture::OWN_HOLES) != 0;
        if flags & (texture::KEY | texture::HOLES | texture::OWN_HOLES) != 0 {
            if has_alpha {
                flags |= texture::OWN_HOLES;
            } else {
                let [blue, green, red, _] = texture.key.to_le_bytes();
                key = Some([red, green, blue]);
            }
            flags &= !(texture::KEY | texture::SMOOTH | texture::SOFT_KEY);
            flags |= texture::HOLES;
        }
        // One that names no picture is never loaded, and its surface is drawn without.
        if texture.path[0] == 0 {
            return Ok(None);
        }
        let end = texture.path.iter().position(|b| *b == 0).unwrap_or(texture.path.len());
        let path: String = texture.path[..end].iter().map(|b| char::from(*b)).collect();
        self.texture_places.push(at);
        let plate = match path.rsplit('\\').next() {
            Some("wp_hypno.tga") => Some(draw::PlatePart::Vortex),
            Some("wp_space.tga") => Some(draw::PlatePart::Ground),
            _ => None,
        };
        // By what the makers called them. How strongly a surface glows says little: logs, carpets and conveyors glow, too.
        const LIGHTS: [&str; 9] = ["autolum", "_lave_", "wp_hypno", "wp_rays", "lumiere", "eclair", "ampoule", "fx_", "\\fire"];
        let is_light = LIGHTS.iter().any(|name| path.contains(name));
        let is_shadow = path.ends_with("x_shad_anu.tga");
        self.surfaces.textures.push(Texture { name: TextureName { path, key, has_alpha }, flags, wrap: texture.wrap, plate, is_light, is_shadow });
        Ok(Some(TextureId(self.texture_places.len() as u32 - 1)))
    }

    pub fn surface(&mut self, at: u32) -> Read<SurfaceId> {
        /// In the field that says whether a texture moves by itself.
        const MOVES: u32 = 1;
        if let Some(i) = self.surface_places.iter().position(|s| *s == at) {
            return Ok(SurfaceId(i as u32));
        }
        let raw: RawSurface = self.read(at)?;
        let mut sequence = None;
        if raw.texture != 0 && raw.picture_count > 1 && raw.stands == 0 {
            let mut pictures = vec![];
            for entry in self.list(raw.pictures, 8)? {
                let [texture, seconds]: [u32; 2] = self.read(entry)?;
                pictures.push((self.texture(texture)?, f32::from_bits(seconds)));
            }
            if !pictures.is_empty() {
                sequence = Some(Sequence { pictures, at: 0, shown_for: 0.0 });
            }
        }
        let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
        let surface = Surface {
            flags: raw.flags,
            glow: rgb(raw.glow),
            light: rgb(raw.light),
            texture: self.texture(raw.texture)?,
            shift: if raw.moves != 0 { raw.shift } else { [0.0; 2] },
            speed: (raw.moves == MOVES).then_some(raw.speed),
            sequence,
        };
        self.surface_places.push(at);
        self.surfaces.surfaces.push(surface);
        Ok(SurfaceId(self.surface_places.len() as u32 - 1))
    }

    fn patch(&mut self, at: u32, points: usize) -> Read<Patch> {
        let part: RawTriangles = self.read(at)?;
        let surface: u32 = self.read(part.surface)?;
        let surface = self.surface(surface)?;
        let own = self.surfaces.surface(surface).flags & surface::OWN_COORDINATES != 0;
        let mut corners = Vec::with_capacity(usize::from(part.count) * 3);
        for i in 0..u32::from(part.count) * 3 {
            let at = part.corners + 2 * i;
            let point: u16 = self.read(at)?;
            if usize::from(point) >= points {
                return Err(LayoutError::BadValue { at, what: "corner of a mesh", value: point.into() });
            }
            let coordinate = match own {
                true => {
                    let number: u16 = self.read(part.coordinates + 2 * i)?;
                    self.read(part.coordinate_table + 8 * u32::from(number))?
                }
                false => [0.0; 2],
            };
            corners.push((point, coordinate));
        }
        Ok(Patch { surface, has_own_points: part.own_points != 0, corners })
    }

    fn sprites(&mut self, group: u32, mesh: &mut Mesh) -> Read<()> {
        const SMALLER_WITH_DISTANCE: u8 = 0x01;
        const HIDDEN: u8 = 0x04;
        const SIZE: u32 = 0x2c;
        let first: u32 = self.read(group)?;
        for i in 0..u32::try_from(self.read::<i16>(group + 4)?).unwrap_or(0) {
            let at = first + SIZE * i;
            let sprite: u32 = self.read(at)?;
            let point: u16 = self.read(at + 0x28)?;
            if sprite == 0 {
                continue;
            }
            let [_, flags, _, size, _, surfaces]: [u32; 6] = self.read(sprite)?;
            match self.read(flags)? {
                flags if flags & HIDDEN != 0 => {}
                SMALLER_WITH_DISTANCE => {
                    let surface: u32 = self.read(surfaces)?;
                    let surface: u32 = self.read(surface)?;
                    let surface = self.surface(surface)?;
                    mesh.sprites.push(Sprite { surface, point, size: self.read(size)? });
                }
                _ => mesh.unknown_parts += 1,
            }
        }
        Ok(())
    }

    /// Light that the authors baked into the points of a mesh.
    pub fn baked_light(&mut self, at: u32, points: usize) -> Read<Vec<Vec3>> {
        let mut colors = Vec::with_capacity(points);
        for i in 0..points as u32 {
            let [r, g, b, _]: [i16; 4] = self.read(at + 8 * i)?;
            colors.push([r, g, b].map(|c| f32::from(c) / 256.0));
        }
        Ok(colors)
    }

    pub fn mesh(&mut self, at: u32) -> Read<Mesh> {
        let raw: RawMesh = self.read(at)?;
        let count = u32::try_from(raw.point_count).unwrap_or(0);
        let mut vectors = |at: u32| (0..count).map(|i| self.read(at + 12 * i)).collect::<Read<Vec<Vec3>>>();
        let points = vectors(raw.points)?;
        let normals = if raw.normals == 0 { vec![[0.0; 3]; points.len()] } else { vectors(raw.normals)? };
        let turns = match raw.turns {
            0 => Turns::No,
            flags if flags & 2 != 0 => Turns::Upright,
            _ => Turns::ToTheEye,
        };
        let mut mesh = Mesh { points, normals, patches: vec![], turns, middle: raw.middle, radius: raw.radius, sprites: vec![], unknown_parts: 0 };
        for i in 0..u32::try_from(raw.part_count).unwrap_or(0) {
            let kind: u16 = self.read(raw.part_kinds + 2 * i)?;
            let part: u32 = self.read(raw.parts + 4 * i)?;
            match kind {
                1 => mesh.patches.push(self.patch(part, count as usize)?),
                3 => self.sprites(part, &mut mesh)?,
                _ => mesh.unknown_parts += 1,
            }
        }
        Ok(mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mixture_has_its_own_normals_and_ball() {
        let corners = vec![(0, [0.0; 2]), (1, [0.0; 2]), (2, [0.0; 2])];
        let flat = Mesh {
            points: vec![[0.0; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0; 3]],
            normals: vec![[1.0, 0.0, 0.0]; 4],
            patches: vec![Patch { surface: SurfaceId(0), has_own_points: false, corners }],
            turns: Turns::No,
            middle: [0.0; 3],
            radius: 0.0,
            sprites: vec![],
            unknown_parts: 0,
        };
        let upright = Mesh { points: vec![[0.0; 3], [2.0, 0.0, 0.0], [0.0, 0.0, 4.0], [0.0; 3]], ..flat.clone() };
        let mixed = flat.mixed(&upright, 0.5);
        assert_eq!(mixed.points[2], [0.0, 1.0, 2.0]);
        let slope = normalized([0.0, -4.0, 2.0]);
        assert_eq!(mixed.normals, [slope, slope, slope, [0.0, 0.0, 1.0]], "a point without faces looks up");
        assert_eq!(flat.mixed(&upright, 0.0).points, flat.points);
        assert_eq!(ball(&[[0.0; 3], [2.0, 0.0, 0.0], [1.0, 0.5, 0.0]]), ([1.0, 0.0, 0.0], 1.0));
    }

    #[test]
    fn a_wave_moves_points_as_the_camera_sees_them() {
        // The camera looks along the world's y, its x to the world's -x and its y up.
        let view: Mat34 = [[-1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 2.0], [0.0, 1.0, 0.0, 3.0]];
        let mesh = Mesh {
            points: vec![[1.0, 2.0, 3.0]],
            normals: vec![[0.0; 3]],
            patches: vec![],
            turns: Turns::No,
            middle: [0.0; 3],
            radius: 0.0,
            sprites: vec![],
            unknown_parts: 0,
        };
        let mut place = Transform::default();
        place.set_position([4.0, 5.0, 6.0]);
        // Only across the picture.
        let wave = Wave { strength: [0.5, 0.0, 0.0], ..Wave::default() };
        let [x, y, z] = mesh.moved_by(&wave, &place, &view)[0];
        let seen = [-(1.0 + 4.0) + 1.0, 3.0 + 6.0 + 2.0, 2.0 + 5.0 + 3.0];
        let way = wave.moved(&Wave::table(), seen)[0] - seen[0];
        assert!(way.abs() > 0.1, "{way}");
        assert!((x - (1.0 - way)).abs() < 1e-6 && (y, z) == (2.0, 3.0), "{:?}", [x, y, z]);
    }

    #[test]
    fn half_the_light_is_already_the_brightest() {
        assert_eq!(lit(0.5, 0.5, 0.1), 179);
        assert_eq!(lit(0.0, 1.0, 0.0), 0);
        assert_eq!(lit(-3.0, 1.0, 0.1), 0);
        assert_eq!(lit(0.5, 0.996, 0.0), 0xff);
        assert_eq!(lit(4.0, 1.0, 0.0), 0xff);
    }

    fn surface() -> Surface {
        let [glow, light] = [[0.0; 3]; 2];
        Surface { flags: 0, glow, light, texture: None, shift: [0.75, -0.75], speed: None, sequence: None }
    }

    #[test]
    fn a_texture_moves_and_starts_again() {
        let mut surface = Surface { speed: Some([0.25, -0.5]), ..surface() };
        surface.advance(Elapsed { pictures: 2.0, rate: 60.0 });
        assert_eq!(surface.shift, [0.25, -0.75]);
    }

    #[test]
    fn pictures_follow_each_other() {
        let pictures = vec![(Some(TextureId(4)), 0.5), (Some(TextureId(7)), 0.25)];
        let mut surface = Surface { sequence: Some(Sequence { pictures, at: 0, shown_for: 0.0 }), ..surface() };
        let shown: Vec<_> = (0..5)
            .map(|_| {
                surface.advance(Elapsed { pictures: 15.0, rate: 60.0 });
                surface.texture.map(|t| t.0)
            })
            .collect();
        // At exactly the end of its time a picture still stands.
        assert_eq!(shown, [4, 4, 7, 4, 4].map(Some));
    }

    #[test]
    fn a_step_counts_in_pictures_of_the_display() {
        let step = Elapsed::new(16, 0.0166666);
        assert!((step.pictures - 0.96).abs() < 1e-4 && (step.rate - 60.0).abs() < 1e-2, "{step:?}");
    }

    /// Looks along -y from the origin, z up: the view of a camera actor that was not turned.
    const VIEW: Mat34 = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0]];

    #[test]
    fn a_thing_turns_to_the_eye() {
        let mut place = Transform::default();
        place.set_position([0.0, -10.0, 0.0]);
        let turned = facing(&place, &VIEW, false);
        assert_eq!(turned.rotation, [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(turned.position, place.position);

        // Upright: seen from above, it does not lean back.
        place.set_position([0.0, -10.0, -10.0]);
        assert_eq!(facing(&place, &VIEW, true).rotation, turned.rotation);
        // From straight above there is no side to turn to.
        place.set_position([0.0, 0.0, -10.0]);
        assert_eq!(facing(&place, &VIEW, true), place);
    }

    #[test]
    fn a_reflection_depends_on_the_direction_only() {
        assert_eq!(reflection(&VIEW, [0.0, 1.0, 0.0]), [0.5, 0.5]);
        assert_eq!(reflection(&VIEW, [1.0, 0.0, 0.0]), [1.0, 0.5]);
        assert_eq!(reflection(&VIEW, [0.0, 0.0, 1.0]), [0.5, 0.0]);
    }

    #[test]
    fn only_a_faint_thing_is_blended() {
        let surfaces = Surfaces { textures: vec![], surfaces: vec![surface()] };
        let blend = |opacity| surfaces.material(SurfaceId(0), Manner { opacity, ..Manner::PLAIN }).blend;
        assert_eq!([blend(1.0), blend(0.98), blend(0.97)], [Blend::Opaque, Blend::Opaque, Blend::Alpha]);
    }
}
