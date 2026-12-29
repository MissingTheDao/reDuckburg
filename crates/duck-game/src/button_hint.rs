//! The button that does something here: to talk to somebody, to step on a plate, to open a door. Donald thinks of it, in the bubble in which he dreams of
//! Daisy when he is left alone for long.
//!
//! The scripts say when. Everybody who waits for the player asks for the key, but only when all else is as it has to be; see
//! [`Minds::offers`](osp_engine::ai::mind::Minds::offers).

use crate::extra_lines::plates::is_players;
use osp_engine::draw::{Blend, ButtonPicture, Cull, DrawList, Material, Rgba8, Space, TextureId, Vertex, View, Wrap};
use osp_engine::world::{Actor, Content, World};
use osp_image::Id;

/// Seconds from beat to beat.
const BEAT: f32 = 1.1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ButtonHint {
    /// How far it is there, from 0 to 1.
    before: f32,
    now: f32,
    /// How long it has been there, in beats.
    beats: f32,
    /// Of the last step, in beats.
    last: f32,
    /// Who waited last, and where.
    other: Option<[f32; 3]>,
}

/// It swells quickly and sinks back slowly, once in every beat. As a multiple of its size.
fn pulse(beats: f32) -> f32 {
    const LARGER: f32 = 0.12;
    const RISES: f32 = 0.25;
    let at = beats.rem_euclid(1.0);
    let way = if at < RISES { at / RISES } else { (1.0 - at) / (1.0 - RISES) };
    1.0 + LARGER * way * way * (3.0 - 2.0 * way)
}

impl ButtonHint {
    /// After each step of the game. `is_told`: the game shows the button by itself.
    pub fn step(&mut self, world: &World, is_told: bool, seconds: f32) {
        let is_players = world.play.hero.is_some_and(|hero| is_players(world, hero));
        let is_quiet = is_players && !world.play.is_paused && !world.play.is_away && !world.effects.hides_scene && world.session.departure.is_none();
        // Kept while the bubble goes away.
        let place = |a: &Id<Actor>| Some(world.transforms[world.nodes.iter().position(|n| matches!(n.content, Content::Actor(b) if b == *a)).and_then(|n| world.nodes[n].to_world)?.index()].position);
        self.other = world.minds.offers.first().and_then(place).or(self.other);
        self.turn(is_quiet && !is_told && !world.minds.offers.is_empty(), seconds);
    }

    fn turn(&mut self, is_wanted: bool, seconds: f32) {
        /// Some scripts look only while Donald stands still: a step that is made in between is not worth a flicker.
        const COMES: f32 = 0.3;
        const GOES: f32 = 0.2;
        self.before = self.now;
        self.last = seconds / BEAT;
        // Each time it begins with a beat.
        self.beats = if self.before > 0.0 { self.beats + self.last } else { 0.0 };
        self.now = (self.now + if is_wanted { seconds / COMES } else { -seconds / GOES }).clamp(0.0, 1.0);
    }

    /// Adds it to the last view, which has to be the one of the scene. `cloud`: the game's picture of the bubble. Without it the button stands alone.
    pub fn draw(&self, world: &World, picture: ButtonPicture, cloud: Option<TextureId>, moment: f32, list: &mut DrawList) {
        /// Above his feet: at the side of his cap.
        const HEIGHT: f32 = 2.25;
        let place = world.play.hero.and_then(|hero| world.nodes[hero.index()].to_world).map(|t| world.transforms[t.index()].position);
        // He has only one bubble at a time.
        let dreams = |list: &DrawList| cloud.is_some() && list.views.last().is_some_and(|v| v.items.iter().any(|i| i.material.texture == cloud));
        if let Some([x, y, z]) = place.filter(|_| !dreams(list)) {
            self.draw_at([x, y, z + HEIGHT], picture, cloud, moment, list);
        }
    }

    fn draw_at(&self, center: [f32; 3], picture: ButtonPicture, cloud: Option<TextureId>, moment: f32, list: &mut DrawList) {
        /// The clouds from his head up to the large one with the button: to the right, up, and half of the size, in pixels of the 480 that the original
        /// has. All is as large wherever the camera stands.
        const CLOUDS: [[f32; 3]; 3] = [[11.0, 4.0, 3.5], [19.0, 12.0, 5.5], [42.0, 36.0, 24.0]];
        /// Half of the button's height, in the cloud and alone.
        const IN_IT: f32 = 12.5;
        const ALONE: f32 = 15.0;
        const DARK: [u8; 3] = [24, 34, 66];
        let shown = self.before + (self.now - self.before) * moment;
        if shown <= 0.0 {
            return;
        }
        let scene = list.views.last().expect("the view of the scene");
        let (camera, rect) = (scene.camera, scene.rect);
        let [a, b, c, d] = camera.world_to_view[2];
        let depth = a * center[0] + b * center[1] + c * center[2] + d;
        if depth <= camera.near {
            return;
        }
        let pixel = camera.scale.map(|s| depth / s.abs());
        // Not before the face of who stands at that side. The view has its x to the left.
        const BESIDE: f32 = 0.6;
        let [a, b, c, _] = camera.world_to_view[0];
        let is_right = |o: [f32; 3]| -(a * (o[0] - center[0]) + b * (o[1] - center[1]) + c * (o[2] - center[2])) > BESIDE;
        let side = if self.other.is_some_and(is_right) { -1.0 } else { 1.0 };
        let beat = pulse(self.beats - self.last * (1.0 - moment));
        // A view of its own, over the scene: nothing that drifts before it covers the button.
        list.views.push(View { rect, camera, clear: None, items: vec![] });
        let mut add = |texture, [right, up]: [f32; 2], [w, h]: [f32; 2], [r, g, b]: [u8; 3], opacity: f32| {
            let color = Rgba8([r, g, b, (opacity * 255.0).round() as u8]);
            // The view's x points to the left.
            let corner = |x: f32, y: f32| Vertex { pos: [-(right + x * w) * pixel[0], (up + y * h) * pixel[1], 0.0], uv: [(x + 1.0) / 2.0, (1.0 - y) / 2.0], color };
            let material = Material { texture: Some(texture), wrap: [Wrap::Clamp; 2], blend: Blend::Alpha, cull: Cull::None, depth_test: false, depth_write: false, ..Material::default() };
            list.push(Space::Billboard { center }, material, &[corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0)], &[[0, 1, 2], [3, 2, 0]]);
        };
        let Some(cloud) = cloud else {
            let half = ALONE * (0.7 + 0.3 * shown) * beat;
            return add(picture.texture, [0.0, ALONE * 1.1 + 8.0], [half * picture.width, half], [255; 3], shown);
        };
        // One after the other, as in the dream.
        let grown = [0.0, 1.0, 2.0].map(|n| (shown * 3.0 - n).clamp(0.0, 1.0));
        for ([right, up, half], grown) in CLOUDS.into_iter().zip(grown).filter(|(_, grown)| *grown > 0.0) {
            let is_large = half > IN_IT;
            let size = grown * if is_large { beat } else { 1.0 };
            // Of what is equally far away the newest is drawn first, as in the original.
            if is_large {
                let half = IN_IT * size;
                add(picture.texture, [right * side, up], [half * picture.width, half], DARK, grown);
            }
            add(cloud, [right * side, up], [half * size; 2], [255; 3], 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::draw::{Camera, View, IDENTITY};

    fn shown(hint: ButtonHint, moment: f32) -> f32 {
        hint.before + (hint.now - hint.before) * moment
    }

    #[test]
    fn it_comes_quickly_goes_a_little_slower_and_stays_within_its_bounds() {
        let mut hint = ButtonHint::default();
        (0..12).for_each(|_| hint.turn(true, 1.0 / 60.0));
        assert!(shown(hint, 0.5) < shown(hint, 1.0) && hint.now < 1.0);
        (0..9).for_each(|_| hint.turn(true, 1.0 / 60.0));
        assert_eq!((hint.before, hint.now), (1.0, 1.0));
        hint.turn(false, 1.0 / 60.0);
        assert!(hint.now > 0.9, "one step without it is hardly seen");
        (0..20).for_each(|_| hint.turn(false, 1.0 / 60.0));
        assert_eq!((hint.before, hint.now, hint.beats), (0.0, 0.0, 0.0));
    }

    #[test]
    fn it_beats_softly_and_without_a_jump() {
        let sizes: Vec<f32> = (0..=200).map(|i| pulse(i as f32 / 100.0)).collect();
        assert!(sizes.iter().all(|s| (1.0..=1.1201).contains(s)));
        assert!(sizes.windows(2).all(|s| (s[1] - s[0]).abs() < 0.012));
        assert_eq!([0.0, 0.25, 1.0, 1.25].map(pulse), [1.0, 1.12, 1.0, 1.12]);
    }

    #[test]
    fn it_is_as_large_near_as_far_and_not_there_behind_the_eye() {
        let height = |z: f32, cloud: Option<TextureId>| {
            let camera = Camera { world_to_view: IDENTITY, scale: [400.0; 2], center: [320.0, 240.0], near: 0.5 };
            let mut list = DrawList { views: vec![View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }], ..Default::default() };
            let hint = ButtonHint { before: 1.0, now: 1.0, ..ButtonHint::default() };
            hint.draw_at([0.0, 0.0, z], ButtonPicture { texture: TextureId(1), width: 1.0 }, cloud, 1.0, &mut list);
            list.vertices.first_chunk::<3>().map(|[a, _, c]| (a.pos[1] - c.pos[1]) / z * 400.0).map(|h| (h, list.views.iter().map(|v| v.items.len()).sum::<usize>()))
        };
        for (cloud, size, pictures) in [(None, 30.0, 1), (Some(TextureId(2)), 7.0, 4)] {
            for z in [5.0, 50.0] {
                let (height, count) = height(z, cloud).expect("it is there");
                assert!((height - size).abs() < 1e-3 && count == pictures, "{height} at {z}, {count}");
            }
            assert_eq!(height(-5.0, cloud), None);
        }
    }

    #[test]
    fn it_is_not_before_the_face_of_somebody_beside_him() {
        // The view has its x to the left, so somebody at -2 stands to the right in the picture.
        let middle = |other: Option<[f32; 3]>| {
            let camera = Camera { world_to_view: IDENTITY, scale: [400.0; 2], center: [320.0, 240.0], near: 0.5 };
            let mut list = DrawList { views: vec![View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }], ..Default::default() };
            let hint = ButtonHint { before: 1.0, now: 1.0, other, ..ButtonHint::default() };
            hint.draw_at([0.0, 0.0, 10.0], ButtonPicture { texture: TextureId(1), width: 1.0 }, Some(TextureId(2)), 1.0, &mut list);
            -list.vertices.iter().map(|v| v.pos[0]).sum::<f32>()
        };
        assert!(middle(None) > 0.0 && middle(Some([2.0, 0.0, 10.0])) > 0.0 && middle(Some([-0.1, 0.0, 10.0])) > 0.0);
        assert!(middle(Some([-2.0, 0.0, 10.0])) < 0.0);
    }
}
