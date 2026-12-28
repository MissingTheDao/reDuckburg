//! Procedures by which scripts tell a camera what they want.

use super::*;
use crate::camera::{flag, waits, Camera, Settings};

/// A wish that the level set up at the start is asked for with this.
const AS_AT_START: i32 = -1;

type Number = fn(&mut Settings) -> &mut f32;
type Bits = fn(&mut Settings) -> &mut u16;

impl Camera {
    /// Changes the wish, or only what holds in this step.
    fn wish(&mut self, for_this_step: bool, change: impl Fn(&mut Settings)) {
        if for_this_step {
            change(self.now_mut());
        } else {
            [&mut self.wanted, &mut self.saved, &mut self.now].into_iter().for_each(|s| change(s));
        }
    }
}

impl Machine<'_> {
    /// 445: the camera decides where it goes.
    pub(super) fn think_as_camera(&mut self, at: usize) -> Result<usize> {
        let node = self.world.scene_node_of(self.me).ok_or(ScriptError::MissingPart("scene node"))?;
        self.world.think_as_camera(node)?;
        Ok(at)
    }

    pub(super) fn about_camera(&mut self, id: u32, at: usize) -> Result<usize> {
        let target = self.take_target();
        let (first, at) = self.bits_of(at)?;
        // 492 has a number of a habit here, all others whether it is for this step only.
        let for_this_step = first == 1;
        match id {
            // The script says what the camera looks at, or where it is; or no longer does.
            496 | 497 => {
                let (on, at) = self.bits_of(at)?;
                let (v, next) = self.vector(at)?;
                let camera = self.camera_of(target)?;
                if on == 1 {
                    *(if id == 496 { &mut camera.look_at } else { &mut camera.place }) = v;
                }
                let bits = if id == 496 { waits::LOOK_GIVEN } else { waits::PLACE_GIVEN };
                camera.wish(for_this_step, |s| s.waits = with(s.waits, bits, on != 0));
                Ok(next)
            }
            477 | 481 | 483..=488 | 490 | 491 => {
                let (on, next) = self.integer(at)?;
                let (bits, of): (u16, Bits) = match id {
                    477 => (waits::ONLY_GOAL, |s| &mut s.waits),
                    481 => (waits::OWN_SPEEDS, |s| &mut s.waits),
                    490 => (0x40, |s| &mut s.behaviour),
                    491 => (0x100, |s| &mut s.behaviour),
                    _ => (1 << (id - 483), |s| &mut s.behaviour),
                };
                let camera = self.camera_of(target)?;
                let on = if on == AS_AT_START { *of(&mut camera.initial) & bits != 0 } else { on != 0 };
                camera.wish(for_this_step, |s| *of(s) = with(*of(s), bits, on));
                Ok(next)
            }
            456..=458 | 460..=462 | 465 => {
                let (how, at) = self.integer(at)?;
                let (value, next) = self.eval(at)?;
                let Value::Real(value) = value else { return Err(ScriptError::WrongType(value)) };
                let of: Number = match id {
                    456 => |s| &mut s.speed,
                    457 => |s| &mut s.speed_up,
                    458 => |s| &mut s.slow_down,
                    460 => |s| &mut s.turn_speed_up,
                    461 => |s| &mut s.turn_slow_down,
                    462 => |s| &mut s.target_speed,
                    _ => |s| &mut s.focal_length,
                };
                let camera = self.camera_of(target)?;
                let old = if for_this_step || camera.flags & flag::FOR_THIS_STEP != 0 { of(camera.now_mut()) } else { of(&mut camera.wanted) };
                let new = match how {
                    AS_AT_START => *of(&mut camera.initial),
                    0 => *old + value,
                    1 => value,
                    _ => 0.0,
                };
                camera.wish(for_this_step, |s| *of(s) = new);
                Ok(next)
            }
            // By how much what it looks at is shifted.
            446 => {
                let (how, at) = self.integer(at)?;
                let (v, next) = self.vector(at)?;
                let camera = self.camera_of(target)?;
                let is_changed = for_this_step || camera.flags & flag::FOR_THIS_STEP != 0;
                let old = if is_changed { camera.now_mut().target_shift } else { camera.wanted.target_shift };
                let new = match how {
                    AS_AT_START => camera.initial.target_shift,
                    0 => std::array::from_fn(|i| old[i] + v[i]),
                    1 => v,
                    _ => [0.0; 3],
                };
                camera.wish(for_this_step, |s| s.target_shift = new);
                Ok(next)
            }
            // Whom it follows.
            468 => {
                let (how, at) = self.integer(at)?;
                let (actor, next) = self.owner(at)?;
                let node = self.world.scene_node_of(actor);
                let before = self.world.camera_target;
                let camera = self.camera_of(target)?;
                let new = match how {
                    AS_AT_START => camera.initial.target,
                    0 => None,
                    _ => node,
                };
                camera.wish(for_this_step, |s| s.target = new);
                if before.is_some() && before != new {
                    camera.forget_target();
                }
                Ok(next)
            }
            // The camera's habits. Levels only change one of them, once.
            492 => {
                const HABITS: u32 = 39;
                const ONLY_IN_THIS_STEP: u16 = 2;
                if first != HABITS {
                    return Err(ScriptError::Unknown(Op::Procedure(id)));
                }
                let (value, next) = self.real(at)?;
                let bits = truncated(value) as u16;
                if bits & ONLY_IN_THIS_STEP != 0 {
                    self.camera_of(target)?.flags &= !flag::FOR_THIS_STEP;
                    self.world.camera_habits &= !bits;
                } else {
                    self.world.camera_habits |= bits;
                }
                Ok(next)
            }
            _ => Err(ScriptError::Unknown(Op::Procedure(id))),
        }
    }

    fn camera_of(&mut self, actor: Id<Actor>) -> Result<&mut Camera> {
        self.world.actors[actor.index()].camera.as_deref_mut().ok_or(ScriptError::MissingPart("camera"))
    }
}

fn with(old: u16, bits: u16, on: bool) -> u16 {
    if on { old | bits } else { old & !bits }
}
