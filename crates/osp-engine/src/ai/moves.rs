//! Procedures that put, turn and steer actors.

use super::*;
use crate::dynamics::{does, state, Basic, Body};
use crate::math::{coarse_inverse_sqrt, cross, normalized, sin_cos, Mat3};
use crate::transform::{Kind, Transform};
use crate::world::Content;

const RADIANS: f32 = 0.017_453_292;

/// `SceneNode::flags` that forbid a scale, and that want it to be the same in all axes.
const NO_SCALE: u32 = 4;
const EVEN_SCALE: u32 = 8;
/// `Standard::custom`: what hangs at the actor follows at once, or only if the actor has no body.
const PLACES_CHILDREN: u32 = 1 << 1;
const PLACES_CHILDREN_WITH_BODY: u32 = 1 << 15;

fn is_zero(v: &[f32]) -> bool {
    v.iter().all(|x| *x == 0.0)
}

pub(super) fn about(axis: usize, angle: f32) -> Mat3 {
    let (s, c) = sin_cos(Wide::from(angle));
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]],
        1 => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        _ => [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

/// One of the speeds that scripts give a body, with its flags in `Basic::does`.
#[derive(Clone, Copy)]
struct Speed {
    in_world: u32,
    x: u32,
    of: fn(&mut Basic) -> &mut Vec3,
}

const SET: Speed = Speed { in_world: does::SET_IN_WORLD, x: does::SET_X, of: |b| &mut b.set_speed };
const ADD: Speed = Speed { in_world: does::ADD_IN_WORLD, x: does::ADD_X, of: |b| &mut b.add_speed };

impl Speed {
    fn give(self, basic: &mut Basic, axes: &[usize], v: Vec3, in_world: bool) {
        for axis in axes {
            (self.of)(basic)[*axis] = v[*axis];
            basic.does |= self.x << axis;
        }
        basic.does = basic.does & !self.in_world | if in_world { self.in_world } else { 0 };
    }
}

/// Axes of which one points along `first`, and another as far as that allows along `second`. Fronts are against y axes. A
/// direction of no length means: as `old` has it. `order` says which axes.
fn aligned(old: Mat3, first: Vec3, second: Vec3, order: u8) -> Result<Mat3> {
    const ORDERS: [[usize; 3]; 6] = [[1, 2, 0], [1, 0, 2], [2, 1, 0], [2, 0, 1], [0, 2, 1], [0, 1, 2]];
    let [a, b, c] = *ORDERS.get(usize::from(order)).ok_or(ScriptError::OutOfRange)?;
    let direction = |v: Vec3, axis: usize| {
        if is_zero(&v) {
            return old[axis];
        }
        let v = normalized(v);
        if axis == 1 { v.map(|x| -x) } else { v }
    };
    let (first, second) = (direction(first, a), direction(second, b));
    // Three axes follow each other as x, y, z, x do, or the other way round.
    let follow = (a + 1) % 3 == b;
    let across = if follow { cross(first, second) } else { cross(second, first) };
    let mut axes = old;
    axes[a] = first;
    if !is_zero(&across) {
        axes[c] = normalized(across);
    }
    axes[b] = if follow { cross(axes[c], first) } else { cross(first, axes[c]) };
    Ok(axes)
}

/// Axes that have `back` as their y axis; the x axis lies flat. The z axis goes as far up as that allows, or down if it did before.
fn facing(back: Vec3, [_, y, z]: Mat3) -> Mat3 {
    const UPRIGHT: f32 = 0.001;
    let is_upright = |v: Vec3| v[0].abs() < UPRIGHT && v[1].abs() < UPRIGHT;
    let beside = if !is_upright(back) {
        [-back[0], -back[1], back[2] + 2.0]
    } else if is_upright(y) {
        z
    } else {
        y
    };
    let [x, y, _] = cross(beside, back);
    let mut up = cross([x, y, 0.0], back);
    if (up[2] > 0.0) != (z[2] > 0.0) {
        up = up.map(|x| -x);
    }
    [normalized(cross(back, up)), back, normalized(up)]
}

impl Machine<'_> {
    pub(super) fn about_moves(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            // A named actor to a place.
            200 => {
                let (actor, at) = self.owner(at)?;
                let (place, next) = self.vector(at)?;
                let node = self.world.scene_node_of(actor).ok_or(ScriptError::MissingPart("scene node"))?;
                self.put(actor, node, place)?;
                self.world.keep_place(node);
                return Ok(next);
            }
            // What is on the screen makes room for a menu, or comes back.
            414 => {
                let (begins, next) = self.bits_of(at)?;
                if begins != 0 { self.world.put_active_aside() } else { self.world.bring_active_back() }
                return Ok(next);
            }
            _ => {}
        }
        let target = self.take_target();
        if id == 346 {
            return self.steer(target, at);
        }
        let node = self.world.scene_node_of(target).ok_or(ScriptError::MissingPart("scene node"))?;
        match id {
            // To a place; by a way, in the world's axes or in its own.
            157 | 160 => {
                let (mut place, next) = self.vector(at)?;
                let mut end = next;
                if id == 160 {
                    let (in_world, next) = self.bits_of(next)?;
                    let own = *self.place_of(node)?;
                    let way = if in_world as u8 != 0 { place } else { own.direction(place) };
                    place = std::array::from_fn(|i| way[i] + own.position[i]);
                    end = next;
                }
                self.place_of(node)?.set_position(place);
                if self.has_mechanics(target) {
                    self.body_of(target)?.basic.ask_place(place);
                }
                self.was_moved(target, node)?;
                Ok(end)
            }
            // Its front, or that of one of its limbs, into a direction.
            161 => {
                let (front, next) = self.vector(at)?;
                self.face(node, front, None)?;
                self.was_moved(target, node)?;
                Ok(next)
            }
            217 => {
                let (front, at) = self.vector(at)?;
                let (limb, next) = self.bits_of(at)?;
                let Some(limb) = self.limb(target, limb)? else { return self.skip_rest(next) };
                let (in_world, next) = self.bits_of(next)?;
                let own = *self.place_of(node)?;
                if let Some(limb) = limb {
                    self.face(limb, front, (in_world as u8 == 0).then_some(own))?;
                    self.limb_was_moved(target, limb)?;
                }
                Ok(next)
            }
            // About one of its axes; one of its limbs about the z axis.
            163..=165 => {
                let (angle, next) = self.radians(at)?;
                self.turn_about(node, id as usize - 163, angle)?;
                self.was_moved(target, node)?;
                Ok(next)
            }
            223 => {
                let (limb, next) = self.bits_of(at)?;
                let Some(limb) = self.limb(target, limb)? else { return self.skip_rest(next) };
                let (angle, next) = self.radians(next)?;
                if let Some(limb) = limb {
                    self.turn_about(limb, 2, angle)?;
                    self.limb_was_moved(target, limb)?;
                }
                Ok(next)
            }
            166 => {
                let (axis, at) = self.vector(at)?;
                let (angle, next) = self.radians(at)?;
                self.place_of(node)?.rotate_own(normalized(axis), -angle);
                self.was_moved(target, node)?;
                Ok(next)
            }
            173 => {
                let (size, next) = self.vector(at)?;
                let flags = self.world.nodes[node.index()].flags;
                if flags & NO_SCALE != 0 {
                    return Ok(next);
                }
                let [x, y, z] = if flags & EVEN_SCALE != 0 { [size[0]; 3] } else { size };
                if self.has_mechanics(target) {
                    let basic = &mut self.body_of(target)?.basic;
                    basic.scale = [x, y, z];
                    basic.state |= state::KEEP_SCALE;
                } else {
                    self.place_of(node)?.set_scale(&[[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]]);
                }
                self.was_moved(target, node)?;
                Ok(next)
            }
            // Two axes into two directions, of the actor or of one of its limbs.
            171 | 229 => {
                let mut turned = node;
                let mut at = at;
                let mut of = None;
                if id == 229 {
                    let (limb, next) = self.bits_of(at)?;
                    let Some(limb) = self.limb(target, limb)? else { return self.skip_rest(next) };
                    let (in_world, next) = self.bits_of(next)?;
                    if in_world as u8 == 0 {
                        of = Some(*self.place_of(node)?);
                    }
                    turned = limb.unwrap_or(node);
                    at = next;
                }
                let (first, at) = self.vector(at)?;
                let (second, at) = self.vector(at)?;
                let (order, next) = self.bits_of(at)?;
                let [first, second] = [first, second].map(|v| of.map_or(v, |axes| axes.direction(v)));
                let place = self.place_of(turned)?;
                place.set_rotation(aligned(place.rotation, first, second, order as u8)?);
                let place = *place;
                self.world.keep_place(turned);
                if id == 229 {
                    self.figure_mut(target)?.must_place = true;
                } else if self.has_mechanics(target) {
                    self.body_of(target)?.ask_transform(&place);
                }
                Ok(next)
            }
            // Its front into a direction seen from above; it stands upright then.
            434 => {
                let (front, next) = self.vector(at)?;
                self.stand_and_face(target, node, front)?;
                Ok(next)
            }
            // To a place on the screen, in thousandths of it, and so far into it.
            410 => {
                self.world.activate(node);
                self.world.leave_sector(node);
                let mut part = [0.0; 3];
                let mut at = at;
                for part in &mut part {
                    let (n, next) = self.integer(at)?;
                    *part = (Wide::from(n) * Wide::from(0.001f32)) as f32;
                    at = next;
                }
                let view = self.world.display;
                let position = view.point_at(part);
                let place = self.place_of(node)?;
                place.set_position(position);
                place.kind = Kind::Scaled;
                let size = view.size_of_pixels();
                (place.linear[0][0], place.linear[2][2]) = (size, size);
                if self.has_mechanics(target) {
                    self.put(target, node, position)?;
                }
                self.world.keep_place(node);
                Ok(at)
            }
            // From the screen back into the hero's sector.
            412 => {
                self.world.deactivate(node);
                let hero = self.world.play.hero.ok_or(ScriptError::Nobody)?;
                let sector_of = |actor: &Actor| actor.whereabouts.as_ref().and_then(|w| w.sector);
                let hero = self.world.actor_id(hero);
                let sector = sector_of(&self.world.actors[hero.index()]).ok_or(ScriptError::Nobody)?;
                let whereabouts = self.world.actors[target.index()].whereabouts.as_mut();
                whereabouts.ok_or(ScriptError::MissingPart("whereabouts"))?.sector = Some(sector);
                self.world.enter_sector(node, sector);
                Ok(at)
            }
            _ => self.about_speeds(id, target, at),
        }
    }

    /// Speeds that the body takes in its next step. Without a body, nothing, not even the arguments.
    fn about_speeds(&mut self, id: u32, target: Id<Actor>, at: usize) -> Result<usize> {
        // The original looks at whole vectors before it looks for a body.
        let given = if matches!(id, 176 | 182 | 188 | 194 | 207 | 263) { Some(self.eval(at)?) } else { None };
        if !self.has_mechanics(target) {
            return Ok(given.map_or(at, |(_, next)| next));
        }
        if let Some((value, next)) = given {
            if id == 263 {
                let Value::Real(gravity) = value else { return Err(ScriptError::WrongType(value)) };
                self.body_of(target)?.basic.gravity = gravity;
                return Ok(next);
            }
            let v = value.as_vector()?;
            let Body { basic, advanced, .. } = self.body_of(target)?;
            match id {
                176 | 182 => SET.give(basic, &[0, 1, 2], v, id == 182),
                188 | 194 => ADD.give(basic, &[0, 1, 2], v, id == 194),
                _ => {
                    advanced.as_mut().ok_or(ScriptError::MissingPart("advanced body"))?.push_speed = v;
                    basic.does |= does::PUSH_IN_WORLD | 7 * does::PUSH_X;
                }
            }
            return Ok(next);
        }
        let (speed, in_world, axes): (Speed, bool, &[usize]) = match id {
            178 => (SET, false, &[1]),
            179 => (SET, false, &[2]),
            181 => (SET, false, &[0, 1, 2]),
            185 => (SET, true, &[2]),
            187 => (SET, true, &[0, 1, 2]),
            195 => (ADD, true, &[0]),
            198 => (ADD, true, &[0, 1]),
            // May cross all barriers again.
            288 => {
                self.body_of(target)?.basic.does &= !(7 * does::BARRIER_X);
                return Ok(at);
            }
            _ => return Err(ScriptError::Unknown(Op::Procedure(id))),
        };
        let mut v = [0.0; 3];
        let mut at = at;
        for axis in axes {
            let (value, next) = self.eval(at)?;
            // The original keeps the bits of a whole number.
            let Value::Real(x) = value else { return Err(ScriptError::WrongType(value)) };
            v[*axis] = x;
            at = next;
        }
        speed.give(&mut self.body_of(target)?.basic, axes, v, in_world);
        Ok(at)
    }

    /// Puts an actor somewhere; its body begins anew there.
    fn put(&mut self, actor: Id<Actor>, node: Id<SceneNode>, place: Vec3) -> Result<()> {
        if self.has_mechanics(actor) {
            self.body_of(actor)?;
            self.world.place_body(node, place);
        } else {
            self.place_of(node)?.set_position(place);
        }
        Ok(())
    }

    fn stand_and_face(&mut self, actor: Id<Actor>, node: Id<SceneNode>, front: Vec3) -> Result<()> {
        let place = self.place_of(node)?;
        let [_, y, z] = place.rotation;
        let mut flat = [front[0], front[1], 0.0];
        if is_zero(&flat) {
            flat = [-y[0], -y[1], 0.0];
        }
        if is_zero(&flat) {
            flat = z;
        }
        let share = coarse_inverse_sqrt(length_squared(flat) as f32);
        let [x, y, z] = flat.map(|c| share * c);
        // The part that goes up is only there if the actor lies on its front, and keeps its sign then.
        let axes = [[-y, x, 0.0], [-x, -y, z], [0.0, 0.0, 1.0]];
        place.set_rotation(axes);
        let world = &mut *self.world;
        world.nodes[node.index()].updated = world.scene_update;
        let parent = world.nodes[node.index()].parent.ok_or(ScriptError::MissingPart("parent"))?;
        let is_carried = match world.nodes[parent.index()].content {
            Content::Actor(_) => true,
            Content::Sector(_) => false,
            Content::Other { kind, .. } => kind & 2 != 0,
        };
        if is_carried {
            world.keep_place(node);
        } else {
            let own = world.nodes[node.index()].to_parent.ok_or(ScriptError::MissingPart("transform"))?;
            world.transforms[own.index()].set_rotation(axes);
        }
        if self.places_children(actor)? {
            let place = self.world.nodes[node.index()].to_world.ok_or(ScriptError::MissingPart("transform"))?;
            self.world.update_tree(node, place);
        }
        if self.has_mechanics(actor) {
            self.body_of(actor)?.ask_rotation(axes);
        }
        Ok(())
    }

    pub(super) fn radians(&mut self, at: usize) -> Result<(f32, usize)> {
        let (value, next) = self.eval(at)?;
        let degrees = if let Value::Real(x) = value { x.into() } else { Wide::from(value.as_integer()?) };
        Ok(((degrees * Wide::from(RADIANS)) as f32, next))
    }

    pub(super) fn place_of(&mut self, node: Id<SceneNode>) -> Result<&mut Transform> {
        let place = self.world.nodes[node.index()].to_world.ok_or(ScriptError::MissingPart("transform"))?;
        Ok(&mut self.world.transforms[place.index()])
    }

    pub(super) fn has_mechanics(&self, actor: Id<Actor>) -> bool {
        self.world.actors[actor.index()].mechanics.is_some()
    }

    pub(super) fn body_of(&mut self, actor: Id<Actor>) -> Result<&mut Body> {
        let mechanics = self.world.actors[actor.index()].mechanics.as_mut();
        mechanics.and_then(|m| m.body.as_deref_mut()).ok_or(ScriptError::MissingPart("body"))
    }

    /// The node of a limb by its number, if the limb is there. `None` for the number that means no limb.
    #[allow(clippy::option_option)]
    fn limb(&self, actor: Id<Actor>, number: u32) -> Result<Option<Option<Id<SceneNode>>>> {
        let number = number as u8;
        if number == u8::MAX {
            return Ok(None);
        }
        let limbs = &self.figure_of(actor)?.limbs.all;
        if limbs.is_empty() {
            return Ok(Some(None));
        }
        let limb = limbs.get(usize::from(number)).ok_or(ScriptError::OutOfRange)?;
        Ok(Some(limb.node))
    }

    /// Turns a node so that its front, which is against its y axis, points somewhere. `of`: the direction is in these axes.
    fn face(&mut self, node: Id<SceneNode>, front: Vec3, of: Option<Transform>) -> Result<()> {
        let place = self.place_of(node)?;
        let back = if is_zero(&front) {
            place.rotation[1]
        } else {
            let back = front.map(|x| -x);
            normalized(of.map_or(back, |axes| axes.direction(back)))
        };
        place.set_rotation(facing(back, place.rotation));
        Ok(())
    }

    fn turn_about(&mut self, node: Id<SceneNode>, axis: usize, angle: f32) -> Result<()> {
        let place = self.place_of(node)?;
        place.set_rotation(about(axis, angle).map(|column| place.turn(column)));
        Ok(())
    }

    fn places_children(&mut self, actor: Id<Actor>) -> Result<bool> {
        let has_mechanics = self.has_mechanics(actor);
        let custom = self.standard(actor)?.custom;
        Ok(custom & PLACES_CHILDREN != 0 && (!has_mechanics || custom & PLACES_CHILDREN_WITH_BODY != 0))
    }

    /// Lets everything else know that an actor's place in the world was changed.
    fn was_moved(&mut self, actor: Id<Actor>, node: Id<SceneNode>) -> Result<()> {
        let places_children = self.places_children(actor)?;
        self.node_was_moved(node, places_children)?;
        if self.has_mechanics(actor) {
            let place = *self.place_of(node)?;
            self.body_of(actor)?.ask_transform(&place);
        }
        Ok(())
    }

    fn limb_was_moved(&mut self, actor: Id<Actor>, limb: Id<SceneNode>) -> Result<()> {
        self.node_was_moved(limb, true)?;
        self.figure_mut(actor)?.must_place = true;
        Ok(())
    }

    fn node_was_moved(&mut self, id: Id<SceneNode>, places_children: bool) -> Result<()> {
        let world = &mut *self.world;
        let node = &mut world.nodes[id.index()];
        let own = node.to_world.ok_or(ScriptError::MissingPart("transform"))?;
        node.updated = world.scene_update;
        node.parent.ok_or(ScriptError::MissingPart("parent"))?;
        world.keep_place(id);
        if places_children {
            // The node itself is up to date, so what it is given as its parent's place does not matter.
            world.update_tree(id, own);
        }
        Ok(())
    }
}
