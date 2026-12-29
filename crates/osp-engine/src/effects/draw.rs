//! Puts effects into the draw list.

use super::*;
use crate::draw::{TextureId, Anchor, Blend, ButtonPicture, Buttons, Cull, DrawList, Material, Rgba8, Space, Vertex, What, Wrap, IDENTITY};
use crate::look::{surface, Manner as DrawManner, SurfaceId, Surfaces};

/// The corners of everything that has one picture: up and to the right first, then against the clock.
const CORNERS: [[f32; 2]; 4] = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
const TRIANGLES: [[u16; 3]; 2] = [[0, 1, 2], [3, 2, 0]];
/// Its place among the pictures of the letters.
const KEY_TO_HIT: usize = 800 + (b'T' - b' ') as usize;
/// Strips of a beam.
const BEAM_WIDTH: f32 = 0.3;

fn opacity(of_255: f32) -> f32 {
    (of_255 * 0.003_921_569).clamp(0.0, 1.0)
}

fn uv([x, y]: [f32; 2]) -> [f32; 2] {
    [(x + 1.0) * 0.5, (1.0 - y) * 0.5]
}

/// The looks of a level and which of them each [`Picture`] is.
#[derive(Clone, Copy)]
pub struct Looks<'a> {
    pub surfaces: &'a Surfaces,
    pub of_pictures: &'a [SurfaceId],
}

impl Looks<'_> {
    /// Material and colour. `frame`: which picture of a sequence, if it has a time of its own.
    fn of(&self, picture: Id<Picture>, of_255: f32, frame: Option<usize>) -> (Material, Rgba8) {
        let surface = self.of_pictures[picture.index()];
        // They can grow faint, whatever their surface says.
        let manner = DrawManner { opacity: opacity(of_255), flags: !surface::OPAQUE, ..DrawManner::PLAIN };
        let material = self.surfaces.material_at(surface, manner, frame);
        let color = self.surfaces.surface(surface).color_of_a_sprite(manner);
        (Material { cull: Cull::None, decal: false, ..material }, color)
    }
}

impl Effects {
    /// Adds the particles to the last view. `rate`: pictures of the display per second.
    pub fn draw_particles(&self, looks: Looks, rate: f32, list: &mut DrawList) {
        // Until time has gone by for them.
        if self.step == 0.0 && !list.early_particles {
            return;
        }
        for p in &self.particles {
            let Some(picture) = p.picture else { continue };
            if p.manner.motion == Motion::Rectangle {
                let [_, _, width, height] = list.views.last().expect("a view before the particles").rect;
                let rect = [p.position[0], p.position[1], p.way[0], p.way[1]];
                let quad = Quad { rect, picture: None, opacity: p.opacity, color: None, nearness: 1.0, button: None };
                quad.draw(looks, [width, height], list);
                continue;
            }
            let frame = self.pictures[picture.index()].at(p.picture_began as f32, self.shown_pictures, rate).0;
            let (material, color) = looks.of(picture, p.opacity, Some(frame));
            let first = list.item_count();
            // `across` and `up` lead from the middle to the edges.
            let mut in_world = |middle: Vec3, across: Vec3, up: Vec3| {
                let corner = |c: [f32; 2]| Vertex {
                    pos: std::array::from_fn(|i| middle[i] - across[i] * c[0] + up[i] * c[1]),
                    uv: uv(c),
                    color,
                };
                let space = Space::World { object_to_world: IDENTITY };
                list.push(space, material, &CORNERS.map(corner), &TRIANGLES);
            };
            let [width, height] = p.size;
            match p.manner.look {
                Look::Flat => in_world(p.position, [width, 0.0, 0.0], [0.0, -height, 0.0]),
                Look::Along => {
                    let (across, up) = sides_of(p.way);
                    in_world(p.position, scale(across, width), scale(up, height));
                }
                Look::Beam => {
                    let Some(beam) = p.beam() else { continue };
                    let along = scale(beam.along, beam.half_length);
                    in_world(beam.middle, scale(beam.side, BEAM_WIDTH), along);
                    in_world(beam.middle, scale(cross(beam.along, beam.side), BEAM_WIDTH), along);
                }
                Look::Facing | Look::Standing => {
                    let up = if p.manner.look == Look::Standing { height } else { 0.0 };
                    let center = [p.position[0], p.position[1], p.position[2] + up];
                    // The view's x points to the left.
                    let corner = |c: [f32; 2]| Vertex { pos: [-c[0] * width, c[1] * height, 0.0], uv: uv(c), color };
                    list.push(Space::Billboard { center }, material, &CORNERS.map(corner), &TRIANGLES);
                }
            }
            list.note(What::Particle(p.position), opacity(p.opacity), first);
        }
    }

    /// Whether the game tells of the key for hitting by itself: beside what somebody says, or in a text such as the one at the televisions.
    pub fn shows_key_to_hit(&self, looks: Looks, prompts: &Prompts) -> bool {
        let of_a_text = Buttons(Wish::ALL.map(|wish| ButtonPicture { texture: TextureId(wish as u32), width: 1.0 }));
        let hit = Wish::Hit.picture(&of_a_text).texture;
        let key = self.key_to_hit(looks);
        self.overlay_with(false, &[], Some((prompts, &of_a_text, 1.0))).iter().any(|q| q.button == Some(hit) || key.is_some() && texture(looks, q.picture) == key)
    }

    fn key_to_hit(&self, looks: Looks) -> Option<TextureId> {
        texture(looks, *self.alphabets.get(KEY_TO_HIT)?)
    }

    /// Adds what lies over the picture to the last view, which has to be the whole screen.
    /// `exchanged`: other letters for some lines, by their numbers. `prompts`: where the texts name
    /// buttons, for a list that asks for their pictures.
    pub fn draw_overlay(
        &self,
        is_paused: bool,
        exchanged: &[(usize, Exchanged)],
        looks: Looks,
        prompts: &Prompts,
        list: &mut DrawList,
    ) {
        let screen = list.screen;
        let buttons = list.buttons;
        let instead = buttons.as_ref().map(|b| (prompts, b, screen[1] / screen[0]));
        let mut quads = self.overlay_with(is_paused, exchanged, instead);
        if let Some(buttons) = &buttons {
            // The key for hitting also stands alone on the screen, as the picture that the last alphabet has of it.
            let key = self.key_to_hit(looks);
            let is_key = |q: &&mut Quad| key.is_some() && texture(looks, q.picture) == key;
            quads.iter_mut().filter(is_key).for_each(|q| q.show_instead(Wish::Hit.picture(buttons), screen[1] / screen[0]));
        }
        quads.iter().for_each(|quad| quad.draw(looks, screen, list));
    }
}

impl Effects {
    /// Adds lines that the game does not know to the last view, like [`Self::draw_overlay`].
    pub fn draw_own_lines(&self, lines: &[OwnLine], looks: Looks, list: &mut DrawList) {
        let screen = list.screen;
        let buttons = list.buttons;
        let quads = self.own_lines(lines, buttons.as_ref().map(|b| (b, screen[1] / screen[0])));
        quads.iter().for_each(|quad| quad.draw(looks, screen, list));
    }
}

fn texture(looks: Looks, picture: Option<Id<Picture>>) -> Option<TextureId> {
    looks.surfaces.texture_of(looks.of_pictures[picture?.index()])
}

impl Quad {
    /// Puts a picture of a button in its place, as high as it is and around the same middle.
    fn show_instead(&mut self, button: ButtonPicture, shape: f32) {
        let [left, top, right, bottom] = self.rect;
        let (middle, half) = ((left + right) / 2.0, (bottom - top) * button.width * shape / 2.0);
        self.rect = [middle - half, top, middle + half, bottom];
        (self.picture, self.color, self.button) = (None, None, Some(button.texture));
    }

    /// `size`: what a hundred hundredths are, in pixels.
    fn draw(&self, looks: Looks, size: [f32; 2], list: &mut DrawList) {
        let black = Material { blend: Blend::Alpha, depth_test: false, depth_write: false, ..Material::default() };
        let (material, Rgba8([r, g, b, alpha])) = match self.picture {
            Some(picture) => looks.of(picture, self.opacity, None),
            None if self.button.is_some() => {
                let white = Rgba8([255, 255, 255, (opacity(self.opacity) * 255.0) as u8]);
                (Material { texture: self.button, wrap: [Wrap::Clamp; 2], ..black }, white)
            }
            None => (black, Rgba8([0, 0, 0, (opacity(self.opacity) * 255.0) as u8])),
        };
        let [r, g, b] = self.color.map_or([r, g, b], Color::rgb);
        let [left, top, right, bottom] = self.rect;
        let pixel = |hundredths: f32, size: f32| hundredths * 0.01 * size;
        let corner = |c: [f32; 2]| Vertex {
            pos: [
                pixel(if c[0] > 0.0 { right } else { left }, size[0]),
                pixel(if c[1] > 0.0 { top } else { bottom }, size[1]),
                0.0,
            ],
            uv: uv(c),
            color: Rgba8([r, g, b, alpha]),
        };
        let covers_all = left <= 0.0 && right >= 100.0;
        let anchor = if covers_all && self.picture.is_none() && self.button.is_none() { Anchor::Stretch } else { Anchor::Center };
        let space = Space::Screen { anchor, depth: 0.25 / self.nearness };
        let first = list.item_count();
        list.push(space, material, &CORNERS.map(corner), &TRIANGLES);
        list.note(What::Flat(self.rect), opacity(self.opacity), first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A black rectangle, as a level fades in from.
    #[test]
    fn the_first_picture_has_no_particles_unless_somebody_wants_them() {
        let surfaces = Surfaces::default();
        let looks = Looks { surfaces: &surfaces, of_pictures: &[] };
        let camera = crate::draw::Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
        let view = crate::draw::View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] };
        let black = Quad { rect: [0.0, 0.0, 100.0, 50.0], picture: None, opacity: 255.0, color: None, nearness: 1.0, button: None };
        let mut effects = Effects::default();
        let manner = crate::effects::Manner {
            motion: Motion::Rectangle,
            growth: Growth::No,
            fade: Fade::No,
            look: Look::Facing,
            is_timed: false,
            splashes: false,
            is_crowd: false,
        };
        effects.particles.push(Particle {
            manner,
            position: [black.rect[0], black.rect[1], 0.0],
            way: [black.rect[2], black.rect[3], 0.0],
            is_over: false,
            began: 0.0,
            picture_began: 0,
            start: [0.0; 3],
            size: [1.0; 2],
            limit: 0.0,
            opacity: 255.0,
            picture: Some(Id::new(0)),
        });
        let shown = |effects: &Effects, early_particles: bool| {
            let mut list = DrawList { screen: [640.0, 480.0], early_particles, views: vec![view.clone()], ..DrawList::default() };
            effects.draw_particles(looks, 60.0, &mut list);
            list.views[0].items.len()
        };
        assert_eq!([shown(&effects, false), shown(&effects, true)], [0, 1]);
        effects.step = 0.016;
        assert_eq!([shown(&effects, false), shown(&effects, true)], [1, 1]);
    }
}
