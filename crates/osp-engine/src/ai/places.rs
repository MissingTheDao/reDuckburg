//! Functions about where things are, which way they look, and the ways between them.

use super::presence::OnlyMinds;
use super::*;
use crate::dynamics::response::touched;
use crate::dynamics::{does, Report, Touch};
use crate::figure::Figure;
use crate::intersect::Segment;
use crate::math::{apply, coarse_sqrt, mul};
use crate::routes::{Change, Route};
use crate::transform::Transform;
use crate::world::Content;

/// The answer of a function that finds nothing on a route.
const NOTHING: Value = Value::Integer(-1);
/// Tags of values that hold bits.
const ABILITIES: u32 = 0x2b;
const SURFACE: u32 = 0x1a;

impl Machine<'_> {
    pub(super) fn about_places(&mut self, id: u32, at: usize) -> Step {
        match id {
            // How far another actor is in the target's axes: x, y, z, on the ground. Then the same from middle to middle.
            4..=9 | 11..=16 => self.distance_along(id, at),
            // From middle to middle.
            10 => {
                let target = self.take_target();
                let (other, next) = self.owner(at)?;
                let (there, here) = (self.middle(other)?, self.middle(target)?);
                let gap = std::array::from_fn(|i| there[i] - here[i]);
                Ok((Value::Real(coarse_sqrt(length_squared(gap) as f32)), next))
            }
            17 => {
                let target = self.take_target();
                let (point, next) = self.point(at)?;
                let there = self.world.position_of(point.ok_or(ScriptError::Nobody)?);
                let here = self.world.transform_of(target)?.position;
                let gap = std::array::from_fn(|i| here[i] - there[i]);
                Ok((Value::Real(length_squared(gap).sqrt() as f32), next))
            }
            18 => {
                let (point, next) = self.point(at)?;
                Ok((Value::Vector(point.map_or([0.0; 3], |p| self.world.position_of(p))), next))
            }
            114..=117 => self.best_place(id, at),
            // A round through a whole network from one place on, once or over and over: how many places it has.
            122 | 123 => {
                let target = self.take_target();
                let (network, at) = self.network(at)?;
                let (from, next) = self.point(at)?;
                let networks = &self.world.networks;
                let (Some(route), Some(network)) = (&mut self.world.actors[target.index()].route, network) else {
                    return Ok((Value::Integer(0), next));
                };
                let Some(round) = networks[network.index()].round_trip(from) else {
                    **route = Route::default();
                    return Ok((Value::Integer(0), next));
                };
                let count = round.nodes.len() as i32;
                route.follow(round, id == 123);
                Ok((Value::Integer(count), next))
            }
            126..=138 => self.on_route(id, at),
            // Where a place is seen on the screen, in thousandths of its size; the height in the world stays beside it.
            285 => {
                let (place, next) = self.vector(at)?;
                let view = self.world.view.as_ref().ok_or(ScriptError::MissingPart("view"))?;
                let seen = view.place_of(place);
                let part = |i: usize| (1000.0 / Wide::from(view.size[i]) * Wide::from(seen[i])) as f32;
                Ok((Value::Vector([part(0), part(1), place[2]]), next))
            }
            // Of what sort of way a place in a network is part.
            144 => {
                let (network, at) = self.network(at)?;
                let (point, next) = self.point(at)?;
                let network = &self.world.networks[network.ok_or(ScriptError::Nobody)?.index()];
                let sort = network.nodes.iter().find(|n| n.waypoint == point).map_or(0, |n| n.kind.now);
                Ok((Value::Other { tag: ABILITIES, word: sort }, next))
            }
            // Where it looks: the actor, one of its limbs.
            164 => {
                let target = self.take_target();
                Ok((Value::Vector(self.world.transform_of(target)?.rotation[1].map(|x| -x)), at))
            }
            165 => {
                let target = self.take_target();
                Ok((Value::Vector(self.world.transform_of(target)?.rotation[0]), at))
            }
            166 => {
                let target = self.take_target();
                let body = self.world.actors[target.index()].mechanics.as_ref().and_then(|m| m.body.as_ref());
                let tilts = body.is_some_and(|b| b.basic.does & does::TILT != 0);
                let up = if tilts { [0.0, 0.0, 1.0] } else { self.world.transform_of(target)?.rotation[2] };
                Ok((Value::Vector(up), at))
            }
            // Where a part of the figure is, and which way it looks: in the world, or on request within what it hangs at.
            211 | 214 => {
                let target = self.take_target();
                let (limb, next) = self.integer(at)?;
                let limb = limb as u8;
                if limb == 0xff {
                    // The original also leaves out what follows the call.
                    return Ok((Value::Vector([0.0; 3]), self.skip_rest(next)?));
                }
                let (in_world, next) = if id == 214 { self.bits_of(next)? } else { (1, next) };
                let limb = self.figure_of(target)?.limbs.all.get(usize::from(limb)).and_then(|l| l.node);
                let node = limb.or(self.world.scene_node_of(target)).ok_or(ScriptError::MissingPart("scene node"))?;
                let place = if in_world == 0 {
                    let place = self.world.nodes[node.index()].to_parent.ok_or(ScriptError::MissingPart("transform"))?;
                    self.world.transforms[place.index()]
                } else {
                    *self.transform_at(node)?
                };
                let v = if id == 211 { place.position } else { place.rotation[1].map(|x| -x) };
                Ok((Value::Vector(v), next))
            }
            // The normal of what the body touched.
            191 => {
                let (touch, next) = self.touch(at)?;
                Ok((Value::Vector(touch.map_or([0.0; 3], |t| t.normal)), next))
            }
            // Where the body touched something, and what the surfaces are that it touched.
            193 => {
                let (touch, next) = self.touch(at)?;
                Ok((Value::Vector(touch.map_or([0.0; 3], |t| t.point)), next))
            }
            197 => {
                let target = self.take_target();
                let r = *self.report(target).ok_or(ScriptError::MissingPart("report"))?;
                let of = |t: &Touch| t.other.and_then(|m| self.world.materials[m.index()].flags).unwrap_or(0);
                let sorts = [
                    (touched::BODY, r.body),
                    (touched::FLOOR, r.floor),
                    (touched::WALL, r.wall),
                    (touched::SPECIAL, r.special),
                    (touched::CEILING, r.ceiling),
                ];
                let mut flags = sorts.iter().filter(|(kind, _)| r.kinds & kind != 0).fold(0, |all, (_, t)| all | of(t));
                if r.kinds == 0 {
                    flags |= of(&r.first);
                }
                Ok((Value::Other { tag: SURFACE, word: flags.into() }, at))
            }
            // Frames of the figure's animation: how many, and which one it shows.
            148 | 149 => {
                let target = self.take_target();
                let figure = self.figure_of(target)?;
                let state = figure.state.ok_or(ScriptError::Nobody)?;
                let clip = self.world.figures.clip(state).ok_or(ScriptError::Nobody)?;
                let n = if id == 148 { clip.frame_count } else { figure.frame };
                Ok((Value::Integer(n.into()), at))
            }
            // Makes an actor like a model, and counts those that somebody made.
            66 => {
                let (model, at) = self.actor(at)?;
                let (position, next) = self.vector(at)?;
                let maker = self.world.scene_node_of(self.me).ok_or(ScriptError::MissingPart("scene node"))?;
                let loose = self.world.loose.ok_or(ScriptError::Nobody)?;
                let model = model.filter(|m| self.world.is_spawnable(*m));
                let number = model.and_then(|m| self.world.actors[m.index()].standard.as_ref()).map(|s| s.model);
                let mut place = Transform::default();
                place.set_position(position);
                let new = number.and_then(|n| self.world.make_actor(n, loose, maker, place, &mut OnlyMinds));
                Ok((Value::Actor(new.map(|n| self.world.actor_id(n))), next))
            }
            43 => self.energy(at),
            206 => self.last_hit(at),
            // Who carries the target.
            241 => {
                let target = self.take_target();
                if self.world.actors[target.index()].mechanics.is_none() {
                    return Err(ScriptError::MissingPart("body"));
                }
                let node = self.world.scene_node_of(target).ok_or(ScriptError::MissingPart("scene node"))?;
                let above = |n: Id<SceneNode>| self.world.nodes[n.index()].parent;
                let carrier = std::iter::successors(above(node), |n| above(*n)).find_map(|n| match self.world.nodes[n.index()].content {
                    Content::Actor(actor) => Some(actor),
                    _ => None,
                });
                Ok((Value::Actor(carrier), at))
            }
            // Whether a place lies in the sector that is everywhere else.
            286 => {
                let (p, next) = self.vector(at)?;
                let root = self.world.sector_root.ok_or(ScriptError::Nobody)?;
                let sector = self.world.find_sector(root, p).ok_or(ScriptError::Nobody)?;
                Ok((Value::Integer(i32::from(self.world.nodes[sector.index()].next.is_none())), next))
            }
            _ => self.about_directions(id, at),
        }
    }

    pub(super) fn figure_of(&self, actor: Id<Actor>) -> Result<&Figure> {
        self.world.actors[actor.index()].figure.as_deref().ok_or(ScriptError::MissingPart("figure"))
    }

    pub(super) fn figure_mut(&mut self, actor: Id<Actor>) -> Result<&mut Figure> {
        self.world.actors[actor.index()].figure.as_deref_mut().ok_or(ScriptError::MissingPart("figure"))
    }

    /// The place of a network that is nearest to the target, or that lies most in a direction (116, 117). On request only one
    /// that the target sees. 115 and 117 leave two places out, and those that are not part of all the sorts of ways asked for.
    fn best_place(&mut self, id: u32, at: usize) -> Step {
        let target = self.take_target();
        let (network, at) = self.network(at)?;
        let (must_see, mut at) = self.integer(at)?;
        let mut sorts = 0;
        let mut left_out = [None; 2];
        let is_choosy = matches!(id, 115 | 117);
        if is_choosy {
            (sorts, at) = self.bits_of(at)?;
            for place in &mut left_out {
                (*place, at) = self.point(at)?;
            }
        }
        let mut direction = None;
        if id >= 116 {
            let (v, next) = self.vector(at)?;
            (direction, at) = (Some(v), next);
        }
        let Some(network) = network else { return Ok((Value::Point(None), at)) };
        let here = self.world.transform_of(target)?.position;
        let whereabouts = self.world.actors[target.index()].whereabouts.as_ref();
        let sector = whereabouts.ok_or(ScriptError::MissingPart("whereabouts"))?.sector.ok_or(ScriptError::Nobody)?;
        let mut best: (f32, Waypoint) = (-1.0, None);
        for node in &self.world.networks[network.index()].nodes {
            if is_choosy && (left_out.contains(&node.waypoint) || node.kind.now & sorts != sorts) {
                continue;
            }
            let point = node.waypoint.ok_or(ScriptError::Nobody)?;
            let there = self.world.position_of(point);
            let gap: Vec3 = std::array::from_fn(|i| there[i] - here[i]);
            let far = length_squared(gap).sqrt();
            let (worth, is_better) = match direction {
                None => (far as f32, best.0 == -1.0 || far < Wide::from(best.0)),
                Some(v) => {
                    let along = mul(gap[0], v[0]) + mul(gap[1], v[1]) + mul(gap[2], v[2]);
                    let along = (along / far) as f32;
                    (along, best.0 == -1.0 || best.0 < along)
                }
            };
            if is_better && (must_see == 0 || !self.world.hides(sector, &Segment { start: here, dir: gap })) {
                best = (worth, node.waypoint);
            }
        }
        Ok((Value::Point(best.1), at))
    }

    /// One of the places that the target's body touched, by its number.
    fn touch(&mut self, at: usize) -> Result<(Option<Touch>, usize)> {
        let target = self.take_target();
        let (which, next) = self.integer(at)?;
        let r = self.report(target).ok_or(ScriptError::MissingPart("report"))?;
        Ok(([r.first, r.floor, r.wall, r.body, r.special, r.ceiling].get(which as usize).copied(), next))
    }

    /// What the body noted of the last step.
    pub(super) fn report(&self, actor: Id<Actor>) -> Option<&Report> {
        let mechanics = self.world.actors[actor.index()].mechanics.as_ref()?;
        mechanics.body.as_ref()?.report.as_ref()
    }

    fn transform_at(&self, node: Id<SceneNode>) -> Result<&Transform> {
        let place = self.world.nodes[node.index()].to_world.ok_or(ScriptError::MissingPart("transform"))?;
        Ok(&self.world.transforms[place.index()])
    }

    /// The middle of an actor's bounds; without any, its place.
    fn middle(&self, actor: Id<Actor>) -> Result<Vec3> {
        let place = self.world.transform_of(actor)?;
        let node = self.world.scene_node_of(actor).ok_or(ScriptError::MissingPart("scene node"))?;
        let Some(bounds) = self.world.nodes[node.index()].bounds else { return Ok(place.position) };
        let [x, y, z, ..] = self.world.solids.bounds[bounds.index()].0;
        let turned = apply(&place.rotation, [x, y, z]);
        Ok(std::array::from_fn(|i| turned[i] + place.position[i]))
    }

    fn distance_along(&mut self, id: u32, at: usize) -> Step {
        let target = self.take_target();
        let (other, next) = self.owner(at)?;
        let (here, there) = if id < 11 {
            (self.world.transform_of(target)?.position, self.world.transform_of(other)?.position)
        } else {
            (self.middle(target)?, self.middle(other)?)
        };
        let gap = std::array::from_fn(|i| here[i] - there[i]);
        let [x, y, z] = self.world.transform_of(other)?.rigid_inverse().direction(gap);
        let far = |a: f32, b: f32| (mul(a, a) + mul(b, b)).sqrt() as f32;
        let distance = match id {
            4 | 11 => x,
            5 | 12 => y,
            6 | 13 => z,
            7 | 14 => far(y, x),
            8 | 15 => far(z, x),
            _ => far(z, y),
        };
        Ok((Value::Real(distance), next))
    }

    fn on_route(&mut self, id: u32, at: usize) -> Step {
        let target = self.take_target();
        let actor = target.index();
        if self.world.actors[actor].route.is_none() {
            // The arguments stay where they are and count as what comes next.
            return Ok((NOTHING, at));
        }
        let number = |n: i32| Value::Integer(n);
        if let 126 | 128 | 129 = id {
            let route = self.route(actor);
            let Some(network) = &route.network else { return Ok((NOTHING, at)) };
            let n = match id {
                126 => route.at,
                128 => 0,
                _ => network.nodes.len() as i32 - 1,
            };
            return Ok((number(n), at));
        }
        if let 137 | 138 = id {
            let (point, next) = self.point(at)?;
            let i = self.route(actor).number_of(point);
            return Ok((number(if id == 137 || i == -1 { i } else { self.route(actor).go_to(i) }), next));
        }
        let (i, at) = self.integer(at)?;
        let route = self.route(actor);
        Ok(match id {
            127 => (number(route.go_to(i)), at),
            130 => (number(route.go_on(i)), at),
            131 => (number(route.go_on(i.wrapping_neg())), at),
            132 => (Value::Point(route.waypoint(i)), at),
            133 => (Value::Other { tag: ABILITIES, word: route.arc(i).map_or(0, |a| a.abilities.now) }, at),
            134 => {
                let (bits, at) = self.bits_of(at)?;
                let (how, next) = self.integer(at)?;
                let arc = self.route(actor).arc_mut(i);
                let done = arc.map(|arc| arc.change_abilities(Change::from_number(how as u32), bits));
                (number(if done.is_some() { 0 } else { -1 }), next)
            }
            135 => (number(route.arc(i).map_or(0, |a| a.length.now)), at),
            _ => {
                let (length, next) = self.integer(at)?;
                let done = self.route(actor).arc_mut(i).map(|arc| arc.length.now = length);
                (number(if done.is_some() { 0 } else { -1 }), next)
            }
        })
    }

    fn route(&mut self, actor: usize) -> &mut Route {
        self.world.actors[actor].route.as_mut().expect("the route just seen")
    }

    /// A value that holds bits, whatever they mean.
    pub(super) fn bits_of(&mut self, at: usize) -> Result<(u32, usize)> {
        match self.eval(at)? {
            (Value::Other { word, .. }, next) => Ok((word, next)),
            (other, next) => Ok((other.as_integer()? as u32, next)),
        }
    }
}
