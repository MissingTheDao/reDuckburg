//! How a camera follows its target: it goes where it should be, a little slower than that, around obstacles, and looks at
//! the target.

use super::angles::{turn_slowly, without, Limits, Turn};
use super::contact::Contact;
use super::response::{touched, MOST_CONTACTS};
use super::step::Search;
use super::{is_small, negated, scale_wide, sub, Body, Complex, Report};
use crate::collide::Surface;
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::world::World;
use osp_image::{orig_struct, Id};

orig_struct! {
    /// Where a camera goes in this step.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Shot: 0x1c {
        0x00 place: Vec3,
        /// How far it turned about its goal in the last step.
        0x0c angle: f32,
        0x10 target: Vec3,
    }
}

/// `Complex::follow_flags`: what the camera does at once instead of slowly.
pub mod at_once {
    pub const GO: u16 = 0x01;
    pub const CHANGE_SPEED: u16 = 0x02;
    pub const TURN: u16 = 0x04;
    pub const CHANGE_TURN: u16 = 0x08;
    pub const LOOK: u16 = 0x10;
    pub const CHANGE_LOOK: u16 = 0x20;
    pub const THROUGH_WALLS: u16 = 0x40;
    /// Keeps its rotation and looks ahead.
    pub const KEEP_ROTATION: u16 = 0x80;
    /// Does not look for walls while it stands still.
    pub const REST: u16 = 0x100;
}

/// `Report::camera_flags`.
mod camera {
    pub const OBSTACLE: u8 = 1;
    /// No way around it.
    pub const STUCK: u8 = 2;
}

/// The nearest point of a wall that the camera found.
struct Obstacle {
    time: f32,
    normal: Vec3,
    point: Vec3,
    rest: Vec3,
}

/// The camera keeps this far from walls.
const MARGIN: f32 = 0.02;

fn unit_or_same(v: Vec3) -> Vec3 {
    if is_small(v) { v } else { normalized(v) }
}

fn is_near(a: Vec3, b: Vec3) -> bool {
    let [x, y, z] = sub(a, b).map(|x| Wide::from(x.abs()));
    ((z + y + x) as f32) < MARGIN
}

impl Body {
    fn camera(&mut self) -> (&mut Complex, &mut Report) {
        let report = self.report.as_mut().expect("a camera's report");
        (self.complex.as_mut().expect("a camera's body"), report)
    }

    /// Decides where the camera would go without walls. `here` is where its node is.
    fn aim(&mut self, shot: &mut Shot, here: &Transform, seconds: f32) {
        use at_once::*;
        let (complex, report) = self.camera();
        let at_once = |flag: u16| complex.follow_flags & flag != 0;
        let limits = |[most, speed_up, slow_down]: [f32; 3], no_limit: u16, no_change: u16| Limits {
            most: most * seconds,
            speed_up,
            slow_down,
            no_limit: at_once(no_limit),
            no_change: at_once(no_change),
        };
        let length = |v: Vec3| length_squared(v).sqrt() as f32;
        let start = here.position;
        let go = limits(complex.go_limits, GO, CHANGE_SPEED);
        let first_step = go.way(complex.way, length(report.last_way)).unwrap_or(complex.way);
        shot.place = add(start, first_step);
        if !at_once(TURN) {
            // Around the goal it may only turn so fast.
            let to_goal = unit_or_same(sub(complex.goal, start));
            let to_goal_then = sub(complex.goal, shot.place);
            let distance = length(to_goal_then);
            let then = if distance == 0.0 {
                to_goal_then
            } else {
                scale_wide(to_goal_then, 1.0 / Wide::from(distance))
            };
            let mut turn = Turn::between(to_goal, then);
            shot.angle = limits(complex.turn_limits, TURN, CHANGE_TURN).angle(turn.angle, shot.angle);
            let mut direction = to_goal;
            if shot.angle != 0.0 {
                turn.angle = shot.angle;
                direction = turn.apply(to_goal);
            }
            shot.place = add(negated(scale(direction, distance)), complex.goal);
        }
        if !at_once(GO) || !at_once(TURN) {
            let way = turn_slowly(sub(shot.place, start), report.last_way, complex.way_softness);
            shot.place = add(way, start);
        }
        if at_once(KEEP_ROTATION) {
            shot.target = add(negated(here.rotation[1]), start);
            report.last_look = [0.0; 3];
            return;
        }
        let way = sub(complex.target, shot.target);
        let look = limits(complex.look_limits, LOOK, CHANGE_LOOK);
        let step = look.way(way, length(report.last_look)).unwrap_or(way);
        // With a limit of 0 the original goes on with the step from above.
        let step = if look.most == 0.0 && !look.no_limit && length(way) > super::SMALL { first_step } else { step };
        let step = turn_slowly(step, report.last_look, complex.look_softness);
        shot.target = add(step, shot.target);
        report.last_look = step;
    }

    /// Slides along the walls between the camera and where it wants to go. `obstacle` finds the first one on a way.
    fn slide(
        &mut self,
        shot: &mut Shot,
        here: Vec3,
        mut obstacle: impl FnMut(Vec3, Vec3) -> Option<Obstacle>,
    ) -> Vec3 {
        const MOST_WALLS: usize = 5;
        const HEAD_ON: f32 = -0.7;
        const SAME_WAY: f32 = 0.7;
        #[expect(clippy::approx_constant, reason = "the original's number")]
        const FLAT: f32 = 0.523_598_8;
        const BACK: f32 = 2.617_993_8;
        let (complex, report) = self.camera();
        let wanted = shot.place;
        let (mut at, mut goto) = (here, wanted);
        let mut last_way = unit_or_same(report.last_way);
        report.kinds = 0;
        report.camera_flags &= !camera::OBSTACLE;
        let mut turned_back = false;
        let (mut walls, mut edges): (Vec<Vec3>, Vec<Vec3>) = (vec![], vec![]);
        let rests = is_near(at, goto) && complex.follow_flags & at_once::REST != 0;
        let through_walls = complex.follow_flags & at_once::THROUGH_WALLS != 0;
        if through_walls {
            at = wanted;
        }
        let mut looks = !rests && !through_walls;
        while looks {
            let Some(wall) = obstacle(at, goto) else {
                at = goto;
                break;
            };
            let n = wall.normal;
            report.first.normal = n;
            let to_wanted = sub(wanted, here);
            let distance = length_squared(to_wanted).sqrt() as f32;
            if report.camera_flags & camera::OBSTACLE == 0 && distance != 0.0 {
                report.camera_flags &= !camera::STUCK;
                let against = mul(to_wanted[1], n[1]) + mul(n[0], to_wanted[0]) + mul(to_wanted[2], n[2]);
                if against / Wide::from(distance) < Wide::from(HEAD_ON) {
                    let to_goal = normalized(sub(complex.goal, here));
                    let to_wanted = scale_wide(to_wanted, 1.0 / Wide::from(distance));
                    let same = mul(to_wanted[1], to_goal[1]) + mul(to_goal[0], to_wanted[0]) + mul(to_wanted[2], to_goal[2]);
                    if same > Wide::from(SAME_WAY) {
                        report.camera_flags |= camera::STUCK;
                    }
                }
            }
            report.kinds = touched::WALL;
            report.camera_flags |= camera::OBSTACLE;
            if wall.time < 0.0 {
                // Already inside.
                let deep = length_squared(wall.rest).sqrt();
                let out = normalized(wall.rest);
                at = add(scale_wide(out, deep + Wide::from(MARGIN)), goto);
                break;
            }

            let hit = add(scale(sub(goto, at), wall.time), at);
            let is_known = walls.contains(&n);
            let mut left = [0.0; 3];
            if !is_known {
                if walls.len() == MOST_WALLS {
                    at = here;
                    break;
                }
                walls.push(n);
                let mut away = normalized(sub(hit, wall.point));
                if Turn::between(away, n).angle < FLAT {
                    away = n;
                }
                let step = sub(hit, at);
                if !is_small(step) {
                    let length = length_squared(step).sqrt();
                    let shorter = (length - Wide::from(MARGIN)) as f32;
                    let share = if shorter >= 0.0 { Wide::from(shorter) / Wide::from(length as f32) } else { 0.0 };
                    at = add(at, scale_wide(step, share));
                }
                left = without(sub(wanted, at), away);
                if !is_small(last_way) && !is_small(left) {
                    turned_back |= Turn::between(normalized(left), last_way).angle > BACK;
                }
            }
            if turned_back || is_known {
                // Between two walls only the edge is left.
                let other = walls[walls.len() - 1];
                if walls.len() < 2 || other == n || edges.len() == MOST_WALLS {
                    report.camera_flags |= camera::STUCK;
                    break;
                }
                left = sub(wanted, at);
                let edge = normalized(cross(other, n));
                if edges.contains(&edge) {
                    break;
                }
                edges.push(edge);
                left = sub(left, without(left, edge));
            }
            if left == [0.0; 3] {
                last_way = [0.0; 3];
            } else {
                goto = add(at, left);
                last_way = normalized(left);
            }
            looks = !is_near(at, goto);
        }

        report.last_way = sub(at, here);
        let (before, now) = (sub(complex.goal, here), sub(complex.goal, at));
        shot.angle = if is_small(before) || is_small(now) {
            0.0
        } else {
            Turn::between(normalized(before), normalized(now)).angle
        };
        at
    }

    /// Tells how much a complex body turned: the angle between where it looked and the axis in its report.
    pub fn measure_turn(&mut self) {
        let y = self.basic.previous.rotation[1];
        let (Some(_), Some(report)) = (&self.complex, &mut self.report) else { return };
        let v = report.turn_axis;
        let cosine = (mul(y[1], v[1]) + mul(v[0], y[0]) + mul(y[2], v[2])) as f32;
        let angle = acos(Wide::from(cosine.clamp(-1.0, 1.0))) as f32;
        let side = (mul(v[0], y[1]) - mul(v[1], y[0])) as f32;
        report.turn_angle = if side > 0.0 { angle } else { -angle };
        report.turn_axis = [0.0, 0.0, 1.0];
    }
}

/// Axes of a camera at `place` that looks at `target`: its back is along y. `own_up` is what it takes if it looks along
/// `up`.
pub(crate) fn look_at(place: Vec3, target: Vec3, up: Vec3, own_up: Vec3) -> Mat3 {
    const ALONG: f32 = 0.2;
    let way = sub(place, target);
    let back = unit_or_same(way);
    let mut up = up;
    if length_squared(without(way, up)).sqrt() < Wide::from(ALONG) {
        up = own_up;
    }
    let mut side = cross(back, up);
    if side == [0.0; 3] {
        side = cross(back, own_up);
    }
    let side = normalized(side);
    [side, back, normalized(cross(side, back))]
}

impl World {
    /// Moves a camera by one step. `shot.place` is where it would be without walls.
    ///
    /// # Panics
    /// If the node is no camera with a complex body and a report.
    pub fn step_camera(&mut self, node: Id<SceneNode>, shot: &mut Shot, seconds: f32, search: &mut impl Search) {
        let mut body = *self.body(node).expect("a camera's body");
        let here = self.transforms[self.nodes[node.index()].to_world.expect("a transform").index()];
        body.aim(shot, &here, seconds);
        let place = body.slide(shot, here.position, |from, to| {
            let at = |position| {
                let mut t = Transform::default();
                t.set_position(position);
                t
            };
            first_obstacle(&search.contacts(self, node, &at(from), &at(to), MOST_CONTACTS), from)
        });
        let complex = body.complex.as_ref().expect("a camera's body");
        let to_parent = self.nodes[node.index()].to_parent.expect("a transform");
        let mut t = self.transforms[to_parent.index()];
        if complex.follow_flags & at_once::KEEP_ROTATION == 0 {
            t.set_rotation(look_at(place, shot.target, complex.up, here.rotation[2]));
        }
        t.set_position(place);
        // Cameras hang under the root, so both are the same.
        self.transforms[to_parent.index()] = t;
        self.transforms[self.nodes[node.index()].to_world.expect("a transform").index()] = t;
        *self.body_mut(node).expect("a camera's body") = body;
    }
}

/// The first wall in the way that one cannot look through. One that the camera is inside of counts if there is no other.
fn first_obstacle(contacts: &[Contact], from: Vec3) -> Option<Obstacle> {
    let blocks = |s: &Surface| !s.is_see_through();
    let mut inside = None;
    for c in contacts.iter().filter(|c| blocks(&c.other)) {
        let n = c.normal;
        let of = |v: Vec3| mul(n[1], v[1]) + mul(n[0], v[0]) + mul(n[2], v[2]);
        if of(sub(c.point, from)) > 0.0 {
            continue;
        }
        if c.time < 0.0 {
            inside = Some(c);
        } else if of(c.way) <= Wide::from(-0.005f32) {
            inside = Some(c);
            break;
        }
    }
    inside.map(|c| Obstacle { time: c.time, normal: c.normal, point: c.point, rest: c.rest })
}
