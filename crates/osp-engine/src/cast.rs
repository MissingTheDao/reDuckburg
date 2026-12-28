//! How the actors of a level look: the shapes that their figures hang into the scene, and the round shadows under them.

use crate::draw::{Blend, DrawList, FigureShadow, Fills, Space, Sticks, Vertex, View, What, IDENTITY as IDENTITY_VIEW};
use crate::figure::{ObjectList, State};
use crate::figure_shadows::{FigureLights, OwnShadow};
use crate::light::Light;
use crate::limbs::{LimbLook, Mixture};
use crate::look::{moved_in_the_world, surface, Manner, Mesh, Reader, SurfaceId, Surfaces};
use crate::math::*;
use crate::scene::SceneNode;
use crate::scenery::InSight;
use crate::seen::Sight;
use crate::sight::Ground;
use crate::spots::Spot;
use crate::view::{self, Window};
use crate::world::{Actor, Content, Standard, World};
use osp_image::{orig_struct, Id, LayoutError};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A part of an actor, in one or more versions for different distances.
#[derive(Clone, Debug, PartialEq)]
struct Body {
    meshes: Vec<Option<Mesh>>,
    /// From which distance on each version is used.
    distances: Vec<f32>,
    /// Where the distance is measured from.
    middle: Vec3,
    /// Light that the authors baked into it.
    baked: Option<Vec<Vec3>>,
}

impl Body {
    /// Nothing if the two do not fit together: then the original shows only the own one.
    fn mixed(&self, other: &Self, share: f32) -> Option<Self> {
        if self.meshes.len() != other.meshes.len() {
            return None;
        }
        let version = |(own, other): (&Option<Mesh>, &Option<Mesh>)| match (own, other) {
            (Some(own), Some(other)) => (own.point_count() == other.point_count()).then(|| Some(own.mixed(other, share))),
            (None, None) => Some(None),
            _ => None,
        };
        let meshes = self.meshes.iter().zip(&other.meshes).map(version).collect::<Option<_>>()?;
        // The light baked into a shape does not go into a mixture.
        Some(Self { meshes, distances: self.distances.clone(), middle: self.middle, baked: None })
    }
}

/// What does not change about how an actor is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Member {
    /// Around the whole actor, in its own space.
    sphere: Option<(Vec3, f32)>,
    /// Between which distances it fades, if it does.
    fades: [f32; 2],
    /// The shadow under it, and how far it reaches along and across.
    shadow: Option<(SurfaceId, [f32; 2])>,
    /// A wide picture shows it before the game's own camera has seen it: see [`Cast::show_early`].
    is_early: bool,
}

/// The shapes of a level's actors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cast {
    /// By the address that a scene node's content names.
    bodies: HashMap<u32, Body>,
    /// By actor, not by node: the models of actors that are made while the level runs have none.
    members: HashMap<usize, Member>,
    /// For those of [`Self::show_early`] that wait at the sides now, by node: how they will look, or that they will not be there.
    waiting: HashMap<usize, Option<Id<State>>>,
    /// The step in which that was last begun anew.
    waiting_since: u32,
    pub left_out: BTreeMap<&'static str, usize>,
}

type Read<T> = Result<T, LayoutError>;

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    struct RawVersions: 0x18 {
        0x04 count: i16,
        0x08 distances: u32,
        0x0c meshes: u32,
        0x10 baked: u32,
        0x14 baked_count: i32,
    }
}

struct Builder<'a, 'b> {
    reader: &'b mut Reader<'a>,
    cast: Cast,
}

impl Builder<'_, '_> {
    fn leave_out(&mut self, what: &'static str) {
        *self.cast.left_out.entry(what).or_default() += 1;
    }

    fn body(&mut self, at: u32) -> Read<()> {
        if at == 0 || self.cast.bodies.contains_key(&at) {
            return Ok(());
        }
        let r = &mut *self.reader;
        let [versions, _, around]: [u32; 3] = r.read(at)?;
        let raw: RawVersions = r.read(versions)?;
        let count = u32::try_from(raw.count).unwrap_or(0);
        let mut body = Body { meshes: vec![], distances: vec![], middle: [0.0; 3], baked: None };
        if around != 0 {
            body.middle = r.read(around)?;
        }
        let mut sprites = false;
        for i in 0..count {
            let mesh: u32 = r.read(raw.meshes + 4 * i)?;
            let mesh = if mesh == 0 { None } else { Some(r.mesh(mesh)?) };
            sprites |= mesh.as_ref().is_some_and(|m| m.unknown_parts > 0);
            body.meshes.push(mesh);
            // One version needs no distance.
            body.distances.push(if count > 1 { r.read(raw.distances + 4 * i)? } else { 0.0 });
        }
        // Baked light only counts for things with one version.
        if let [Some(mesh)] = &body.meshes[..] {
            if raw.baked_count > 0 {
                let sets: u32 = r.read(raw.baked)?;
                let colors: u32 = r.read(sets + 4)?;
                let colors: u32 = r.read(colors + 4)?;
                body.baked = Some(r.baked_light(colors, mesh.point_count())?);
            }
        }
        if sprites {
            self.leave_out("parts of shapes");
        }
        self.cast.bodies.insert(at, body);
        Ok(())
    }

    fn shapes(&mut self, list: &ObjectList) -> Read<()> {
        const SHAPE: u32 = 0;
        list.now.iter().chain(&list.initial).filter(|o| o.kind & 0xffff == SHAPE).try_for_each(|o| self.body(o.shape))
    }

    fn member(&mut self, id: Id<Actor>) -> Read<()> {
        /// Places in a figure, a family and the standard part.
        const FAMILY: u32 = 0x14;
        const AROUND: u32 = 0x2c;
        const FADES: u32 = 0x2a;
        const SHADOW: u32 = 0xcc;
        const SHADOW_SIZE: u32 = 0xd4;
        let actor = self.reader.link.addr(Some(id))?;
        let [figure, standard]: [u32; 2] = self.reader.read(actor)?;
        if figure == 0 || standard == 0 {
            return Ok(());
        }
        let family: u32 = self.reader.read(figure + FAMILY)?;
        let sphere = match self.reader.read(family + AROUND)? {
            0 => None,
            at => {
                let [x, y, z, radius]: [f32; 4] = self.reader.read(at)?;
                Some(([x, y, z], radius))
            }
        };
        let fades: [u8; 2] = self.reader.read(standard + FADES)?;
        let shadow = match self.reader.read(figure + SHADOW)? {
            0 => None,
            material => {
                let surface: u32 = self.reader.read(material)?;
                let size: [f32; 2] = self.reader.read(figure + SHADOW_SIZE)?;
                Some((self.reader.surface(surface)?, size.map(f32::abs)))
            }
        };
        self.cast.members.insert(id.index(), Member { sphere, fades: fades.map(f32::from), shadow, is_early: false });
        Ok(())
    }
}

/// `Standard::custom`.
mod custom {
    pub use crate::world::custom::{SHADOW, TAKES_SHADOWS};
    /// Goes on while a menu halts everybody else, and is seen beside it.
    pub const NEVER_STOPS: u32 = 1 << 20;
    /// Grows faint in the distance.
    pub const FADES: u32 = 1 << 21;
}

/// Flags of a scene node.
mod node_flag {
    pub const HIDDEN: u32 = 0x02;
    pub const LEFT_OUT: u32 = 0x20;
}

/// Whether any of an item of the last view could be on the original's screen: it is not when all of it lies beyond one of its sides.
fn touches_screen(list: &DrawList, item: usize, display: &view::View) -> bool {
    let Some(view) = list.views.last() else { return true };
    let item = &view.items[item];
    let corners = &list.indices[item.indices.start as usize..item.indices.end as usize];
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for corner in corners {
        let p = list.vertices[*corner as usize].pos;
        let at = match &item.space {
            Space::World { object_to_world: m } => display.place_of(std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])),
            // Its corners lie flat before the eye, around the middle.
            Space::Billboard { center } => {
                let [x, y, depth] = display.to_view.point(*center);
                display.place_in_view([x + p[0], y + p[1], depth])
            }
            Space::Screen { .. } => return true,
        };
        for i in 0..2 {
            (low[i], high[i]) = (low[i].min(at[i]), high[i].max(at[i]));
        }
    }
    (0..2).all(|i| high[i] > 0.0 && low[i] < display.size[i] as f32)
}

/// The middle of an item of the last view, in the world.
fn middle(list: &DrawList, item: usize) -> Option<Vec3> {
    let item = &list.views.last()?.items[item];
    let object_to_world = match &item.space {
        Space::World { object_to_world } => object_to_world,
        Space::Billboard { center } => return Some(*center),
        Space::Screen { .. } => return None,
    };
    let all = &list.indices[item.indices.start as usize..item.indices.end as usize];
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for corner in all {
        let p = list.vertices[*corner as usize].pos;
        for i in 0..3 {
            let x = object_to_world[i][0] * p[0] + object_to_world[i][1] * p[1] + object_to_world[i][2] * p[2] + object_to_world[i][3];
            (low[i], high[i]) = (low[i].min(x), high[i].max(x));
        }
    }
    Some(std::array::from_fn(|i| (low[i] + high[i]) / 2.0))
}

/// How the round spot looks beside a shadow in the actor's own shape: how strong it is and how large, each as a multiple of the original's.
/// `size` is the original's at this height.
///
/// Where the shape is clear and lies on the ground below, one of the two is there at a time: the shape for who stands or hops, the spot for who is high. The original's
/// spot gets smaller with the height, just where it is needed most. This one grows a little, and darker.
fn beside_own_shape(own: &OwnShadow, height: f32, size: f32) -> (f32, f32) {
    /// Up to the first the shape is too faint to do without the spot, at the second the spot is not needed. In nearly all rooms one light counts
    /// and the shape is clear. In the house, with its dark floor, lamps from more than one side leave 0.76, and there most of the spot stays.
    const CLEAR: [f32; 2] = [0.7, 1.0];
    /// Below this the light is almost even.
    const EVEN: f32 = 0.2;
    /// From the first of these heights to the second it gets this much stronger and larger than the original's on the ground.
    const HEIGHTS: [f32; 2] = [6.0, 12.5];
    const STRONGER: f32 = 0.5;
    const LARGER: f32 = 0.25;
    const ON_THE_GROUND: f32 = 0.65;
    let share = |[from, to]: [f32; 2], x: f32| ((x - from) / (to - from)).clamp(0.0, 1.0);
    let (instead, up) = (share(CLEAR, own.clear) * own.beside, share(HEIGHTS, height));
    // High up it grows wherever the shape lies. Only in light that is almost even all is as in the original, because there no shape is.
    let grows = own.high * share([0.02, EVEN], own.clear);
    let strength = (1.0 - instead + instead * own.high) * (1.0 + STRONGER * up * grows);
    let larger = ON_THE_GROUND * (1.0 + LARGER * up) / size;
    (strength, 1.0 + grows * (larger - 1.0))
}

/// Lets an actor throw a shadow: its items are those of the last view from `first` on. Says whether it does. All actors can, because no shadow
/// is painted for what moves or can go away.
fn throw_shadow(first: usize, to_light: Vec3, dark: f32, list: &mut DrawList) -> bool {
    let Some(view) = list.views.len().checked_sub(1) else { return false };
    let items = first..list.item_count();
    // Glass, light and smoke let through what falls on them, and a flat picture that turns to the eye has no shape.
    let is_solid = list.views[view].items[items.clone()]
        .iter()
        .any(|i| matches!(i.material.blend, Blend::Opaque | Blend::Cutout) && i.material.depth_write && matches!(i.space, Space::World { .. }));
    if is_solid {
        list.figure_shadows.push(FigureShadow { view, items, to_light, dark });
    }
    is_solid
}

impl Cast {
    /// Reads the look of all actors of a world that was loaded from the same image.
    pub fn load(world: &World, reader: &mut Reader) -> Read<Self> {
        let mut builder = Builder { reader, cast: Self::default() };
        world.figures.object_lists.iter().try_for_each(|list| builder.shapes(list))?;
        (0..world.actors.len() as u32).try_for_each(|i| builder.member(Id::new(i)))?;
        Ok(builder.cast)
    }

    /// Adds the actors of some sectors to the last view: each sector with the light in it.
    pub fn draw<'a>(
        &self,
        world: &World,
        surfaces: &Surfaces,
        sectors: impl Iterator<Item = InSight<'a>>,
        list: &mut DrawList,
    ) {
        self.draw_at(world, surfaces, sectors, None, None, list);
    }

    /// Chooses who can be seen at the sides of a wide picture before the game's own camera has seen them, by the paths of the textures in their shapes. Many
    /// actors have no shape until then. Gives the numbers of their models.
    ///
    /// Only what stands still and looks alike all the time is good for that: it stays in its first pose. So those that are made while the level runs are
    /// never shown early: they fly about, like the stars on their way to the counter.
    pub fn show_early(&mut self, world: &World, surfaces: &Surfaces, is_early: impl Fn(&str) -> bool) -> BTreeSet<u32> {
        let names: Vec<bool> = surfaces.textures().map(|t| is_early(&t.path)).collect();
        let is_named = |id: SurfaceId| surfaces.texture_of(id).is_some_and(|t| names[t.0 as usize]);
        let mut models = BTreeSet::new();
        for (actor, member) in &mut self.members {
            let actor = &world.actors[*actor];
            let Some(list) = actor.figure.as_ref().and_then(|f| f.objects) else { continue };
            let bodies = world.figures.object_lists[list.index()].now.iter().filter_map(|o| self.bodies.get(&o.shape));
            member.is_early = bodies.flat_map(|b| b.meshes.iter().flatten()).any(|mesh| mesh.surfaces().any(is_named));
            models.extend(actor.standard.as_ref().filter(|_| member.is_early).map(|s| s.model));
        }
        models
    }

    /// Those of [`Self::show_early`] in some sectors that a picture with this sight can show before the game has seen them, as far as it is not known how they
    /// will look: [`Self::learn`] wants to know. That is asked again twice in a second, because meanwhile Donald can have come so far that they will go.
    pub fn newly_waiting(&mut self, world: &World, sectors: impl Iterator<Item = Id<SceneNode>>, sight: &Sight) -> Vec<Id<SceneNode>> {
        const STEPS: u32 = 30;
        // The number begins anew with the level.
        if world.play.steps.wrapping_sub(self.waiting_since) >= STEPS {
            self.waiting.clear();
            self.waiting_since = world.play.steps;
        }
        let waits = |sector, actor: &Id<SceneNode>| {
            let is_early = self.members.get(&world.actor_id(*actor).index()).is_some_and(|m| m.is_early);
            is_early && world.standard(*actor).number < Standard::FIRST_SPAWNED && world.waits_to_be_seen(*actor, sector, sight)
        };
        let all: Vec<_> = sectors.flat_map(|s| world.sector(s).actors.iter().copied().filter(move |a| waits(s, a)).collect::<Vec<_>>()).collect();
        self.waiting.retain(|node, _| all.iter().any(|n| n.index() == *node));
        all.into_iter().filter(|n| !self.waiting.contains_key(&n.index())).collect()
    }

    /// In which state they will be, `None` for those that will not be there.
    pub fn learn(&mut self, looks: impl Iterator<Item = (Id<SceneNode>, Option<Id<State>>)>) {
        self.waiting.extend(looks.map(|(node, state)| (node.index(), state)));
    }

    /// As [`Self::draw`], and with `light` the figures throw shadows in their own shapes if the list wants them: at that moment between two steps. `early` is what a
    /// wide picture can see: those of [`Self::newly_waiting`] are drawn there although the game's own camera has not seen them, but not in the middle.
    pub fn draw_at<'a>(
        &self,
        world: &World,
        surfaces: &Surfaces,
        sectors: impl Iterator<Item = InSight<'a>>,
        light: Option<(&FigureLights, f32)>,
        early: Option<&Sight>,
        list: &mut DrawList,
    ) {
        let light = light.filter(|_| list.wants_figure_shadows);
        let early = early.filter(|_| !world.effects.hides_scene);
        const AWAKE: u8 = 0x04;
        // The original has room for this many.
        const MOST_SHADOWS: usize = 10;
        /// How much light a shadow in an own shape takes away where the light is clear.
        const DARK: f32 = 0.7;
        let mut shadows = 0;
        for InSight { sector, lights, fog, fills } in sectors {
            let is_near = world.effects.hides_scene || list.sight.as_ref().is_none_or(|sight| world.sees_actors_of(sector, sight));
            if !is_near {
                continue;
            }
            let fog = fog.map(|fog| list.add_fog(fog));
            list.fills = fills;
            for actor in &world.sector(sector).actors {
                let standard = world.standard(*actor);
                let node = &world.nodes[actor.index()];
                let stays = !world.effects.hides_scene || standard.custom & custom::NEVER_STOPS != 0;
                // Scripts take somebody out of the picture by this flag, together with the shadow.
                let is_drawn = node.drawing & surface::IS_ACTOR != 0;
                if node.flags & node_flag::LEFT_OUT != 0 || !stays || !is_drawn {
                    continue;
                }
                // Without a shadow in its own shape, which would reach into the middle.
                let how = self.waiting.get(&actor.index()).copied().flatten();
                if how.is_some() && early.is_some_and(|sight| world.waits_to_be_seen(*actor, sector, sight)) {
                    list.fills = if fills.is_own() { Fills::OwnBeside } else { Fills::Beside };
                    list.takes_shadows = standard.custom & custom::TAKES_SHADOWS != 0;
                    self.draw_actor(world, surfaces, *actor, lights, Air::Of { fog }, how, list);
                    (list.fills, list.takes_shadows) = (fills, false);
                }
                if standard.flags & AWAKE == 0 {
                    continue;
                }
                // Who is hidden throws a shadow all the same: another figure plays the part while Donald comes into a level.
                let is_hidden = node.flags & node_flag::HIDDEN != 0 || !surface::shows(node.drawing);
                let first = list.item_count();
                list.takes_shadows = standard.custom & custom::TAKES_SHADOWS != 0;
                let fade = if is_hidden { 1.0 } else { self.draw_actor(world, surfaces, *actor, lights, Air::Of { fog }, None, list) };
                list.takes_shadows = false;
                let own_shape = light.and_then(|(lights, moment)| lights.of(*actor, moment)).filter(|_| !is_hidden);
                let own_shape = own_shape.filter(|own| {
                    let opacity = fade * node.opacity / 255.0;
                    throw_shadow(first, own.to_light, DARK * own.clear * (1.0 - own.high) * opacity, list)
                });
                if standard.custom & custom::SHADOW != 0 && fade != 0.0 && shadows < MOST_SHADOWS {
                    shadows += usize::from(self.draw_shadow(world, surfaces, *actor, sector, fade, fog, own_shape, list));
                }
            }
            list.fills = Fills::No;
        }
        crate::spots::lay(list);
    }

    /// A picture on the ground below an actor, turned like it and smaller the higher it is. Says whether there is one. `own_shape`:
    /// the shadow in the actor's own shape beside it, if there is one.
    #[expect(clippy::too_many_arguments, reason = "all of them belong to the actor or to the picture")]
    fn draw_shadow(
        &self,
        world: &World,
        surfaces: &Surfaces,
        actor: Id<SceneNode>,
        sector: Id<SceneNode>,
        fade: f32,
        fog: Option<u8>,
        own_shape: Option<OwnShadow>,
        list: &mut DrawList,
    ) -> bool {
        /// How fast it gets smaller with the height, and how far it is above the ground.
        const SHRINKS: f32 = 0.3;
        const ABOVE_GROUND: f32 = 0.03;
        const BEGIN: f32 = 1.8;
        const STEEP: f32 = 0.1;
        let Some((surface, [along, across])) = self.member(world, actor).and_then(|m| m.shadow) else { return false };
        let Some(Ground { point: [x, y, z], normal: n, node: ground }) = world.ground_below(actor, sector) else { return false };
        let node = &world.nodes[actor.index()];
        let place = &world.transforms[node.to_world.expect("a transform").index()];
        let [mut ahead, mut aside, _] = place.rotation[0];
        if ahead.abs() < STEEP && aside.abs() < STEEP {
            (ahead, aside) = (1.0, 1.0);
        }
        let length = hypot(ahead, aside);
        let size = 1.0 / ((place.position[2] + BEGIN - z) * SHRINKS + 1.0);
        let (strength, larger) = own_shape.map_or((1.0, 1.0), |own| beside_own_shape(&own, place.position[2] - z, size));
        if strength <= 0.0 {
            return false;
        }
        let size = size * larger;
        let [ahead, aside] = [ahead / length * size, aside / length * size];
        let wave = world.effects.wave_for(world.nodes[ground.index()].drawing);
        let z = wave.map_or(z, |wave| on_a_wave(z, wave.strength[1], place.position[2] + BEGIN)) + ABOVE_GROUND;
        // Under an actor that lets light through, the shadow does so, too, and is pulled towards the eye.
        let is_clear = world.standard(actor).custom & custom::FADES != 0 || node.drawing & surface::OPAQUE == 0;
        let (flags, opacity) = if is_clear {
            (!(surface::OPAQUE | surface::NOT_A_DECAL), (node.opacity * fade / 255.0).clamp(0.0, 1.0))
        } else {
            (u32::MAX, 1.0)
        };
        let manner = Manner { flags, opacity, fog, ..Manner::PLAIN };
        let (mut color, repeats) = (surfaces.unlit(surface, manner.opacity, world.session.brighter()), surfaces.repeats(surface));
        if own_shape.is_some() {
            color.0[3] = (f32::from(color.0[3]) * strength).round() as u8;
        }
        if list.fitted_spots {
            let sides = [[ahead * along, aside * along], [-aside * across, ahead * across]];
            let material = surfaces.material_at(surface, manner, None);
            list.spots.push(Spot { actor, center: [x, y, z - ABOVE_GROUND], normal: n, sides, material, repeats, color, opacity });
            return true;
        }
        let view = list.views.last().expect("a view before the first shadow").camera.world_to_view;
        // The original keeps pictures with the lowest row first.
        let corner = |a: f32, b: f32, uv: [f32; 2]| {
            let [dx, dy] = [ahead * along * a - aside * across * b, aside * along * a + ahead * across * b];
            let at = [x + dx, y + dy, z - (dx * n[0] + dy * n[1]) / n[2]];
            // The shadow sways like what is around it, whatever it lies on.
            let at = world.effects.wave_for(u32::MAX).map_or(at, |wave| moved_in_the_world(&wave, at, &view));
            Vertex { pos: at, uv: [uv[0] * repeats, 1.0 - uv[1] * repeats], color }
        };
        let corners = [corner(1.0, 1.0, [0.0, 0.0]), corner(1.0, -1.0, [1.0, 0.0]), corner(-1.0, -1.0, [1.0, 1.0]), corner(-1.0, 1.0, [0.0, 1.0])];
        let material = surfaces.material_at(surface, manner, None);
        let first = list.item_count();
        // It must know the shadows in own shapes that lie there, too: where both are, the darker one counts.
        list.takes_shadows = true;
        list.push(Space::World { object_to_world: IDENTITY_VIEW }, material, &corners, &[[0, 3, 1], [1, 3, 2]]);
        list.takes_shadows = false;
        list.note(What::Shadow(actor), opacity, first);
        true
    }

    /// Adds what scripts hung on the display: a view of its own over the picture, with no light but the shapes' own. `edge` says for
    /// each actor where it goes in a wide picture.
    pub fn draw_display(&self, world: &World, surfaces: &Surfaces, edge: impl Fn(Id<SceneNode>) -> Sticks, list: &mut DrawList) {
        let rect = [0.0, 0.0, list.screen[0], list.screen[1]];
        let camera = world.display.camera(list.screen);
        list.views.push(View { rect, camera, clear: None, items: vec![] });
        // Some still lie where they stand in the level, far from the display. A wide picture shows more at the sides.
        let [width, height] = world.display.size;
        let wide = (height as f32 * list.screen[0] / list.screen[1]).round().max(width as f32);
        let center = [world.display.center[0] + (wide - width as f32) / 2.0, world.display.center[1]];
        let sight = Sight::new(&view::View { size: [wide as u32, height], center, ..world.display }, &Window::WHOLE);
        for node in (0..world.active.count).filter_map(|i| world.active.get(i)) {
            let own = &world.nodes[node.index()];
            if own.flags & node_flag::HIDDEN == 0 && surface::shows(own.drawing) && world.sees_ball_of(node, &sight, None) {
                let (first, shown) = (list.item_count(), list.shown.len());
                self.draw_actor(world, surfaces, node, &[], Air::None, None, list);
                // Scripts let things wait beside the original's screen until they are wanted. The ball around such a thing can reach
                // into the screen all the same. A wide picture would show it where it waits; what is partly on the screen stays whole.
                if list.whole_figures && !(first..list.item_count()).any(|i| touches_screen(list, i, &world.display)) {
                    list.views.last_mut().expect("just pushed").items.truncate(first);
                    list.shown.truncate(shown);
                    continue;
                }
                let sticks = edge(node);
                for i in first..list.item_count() {
                    let place = middle(list, i).map_or(50.0, |at| world.display.place_of(at)[0] * 100.0 / world.display.size[0] as f32);
                    list.views.last_mut().expect("just pushed").items[i].edge = sticks.at(place);
                }
            }
        }
    }

    /// An actor that was made while the level runs looks like its model.
    fn member(&self, world: &World, node: Id<SceneNode>) -> Option<&Member> {
        let Content::Actor(own) = world.nodes[node.index()].content else { return None };
        let standard = |actor: Id<Actor>| world.actors[actor.index()].standard.as_deref();
        let now = standard(own)?;
        if now.number < Standard::FIRST_SPAWNED {
            return self.members.get(&own.index());
        }
        let model = world.models.iter().find(|m| standard(**m).is_some_and(|s| s.model == now.model))?;
        self.members.get(&model.index())
    }

    /// Gives how much of it is left in the distance. `early`: it has no limbs yet, and those that it will have in this state are shown.
    #[expect(clippy::too_many_arguments, reason = "all of them belong to the actor or to the picture")]
    fn draw_actor(
        &self,
        world: &World,
        surfaces: &Surfaces,
        actor: Id<SceneNode>,
        lights: &[Light],
        air: Air,
        early: Option<Id<State>>,
        list: &mut DrawList,
    ) -> f32 {
        let Some(member) = self.member(world, actor) else { return 0.0 };
        let node = &world.nodes[actor.index()];
        let place = &world.transforms[node.to_world.expect("a transform").index()];
        let sphere = member.sphere.map(|(middle, radius)| (place.point(middle), (place.largest_scale() * Wide::from(radius)) as f32));
        let (mut flags, mut fade) = (node.drawing, 1.0);
        // Nothing on the display is far away, whatever its actor says.
        if world.standard(actor).custom & custom::FADES != 0 && matches!(air, Air::Of { .. }) {
            flags &= !surface::OPAQUE;
            let nearest = sphere.map_or(0.0, |(middle, radius)| seen(list, middle)[2] - radius);
            let Some(left) = member.fade(nearest) else { return 0.0 };
            fade = left;
        }
        // Its shadow can be seen all the same.
        if matches!(air, Air::Of { .. }) && list.sight.as_ref().is_some_and(|sight| !world.sees_ball_of(actor, sight, None)) {
            return fade;
        }
        let lights = lights.iter().filter(|l| sphere.is_none_or(|(p, r)| l.reaches(p, r))).collect();
        if let Some(state) = early {
            let how = How { world, surfaces, lights, fade, air, mixtures: vec![] };
            for limb in world.first_limbs(actor, state).iter().filter(|l| surface::shows(flags & l.drawing)) {
                self.draw_shape(&how, limb, flags & limb.drawing, actor, list);
            }
            return fade;
        }
        let how = How { world, surfaces, lights, fade, air, mixtures: world.mixtures(actor) };
        for limb in world.children(actor) {
            self.draw_limb(&how, limb, flags, list);
        }
        fade
    }

    /// A node's own shape, then what hangs at it.
    fn draw_limb(&self, how: &How, id: Id<SceneNode>, flags: u32, list: &mut DrawList) {
        let node = &how.world.nodes[id.index()];
        if node.flags & node_flag::LEFT_OUT != 0 || matches!(node.content, Content::Actor(_)) {
            return;
        }
        let flags = flags & node.drawing;
        if node.flags & node_flag::HIDDEN == 0 && surface::shows(flags) {
            const SHAPE: u32 = 8;
            if let Content::Other { kind: SHAPE, at: shape } = node.content {
                let mixture = how.mixtures.iter().find(|m| m.node == id).map(|m| (m.shape, m.percent));
                let place = how.world.transforms[node.to_world.expect("a transform").index()];
                self.draw_shape(how, &LimbLook { shape, mixture, place, opacity: node.opacity, drawing: node.drawing }, flags, id, list);
            }
        }
        for child in how.world.children(id) {
            self.draw_limb(how, child, flags, list);
        }
    }

    /// `id`: whose it is, for the notes of the list.
    fn draw_shape(&self, how: &How, limb: &LimbLook, flags: u32, id: Id<SceneNode>, list: &mut DrawList) {
        let (place, mixture) = (&limb.place, limb.mixture);
        let mixed;
        let body = match (self.bodies.get(&limb.shape), mixture) {
            (_, Some((other, percent))) if percent >= 100 => self.bodies.get(&other),
            (Some(own), Some((other, percent))) => {
                mixed = self.bodies.get(&other).and_then(|other| own.mixed(other, f32::from(percent) / 100.0));
                mixed.as_ref().or(Some(own))
            }
            (own, None) => own,
            (None, _) => None,
        };
        let Some(body) = body else { return };
        let mut version = 0;
        if body.meshes.len() > 1 {
            let distance = length_squared(seen(list, place.point(body.middle))).sqrt() as f32;
            version = body.distances[1..].iter().take_while(|d| distance >= **d).count();
        }
        let Some(mesh) = body.meshes.get(version).and_then(Option::as_ref) else { return };
        let mut light = body.baked.clone().unwrap_or_else(|| vec![[0.0; 3]; mesh.point_count()]);
        let mut ambient = [0.0; 3];
        let opacity = (limb.opacity * how.fade / 255.0).clamp(0.0, 1.0);
        let (fog, wave) = match how.air {
            Air::None => (None, None),
            Air::Of { fog } => (fog, how.world.effects.wave_for(flags)),
        };
        let view = list.views.last().expect("a view before the first actor").camera.world_to_view;
        let moved = wave.filter(|_| !how.lights.is_empty()).map(|wave| mesh.moved_there(&wave, place, &view));
        let mut on = mesh.lit(place);
        on.moved = moved.as_deref();
        // What sways can come a little nearer to a lamp.
        on.radius += wave.map_or(0.0, |w| w.strength.iter().sum::<f32>() * 2.0);
        how.lights.iter().for_each(|l| l.shine(&on, &mut ambient, &mut light));
        let brighter = how.world.session.brighter();
        let first = list.item_count();
        mesh.draw(how.surfaces, place, &light, Manner { flags, opacity, ambient, fog, flashes: false, brighter, wave }, list);
        list.note(What::Shape { node: id, other: mixture.map(|m| m.0), version }, opacity, first);
    }
}

/// What is between the camera and an actor.
#[derive(Clone, Copy, Debug)]
enum Air {
    /// On the display: neither fog nor waves.
    None,
    Of { fog: Option<u8> },
}

/// What all limbs of an actor share while it is drawn.
struct How<'a> {
    world: &'a World,
    surfaces: &'a Surfaces,
    lights: Vec<&'a Light>,
    fade: f32,
    air: Air,
    mixtures: Vec<Mixture>,
}

/// Ground that trembles would hide a shadow now and then, so the shadow lies higher, but always below where it was looked for.
fn on_a_wave(z: f32, strength: f32, top: f32) -> f32 {
    const BELOW_TOP: f32 = 0.3;
    (z + strength).min(top - BELOW_TOP)
}

/// A point as the last view of a list sees it.
fn seen(list: &DrawList, p: Vec3) -> Vec3 {
    let view = &list.views.last().expect("a view before the first actor").camera.world_to_view;
    view.map(|r| (mul(r[0], p[0]) + mul(r[1], p[1]) + mul(r[2], p[2]) + Wide::from(r[3])) as f32)
}

impl Member {
    /// How much is left of an actor whose nearest point is this far away; `None` if nothing.
    fn fade(&self, nearest: f32) -> Option<f32> {
        let [start, end] = self.fades;
        match nearest {
            _ if end == 0.0 => Some(1.0),
            d if d > end => None,
            d if d > start && end != start => Some(1.0 - (d - start) / (end - start)),
            _ => Some(1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The faces of a boss always look at the viewer. They once counted as nowhere, and stood away from the edge.
    #[test]
    fn the_middle_of_what_hangs_on_the_display() {
        let camera = crate::draw::Camera { world_to_view: IDENTITY_VIEW, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
        let mut list = DrawList::default();
        list.views.push(View { rect: [0.0; 4], camera, clear: None, items: vec![] });
        let corners = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 4.0, 0.0]].map(|pos| Vertex { pos, uv: [0.0; 2], color: crate::draw::Rgba8::WHITE });
        let mut moved = IDENTITY_VIEW;
        (moved[0][3], moved[1][3], moved[2][3]) = (10.0, 20.0, 30.0);
        for space in [Space::World { object_to_world: moved }, Space::Billboard { center: [7.0, 8.0, 9.0] }, Space::Screen { anchor: Default::default(), depth: 1.0 }] {
            list.push(space, Default::default(), &corners, &[[0, 1, 2]]);
        }
        assert_eq!([0, 1, 2].map(|i| middle(&list, i)), [Some([11.0, 22.0, 30.0]), Some([7.0, 8.0, 9.0]), None]);
    }
    use crate::draw::{Camera, View, IDENTITY as VIEW};
    use crate::random::Random;
    use crate::transform::Transform;
    use crate::world::Clock;
    use osp_image::{Image, Link, Region, RegionKind};

    #[test]
    fn the_spot_takes_turns_with_a_clear_shape_and_stays_beside_a_faint_one() {
        let own = |clear, high| OwnShadow { to_light: [0.0, 0.0, 1.0], clear, high, beside: 1.0 };
        assert_eq!(beside_own_shape(&own(1.0, 0.0), 0.0, 0.65).0, 0.0, "only the shape on the ground");
        let house = beside_own_shape(&own(0.76, 0.0), 0.0, 0.65).0;
        assert!((0.75..0.85).contains(&house), "most of it where light comes from two sides: {house}");
        assert_eq!(beside_own_shape(&own(0.1, 0.0), 0.0, 0.65), (1.0, 1.0), "as in the original where the light is even");
        assert_eq!(beside_own_shape(&own(0.02, 1.0), 9.0, 0.25), (1.0, 1.0));
        let on_a_wall = beside_own_shape(&OwnShadow { beside: 0.0, ..own(1.0, 1.0) }, 12.5, 0.2);
        assert!(on_a_wall.0 > 1.4 && on_a_wall.1 > 3.0, "{on_a_wall:?}");
        assert_eq!(beside_own_shape(&OwnShadow { beside: 0.0, ..own(1.0, 0.0) }, 1.0, 0.5), (1.0, 1.0), "the shape is on a wall");
        let [low, high] = [6.0, 12.5].map(|height| beside_own_shape(&own(1.0, 1.0), height, 0.3));
        assert!(low.0 == 1.0 && high.0 > low.0 && high.1 > low.1 && low.1 > 1.0, "{low:?} {high:?}");
    }

    #[test]
    fn a_shadow_lies_on_the_top_of_a_wave() {
        assert_eq!([on_a_wave(1.0, 0.5, 3.0), on_a_wave(1.0, 0.5, 1.6)], [1.5, 1.6 - 0.3]);
    }

    #[test]
    fn a_far_actor_fades() {
        let member = Member { sphere: None, fades: [10.0, 30.0], shadow: None, is_early: false };
        assert_eq!([5.0, 10.0, 15.0, 30.0, 31.0].map(|d| member.fade(d)), [Some(1.0), Some(1.0), Some(0.75), Some(0.0), None]);
        assert_eq!(Member { fades: [0.0; 2], ..member }.fade(1e9), Some(1.0));
    }

    /// A world of nodes above each other: each hangs at the one before and stands one unit higher.
    fn world(nodes: &[Content]) -> World {
        let mut world = World::empty(Clock::default(), Random::new(vec![0]));
        let id = |i: usize| (i < nodes.len()).then(|| Id::new(i as u32));
        for (i, content) in nodes.iter().enumerate() {
            let mut place = Transform::default();
            place.set_position([0.0, 0.0, i as f32]);
            world.transforms.push(place);
            let place = Some(Id::new(i as u32));
            world.nodes.push(SceneNode {
                content: *content,
                first_child: id(i + 1),
                last_child: id(i + 1),
                child_count: 1,
                next: None,
                previous: None,
                parent: i.checked_sub(1).and_then(id),
                to_parent: place,
                to_world: place,
                updated: 0,
                drawing: u32::MAX,
                flags: 0,
                bounds: None,
                opacity: 255.0,
            });
        }
        world
    }

    /// A shape at address 9: one triangle without a texture.
    fn cast() -> (Cast, Surfaces) {
        const BASE: u32 = 0x1000;
        let mut image = Image::new();
        image.add_region(Region { base: BASE, kind: RegionKind::Other, name: String::new(), bytes: vec![0; 0x400] }).unwrap();
        let mut put = |at: u32, v: u32| image.write(BASE + at, v.to_le_bytes()).unwrap();
        put(0, BASE + 0x100);
        put(0x10, BASE + 0x140);
        put(0x14, BASE + 0x144);
        put(0x2c, 1 << 16 | 3);
        put(0x140, 1);
        put(0x144, BASE + 0x160);
        put(0x160, BASE + 0x180);
        put(0x164, 1);
        put(0x168, BASE + 0x190);
        put(0x16c, BASE + 0x190);
        put(0x174, BASE + 0x1a0);
        put(0x180, BASE + 0x200);
        put(0x190, 1 << 16);
        put(0x194, 2);
        put(0x200, surface::OWN_COORDINATES | surface::OPAQUE);
        let mut link = Link::new();
        let mut reader = Reader::new(&image, &mut link);
        let mesh = reader.mesh(BASE).unwrap();
        let body = Body { meshes: vec![Some(mesh), None], distances: vec![0.0, 50.0], middle: [0.0; 3], baked: None };
        (Cast { bodies: [(9, body)].into(), ..Cast::default() }, reader.surfaces)
    }

    fn drawn(world: &World, flags: u32) -> Vec<(f32, u8)> {
        let (cast, surfaces) = cast();
        let camera = Camera { world_to_view: VIEW, scale: [1.0; 2], center: [0.0; 2], near: 0.1 };
        let mut list = DrawList::default();
        list.views.push(View { rect: [0.0; 4], camera, clear: None, items: vec![] });
        let how = How { world, surfaces: &surfaces, lights: vec![], fade: 1.0, air: Air::None, mixtures: vec![] };
        cast.draw_limb(&how, Id::new(0), flags, &mut list);
        let height = |item: &crate::draw::Item| match item.space {
            crate::draw::Space::World { object_to_world } => object_to_world[2][3],
            _ => panic!("no thing in the world"),
        };
        let alpha = |item: &crate::draw::Item| list.vertices[list.indices[item.indices.start as usize] as usize].color.0[3];
        list.views[0].items.iter().map(|i| (height(i), alpha(i))).collect()
    }

    #[test]
    fn limbs_are_drawn_from_the_scene() {
        let mut world = world(&[Content::NOTHING, Content::shape(9), Content::effect(9), Content::shape(9), Content::shape(7)]);
        assert_eq!(drawn(&world, u32::MAX), [(1.0, 0xff), (3.0, 0xff)]);
        world.nodes[1].flags = node_flag::HIDDEN;
        world.nodes[3].opacity = 127.5;
        assert_eq!(drawn(&world, u32::MAX), [(3.0, 0xff)], "a hidden limb still carries others");
        // What a limb may not, those that hang at it may not either.
        world.nodes[2].drawing = !surface::OPAQUE;
        assert_eq!(drawn(&world, u32::MAX), [(3.0, 0x80)]);
        assert_eq!(drawn(&world, !surface::SHOWS), [], "a script took the actor out of the picture");
        world.nodes[2].flags = node_flag::LEFT_OUT;
        assert_eq!(drawn(&world, u32::MAX), []);
    }

    #[test]
    fn a_far_shape_uses_its_other_version() {
        let mut world = world(&[Content::shape(9)]);
        world.transforms[0].set_position([0.0, 0.0, 60.0]);
        assert_eq!(drawn(&world, u32::MAX), [], "there is no mesh for that distance");
    }
}
