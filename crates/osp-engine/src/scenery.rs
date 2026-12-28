//! What a level's sectors look like: the things in them that never move on their own, with the light that the level's
//! authors baked into their corners, and each sector's fog.
//!
//! Not here yet, and counted in [`Scenery::left_out`] when a level needs it: mirrors, sprites inside meshes, light that is
//! added while the game runs, and the fading of far things.

use crate::draw::{self, DrawList, Fills, Fog, Rgba8, View};
use crate::light::Light;
use crate::look::{matrix, Manner, Mesh, Reader, SurfaceId, Surfaces};
use crate::math::*;
use crate::scene::SceneNode;
use crate::seen::Sight;
use crate::sight::NO_SHADOWS;
use crate::transform::Transform;
use crate::world::World;
use osp_image::{orig_struct, Id, LayoutError};
use std::collections::BTreeMap;

/// One thing at one place, and the light on its points.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    node: Id<SceneNode>,
    mesh: Mesh,
    light: Vec<Vec3>,
}

#[derive(Clone, Debug, PartialEq)]
struct Room {
    /// Other sectors that can be seen from this one, in the order in which they are drawn.
    in_sight: Vec<Id<SceneNode>>,
    fog: Option<Fog>,
    /// What is seen where nothing is.
    emptiness: Rgba8,
    /// On actors.
    lights: Vec<Light>,
    pieces: Vec<Piece>,
}

/// The scenery of a level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scenery {
    rooms: Vec<(Id<SceneNode>, Room)>,
    /// Stands behind everything, everywhere in the level.
    pub backdrop: Option<SurfaceId>,
    /// What the level has but is not drawn, and how often.
    pub left_out: BTreeMap<&'static str, usize>,
}

/// A sector that is drawn, for its actors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InSight<'a> {
    pub sector: Id<SceneNode>,
    pub lights: &'a [Light],
    pub fog: Option<Fog>,
    /// Whether the game does not draw it: see [`crate::sides`].
    pub fills: Fills,
}

/// Flags of a scene node.
const HIDDEN: u32 = 0x02;

orig_struct! {
    /// The kind of light that is fog.
    #[derive(Clone, Debug, PartialEq)]
    struct FogLight: 0x100 {
        0x08 kind: u32,
        0x0c ends: [f32; 2],
        0x18 density_near: f32,
        0x94 color: Vec3,
        0xe8 density_far: f32,
        0xf0 emptiness: Vec3,
    }
}

const FOG_LIGHT: u32 = 6;

type Read<T> = Result<T, LayoutError>;

struct Builder<'a, 'b> {
    reader: &'b mut Reader<'a>,
    left_out: BTreeMap<&'static str, usize>,
}

impl<'a> std::ops::Deref for Builder<'a, '_> {
    type Target = Reader<'a>;
    fn deref(&self) -> &Reader<'a> {
        self.reader
    }
}

impl std::ops::DerefMut for Builder<'_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.reader
    }
}

impl Builder<'_, '_> {
    fn leave_out(&mut self, what: &'static str) {
        *self.left_out.entry(what).or_default() += 1;
    }

    /// The mesh for the shortest distance: no level has others for its scenery.
    fn piece(&mut self, node: Id<SceneNode>, thing: u32) -> Read<Option<Piece>> {
        let [look, light]: [u32; 2] = self.read(thing)?;
        let look: u32 = self.read(look)?;
        if self.read::<i16>(look + 4)? != 1 {
            self.leave_out("simpler meshes for the distance");
        }
        let meshes: u32 = self.read(look + 0x0c)?;
        let mesh: u32 = self.read(meshes)?;
        if mesh == 0 {
            return Ok(None);
        }
        if light == 0 || self.read::<i16>(light)? < 1 {
            self.leave_out("things without baked light");
            return Ok(None);
        }
        let light: u32 = self.read(light + 4)?;
        let light: u32 = self.read(light + 4)?;
        let mesh = self.mesh(mesh)?;
        if mesh.unknown_parts > 0 {
            self.leave_out("parts of shapes");
        }
        let colors = self.baked_light(light, mesh.point_count())?;
        Ok(Some(Piece { node, mesh, light: colors }))
    }

    /// A node's own look, then its children's.
    fn pieces(&mut self, world: &World, node: Id<SceneNode>, into: &mut Vec<Piece>) -> Read<()> {
        const THING: u32 = 0x20;
        const MIRROR: u32 = 0x40;
        let at = self.link.addr(Some(node))?;
        let [kind, content]: [u32; 2] = self.read(at)?;
        if world.nodes[node.index()].flags & HIDDEN == 0 {
            // What to draw of a node and how; the opacity.
            let plain = (self.read::<u32>(at + 0x2c)?, self.read::<f32>(at + 0x38)?) == (u32::MAX, 255.0);
            if matches!(kind, THING | MIRROR) && !plain {
                self.leave_out("things with a look of their own");
            }
            match kind {
                THING => into.extend(self.piece(node, content)?),
                MIRROR => self.leave_out("mirrors"),
                _ => {}
            }
        }
        for child in world.children(node) {
            self.pieces(world, child, into)?;
        }
        Ok(())
    }

    fn room(&mut self, world: &World, node: Id<SceneNode>) -> Read<Room> {
        /// Seen only when a script switches it on.
        const ON_DEMAND: u8 = 2;
        let at = self.link.addr(Some(node))?;
        let at: u32 = self.read(at + 4)?;
        let mut in_sight = vec![];
        let first = self.read(at + 0x24)?;
        for element in self.list(first, 8)? {
            let other: Option<Id<SceneNode>> = self.read(element + 4)?;
            if self.read::<u8>(element + 2)? != ON_DEMAND {
                in_sight.extend(other);
            }
        }
        let mut lights = vec![];
        let mut fogs = vec![];
        let first = self.read(at + 0x0c)?;
        for element in self.list(first, 4)? {
            let light: u32 = self.read(element)?;
            if self.read::<u32>(light + 8)? == FOG_LIGHT {
                fogs.push(self.read::<FogLight>(light)?);
            }
            let light = Light::on_actors(&self.read(light)?);
            match light {
                Some(Ok(light)) => lights.push(light),
                Some(Err(_)) => self.leave_out("lamps with a cone or a box"),
                None => {}
            }
        }
        if self.read::<u32>(at + 0x18)? != 0 {
            self.leave_out("lights that move");
        }
        if self.read::<u32>(at + 0x80)? != 0 {
            self.leave_out("skies");
        }
        if self.read::<f32>(at + 0x78)? != 0.0 {
            self.leave_out("sectors that end in the distance");
        }
        let light = fogs.first();
        let fog = light.map(|l| Fog {
            near: l.ends[0].min(l.ends[1]),
            far: l.ends[0].max(l.ends[1]),
            density: [l.density_near, l.density_far].map(|d| d.clamp(0.0, 255.0) / 255.0),
            color: l.color,
        });
        let [r, g, b] = light.map_or([0; 3], |l| l.emptiness.map(|c| (c * 255.0) as u8));
        let mut pieces = vec![];
        self.pieces(world, node, &mut pieces)?;
        Ok(Room { in_sight, fog, emptiness: Rgba8([r, g, b, 0xff]), lights, pieces })
    }
}

impl Scenery {
    /// Reads the look of all sectors of a world that was loaded from the same image.
    pub fn load(world: &World, reader: &mut Reader) -> Read<Self> {
        let mut builder = Builder { reader, left_out: BTreeMap::new() };
        let mut rooms = vec![];
        for sector in world.sector_root.into_iter().flat_map(|root| world.children(root)) {
            rooms.push((sector, builder.room(world, sector)?));
        }
        Ok(Self { rooms, backdrop: None, left_out: builder.left_out })
    }

    fn room(&self, sector: Id<SceneNode>) -> Option<&Room> {
        self.rooms.iter().find(|(node, _)| *node == sector).map(|(_, room)| room)
    }

    /// The sectors that are drawn from one, itself first, and what their actors stand in.
    pub fn in_sight(&self, sector: Id<SceneNode>) -> impl Iterator<Item = InSight<'_>> {
        self.in_sight_with(sector, &[])
    }

    /// The same, and `besides` other rooms.
    pub fn in_sight_with(&self, sector: Id<SceneNode>, besides: &[(Id<SceneNode>, Fills)]) -> impl Iterator<Item = InSight<'_>> {
        let own = self.rooms(sector).into_iter().map(|room| (room, Fills::No));
        own.chain(besides.to_vec()).filter_map(|(sector, fills)| {
            let room = self.room(sector)?;
            Some(InSight { sector, lights: &room.lights, fog: room.fog, fills })
        })
    }

    /// The sectors that the game draws from one, itself first.
    pub fn rooms(&self, sector: Id<SceneNode>) -> Vec<Id<SceneNode>> {
        let own = self.room(sector);
        own.map(|_| sector).into_iter().chain(own.into_iter().flat_map(|room| &room.in_sight).copied()).collect()
    }

    /// Whether anything of a sector lies in a space. Its scenery can reach farther than its own box.
    pub fn reaches_into(&self, world: &World, sector: Id<SceneNode>, sight: &Sight) -> bool {
        world.sees_room(sector, sight) || self.room(sector).is_some_and(|room| room.pieces.iter().any(|piece| world.sees_scenery(piece.node, sight)))
    }

    /// A view from a sector with everything that can be seen from there. The world's transforms must be up to date.
    pub fn draw(&self, world: &World, surfaces: &Surfaces, sector: Id<SceneNode>, camera: draw::Camera, list: &mut DrawList) {
        self.draw_with(world, surfaces, sector, camera, None, list);
    }

    /// The same, and `besides` rooms that the game does not draw from there: see [`crate::sides`]. Of these only what lies in the given space,
    /// and only where the game's own rooms leave the picture empty.
    pub fn draw_with(&self, world: &World, surfaces: &Surfaces, sector: Id<SceneNode>, camera: draw::Camera, besides: Option<(&[(Id<SceneNode>, Fills)], &Sight)>, list: &mut DrawList) {
        const BLACK: Rgba8 = Rgba8([0, 0, 0, 0xff]);
        let own = self.room(sector);
        let emptiness = own.filter(|_| self.backdrop.is_none()).map_or(BLACK, |room| room.emptiness);
        list.views.push(View {
            rect: [0.0, 0.0, list.screen[0], list.screen[1]],
            camera,
            clear: Some(emptiness).filter(|_| !world.effects.hides_scene),
            items: vec![],
        });
        // Behind the menu of a level there is only what never stops, and another ground: see `effects::backcloth`.
        if world.effects.hides_scene {
            return;
        }
        if let Some(backdrop) = self.backdrop {
            surfaces.draw_backdrop(backdrop, list);
        }
        let own = self.rooms(sector).into_iter().map(|room| (room, Fills::No, None));
        let besides = besides.into_iter().flat_map(|(rooms, sight)| rooms.iter().map(move |(room, fills)| (*room, *fills, Some(sight))));
        for (sector, fills, within) in own.chain(besides) {
            let Some(room) = self.room(sector) else { continue };
            list.fills = fills;
            let flashes = world.flashing.contains(&sector);
            for piece in &room.pieces {
                if within.or(list.sight.as_ref()).is_some_and(|sight| !world.sees_scenery(piece.node, sight)) {
                    continue;
                }
                let fog = room.fog.map(|fog| list.add_fog(fog));
                let place = world.nodes[piece.node.index()].to_world.expect("a transform");
                let wave = world.effects.wave_for(world.nodes[piece.node.index()].drawing);
                let manner = Manner { fog, flashes, wave, brighter: world.session.brighter(), ..Manner::PLAIN };
                let first = list.item_count();
                list.takes_shadows = world.nodes[piece.node.index()].flags & NO_SHADOWS == 0;
                piece.mesh.draw(surfaces, &world.transforms[place.index()], &piece.light, manner, list);
                list.note(draw::What::Shape { node: piece.node, other: None, version: 0 }, 1.0, first);
            }
        }
        list.takes_shadows = false;
        list.fills = Fills::No;
    }
}

/// A camera actor's place with the axes of a view.
pub(crate) fn seen_from(place: &Transform) -> Transform {
    let [x, y, z] = if place.kind < crate::transform::Kind::Rigid { IDENTITY } else { place.rotation };
    let mut seen_from = Transform::default();
    // The actor's own y points backwards, its z up.
    seen_from.set_rotation([x, z, y.map(|c| -c)]);
    seen_from.set_position(place.point([0.0; 3]));
    seen_from
}

/// What a camera actor at `place` sees. `opening` is the angle between the left and the right edge of the picture.
pub fn camera(place: &Transform, opening: f32, screen: [f32; 2]) -> draw::Camera {
    /// The angle between top and bottom is this part of `opening`.
    const HEIGHT: f32 = 0.75;
    const NEAR: f32 = 0.25;
    let focus = |size: f32, angle: f32| -(Wide::from(size) * 0.5 / tan(Wide::from(angle) * 0.5)) as f32;
    draw::Camera {
        world_to_view: matrix(&seen_from(place).rigid_inverse()),
        // Both turned around: the view's x points to the left, its y up.
        scale: [focus(screen[0], opening), focus(screen[1], opening * HEIGHT)],
        center: [screen[0] * 0.5, screen[1] * 0.5],
        near: NEAR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{Blend, Space, Wrap};
    use crate::look::TextureName;
    use crate::random::Random;
    use crate::world::Clock;
    use osp_image::{Image, Link, Region, RegionKind};

    #[test]
    fn rooms_at_the_sides_are_those_next_to_the_games_own_until_they_leave_the_picture() {
        use crate::sides::Sides;
        // Five rooms in a row, each sees only the next one.
        let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(Id::<SceneNode>::new);
        let room = |next: &[Id<SceneNode>]| Room { in_sight: next.to_vec(), fog: None, emptiness: Rgba8::WHITE, lights: vec![], pieces: vec![] };
        let scenery = Scenery { rooms: vec![(a, room(&[b])), (b, room(&[c])), (c, room(&[d])), (d, room(&[e])), (e, room(&[]))], ..Scenery::default() };
        assert_eq!(scenery.rooms(a), [a, b]);
        let mut sides = Sides::default();
        // From a room at a place: what is besides the game's own, with only some in the picture.
        let mut look = |from, x: f32, there: &[Id<SceneNode>]| {
            sides.look(&scenery, from, [x, 0.0, 0.0], |room| there.contains(&room)).to_vec()
        };
        let all = [a, b, c, d, e];
        assert_eq!(look(a, 0.0, &all), [c, d], "two away from the game's own, and no farther");
        assert_eq!(look(b, 0.5, &all), [d, e, a], "what the game itself showed before stays, too");
        assert_eq!(look(e, 1.0, &all), [b, c, d, a], "so does what was besides");
        assert_eq!(look(e, 1.0, &[b, c]), [b, c], "until it has left the picture");
        assert_eq!(look(e, 9.0, &all), [], "the camera has jumped");
    }

    #[test]
    fn a_camera_looks_against_its_y() {
        let mut place = Transform::default();
        place.set_position([10.0, 20.0, 30.0]);
        let camera = camera(&place, 1.5, [640.0, 480.0]);
        let seen = |p: Vec3| {
            let [x, y, z] = camera.world_to_view.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
            [x / z * camera.scale[0] + camera.center[0], y / z * camera.scale[1] + camera.center[1], z]
        };
        assert_eq!(seen([10.0, 15.0, 30.0]), [320.0, 240.0, 5.0]);
        let [left, _, _] = seen([10.0 + 5.0 * 0.75f32.tan(), 15.0, 30.0]);
        let [_, top, _] = seen([10.0, 15.0, 30.0 + 5.0 * 0.5625f32.tan()]);
        assert!(left.abs() < 1e-3 && top.abs() < 1e-3, "{left} {top}");
    }

    const BASE: u32 = 0x1_0000;

    /// A level with two sectors that see each other. The first has one triangle, two units up, and a hidden one below it.
    fn level() -> Image {
        let mut image = Image::new();
        let region = Region { base: BASE, kind: RegionKind::Other, name: String::new(), bytes: vec![0; 0x2000] };
        image.add_region(region).unwrap();
        let [root, a, b, thing, hidden] = [0, 0x50, 0xa0, 0xf0, 0x140].map(|x| BASE + x);
        let [sector_a, sector_b, look, light, mesh, texture] = [0x200, 0x300, 0x400, 0x500, 0x600, 0x700].map(|x| BASE + x);
        let mut put = |at: u32, values: &[u32]| {
            for (i, v) in (0u32..).zip(values) {
                image.write(at + 4 * i, v.to_le_bytes()).unwrap();
            }
        };
        // kind, content, first and last child, their number, next, previous, parent, places
        let place = |i: u32| BASE + 0x1000 + 0x58 * i;
        for (i, node, start) in [
            (0, root, [1, 0, a, b, 2, 0, 0, 0]),
            (1, a, [4, sector_a, thing, thing, 1, b, 0, root]),
            (2, b, [4, sector_b, 0, 0, 0, 0, a, root]),
            (3, thing, [0x20, look, hidden, hidden, 1, 0, 0, a]),
            (4, hidden, [0x20, look, 0, 0, 0, 0, 0, thing]),
        ] {
            put(node, &start);
            put(node + 0x20, &[place(i), place(i)]);
            put(node + 0x2c, &[u32::MAX, if node == hidden { HIDDEN } else { 0 }]);
            put(node + 0x38, &[255f32.to_bits()]);
            put(place(i), &[if node == thing { 2 } else { 1 }, 0, 0, if node == thing { 2f32.to_bits() } else { 0 }]);
        }
        // Each sees the other; the first has a fog light.
        put(sector_a + 0x24, &[BASE + 0x1400]);
        put(BASE + 0x1400, &[1, b, 0]);
        put(sector_b + 0x24, &[BASE + 0x1410]);
        put(BASE + 0x1410, &[0x2_0001, a, 0]);
        put(sector_a + 0x0c, &[BASE + 0x1420]);
        put(BASE + 0x1420, &[BASE + 0x800, 0]);
        put(BASE + 0x808, &[6, 90f32.to_bits(), 30f32.to_bits(), 0, 51f32.to_bits()]);
        put(BASE + 0x894, &[1f32.to_bits(), 0, 0]);
        put(BASE + 0x8f0, &[0.5f32.to_bits(), 1f32.to_bits(), 0]);
        // look -> list of meshes; light -> list of colours for the corners
        put(look, &[BASE + 0x410, light]);
        put(BASE + 0x410, &[BASE + 0x420]);
        put(BASE + 0x420, &[0, 1, 0, BASE + 0x440]);
        put(BASE + 0x440, &[mesh]);
        put(light, &[1, BASE + 0x510]);
        put(BASE + 0x510, &[3, BASE + 0x520]);
        put(BASE + 0x520, &[0x0080_0040, 0x0000_0000, 0x0000_0000, 0, 0x0000_0020, 0]);
        put(mesh, &[BASE + 0x650]);
        put(mesh + 0x10, &[BASE + 0x680, BASE + 0x684]);
        put(mesh + 0x2c, &[1 << 16 | 3]);
        put(BASE + 0x65c, &[1f32.to_bits(), 0, 0, 0, 1f32.to_bits(), 0]);
        put(BASE + 0x680, &[1, BASE + 0x6a0]);
        // triangles: surface, count, corners, coordinates, normals (here zeros), table
        put(BASE + 0x6a0, &[BASE + 0x6c0, 1, BASE + 0x6d0, BASE + 0x6d8, BASE + 0xb00, BASE + 0x6e0]);
        put(BASE + 0x6c0, &[BASE + 0x900, 0, 0, u32::MAX]);
        put(BASE + 0x6d0, &[0x0001_0000, 2, 0x0001_0000, 0]);
        put(BASE + 0x6e0, &[0, 0.25f32.to_bits(), 1f32.to_bits(), 1f32.to_bits()]);
        put(BASE + 0x900, &[0x4ddc_07ff]);
        put(BASE + 0x914, &[1f32.to_bits(), 0.5f32.to_bits(), 1f32.to_bits()]);
        put(BASE + 0x948, &[texture]);
        put(texture + 0x14, &[0x12]);
        put(texture + 0x2c, &[0x0011_2233]);
        put(texture + 0x44, &[0x6162_0600]);
        image
    }

    fn opened() -> (World, Scenery, Surfaces) {
        let image = level();
        let mut link = Link::new();
        let mut world = World::empty(Clock::default(), Random::new(vec![0]));
        world.sector_root = link.id(BASE);
        world.load(&image, &mut link).unwrap();
        let mut reader = Reader::new(&image, &mut link);
        let scenery = Scenery::load(&world, &mut reader).unwrap();
        let surfaces = reader.surfaces;
        (world, scenery, surfaces)
    }

    fn seen(from: usize) -> DrawList {
        let (world, scenery, surfaces) = opened();
        let sector = world.children(world.sector_root.unwrap()).nth(from).unwrap();
        let mut list = DrawList { screen: [640.0, 480.0], ..Default::default() };
        scenery.draw(&world, &surfaces, sector, camera(&Transform::default(), 1.5, list.screen), &mut list);
        list
    }

    #[test]
    fn a_sector_shows_what_stands_in_it() {
        let (_, scenery, surfaces) = opened();
        let texture = TextureName { path: "ba".into(), key: Some([0x11, 0x22, 0x33]), has_alpha: false };
        assert_eq!((surfaces.textures().collect::<Vec<_>>(), scenery.left_out), (vec![&texture], BTreeMap::new()));

        let list = seen(0);
        let [view] = &list.views[..] else { panic!("one view") };
        assert_eq!(view.clear, Some(Rgba8([127, 255, 0, 255])));
        let fog = Fog { near: 30.0, far: 90.0, density: [0.2, 0.0], color: [1.0, 0.0, 0.0] };
        assert_eq!(list.fogs, [fog]);
        let [item] = &view.items[..] else { panic!("the hidden thing must stay hidden") };
        assert_eq!(item.material.fog, Some(0));
        assert_eq!(item.material.blend, Blend::Cutout);
        assert_eq!(item.material.wrap, [Wrap::Mirror, Wrap::Clamp]);
        assert_eq!(item.space, Space::World { object_to_world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 2.0]] });
        let corners: Vec<_> = list.vertices.iter().map(|v| (v.pos, v.uv, v.color.0)).collect();
        assert_eq!(corners[0], ([0.0; 3], [0.0, 0.75], [128, 128, 0, 255]));
        assert_eq!(corners[1], ([1.0, 0.0, 0.0], [1.0, 0.0], [0, 0, 0, 255]));
        assert_eq!(corners[2], ([0.0, 1.0, 0.0], [0.0, 0.75], [64, 0, 0, 255]));
    }

    /// A flash is for two pictures of the sector itself: none is lost to the step that asked for it, and none while nobody looks.
    #[test]
    fn a_flash_waits_until_its_sector_is_drawn() {
        let (mut world, scenery, surfaces) = opened();
        let [a, b]: [_; 2] = world.children(world.sector_root.unwrap()).collect::<Vec<_>>().try_into().unwrap();
        for s in [a, b] {
            world.sector_mut(s).flash = 2;
        }
        let left = |world: &World| [a, b].map(|s| world.sector(s).flash);
        let drawn = |world: &World| {
            let mut list = DrawList { screen: [640.0, 480.0], ..Default::default() };
            scenery.draw(world, &surfaces, a, camera(&Transform::default(), 1.5, list.screen), &mut list);
            let colors: Vec<_> = list.vertices.iter().map(|v| v.color).collect();
            (list.views[0].items.iter().map(|item| item.material.texture.is_some()).collect::<Vec<_>>(), colors)
        };
        let usual = drawn(&world);
        assert_eq!(usual.0, [true]);
        assert!(usual.1.iter().all(|c| *c != Rgba8::WHITE));
        // From b one sees a only on demand.
        for after in [1, 0] {
            world.step_flashes(Some(b), 1);
            assert_eq!((left(&world), &world.flashing), ([2, after], &vec![b]));
        }
        world.step_flashes(Some(b), 1);
        assert_eq!((left(&world), world.flashing.len()), ([2, 0], 0));
        world.effects.hides_scene = true;
        world.step_flashes(Some(a), 1);
        assert_eq!((left(&world), world.flashing.len()), ([2, 0], 0));
        world.effects.hides_scene = false;
        for after in [1, 0] {
            world.step_flashes(Some(a), 1);
            assert_eq!((left(&world), &world.flashing), ([after, 0], &vec![a]));
            assert_eq!(drawn(&world), (vec![false], vec![Rgba8::WHITE; usual.1.len()]));
        }
        world.step_flashes(Some(a), 1);
        assert_eq!(drawn(&world), usual);
    }

    #[test]
    fn a_sector_that_is_shown_on_demand_is_not_seen() {
        assert!(seen(1).views[0].items.is_empty());
    }
}
