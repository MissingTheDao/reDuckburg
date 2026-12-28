//! A jump that the player asked for a moment too early.
//!
//! Donald's scripts look at the jump only in the step in which it goes down. In the air it is his second jump. Once he has had that, or
//! cannot have it, the press is lost, even if he lands in the very same step. Here it is kept for a moment, and comes again when he has
//! landed.
//!
//! This works on what goes into a step, before that is recorded, like the lines of ours in the menu: the game sees a player who presses the
//! jump a little later. So a recorded play has the later press in it, needs nothing of this when it is played again, and the original can
//! make the same steps.

use crate::level_start::LevelStart;
use duck_seam::StepInput;
use osp_engine::ai::mind::{Behaviour, Mind};
use osp_engine::world::World;
use osp_image::Id;

/// From the press to the landing there may be so many steps, both counted: a little more than an eighth of a second. Chosen so that a
/// jump which comes late still feels like the one that was asked for.
pub const STEPS: u8 = 8;

/// The keys of the game's jump, and the button of a pad. The button is the "ok" of its menus, too, and the keys are nothing else.
const KEYS: [u8; 3] = [30, 45, 47];
const BUTTON: u8 = 2;

/// Where Donald's scripts have what is needed here: the behaviours of his intelligence by their number, and two of his variables.
mod donald {
    /// He has just touched the ground. Its first rule is the jump.
    pub const LANDS: u32 = 1;
    /// He rises, falls, and falls fast. The jump is in the first rule of each: the second one, if he has it.
    pub const IN_THE_AIR: [u32; 3] = [6, 7, 8];
    /// Whether he does what the player wants. Not in a scene, nor while something else has him.
    pub const LISTENS: usize = 0;
    /// Whether he still has his second jump.
    pub const HAS_SECOND_JUMP: usize = 11;
}

/// Donald's behaviours of one level.
#[derive(Clone, Debug, PartialEq)]
struct Donald {
    actor: usize,
    lands: Id<Behaviour>,
    in_the_air: [Id<Behaviour>; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// In the air, without another jump: his scripts pass over the press.
    Air,
    Ground,
    /// Everything else: also a throw by a spring, a rope, a scene, a menu, and the air while he has his second jump.
    Elsewhere,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Nothing,
    /// A press was lost, and is kept for so many steps more. It was held for `held` steps.
    Waits { left: u8, held: u8 },
    /// He has landed, and the game sees the press for at least so many steps more. `since` counts them from the first; `is_seen` ends when
    /// the player has let go.
    Comes { left: u8, since: u8, is_seen: bool },
    /// The game sees nothing of the jump in this step, so that the next press is a new one.
    Gap,
    /// Too late. What is still held is not a press.
    Late,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EarlyJump {
    /// `None` if the level has nobody whose scripts are known here: then nothing is ever kept.
    donald: Option<Donald>,
    state: State,
    /// The player held the jump in the last step.
    was_down: bool,
    /// They pressed it there. The scripts hear of it in the step that comes now.
    was_new: bool,
}

fn is_down(input: &StepInput) -> bool {
    KEYS.iter().any(|k| input.key(*k)) || input.pad.is_some_and(|pad| pad.is_down(BUTTON))
}

fn hide(input: &mut StepInput) {
    let mut jump = StepInput::default();
    KEYS.iter().for_each(|k| jump.press_key(*k));
    jump.pad = input.pad.map(|_| duck_seam::GamePad { buttons: 1 << (BUTTON - 1), ..Default::default() });
    input.leave_out(&jump);
}

fn mind(world: &World, actor: usize) -> Option<&Mind> {
    world.actors.get(actor)?.brain.as_ref()?.mind.as_deref()
}

impl Donald {
    fn find(start: &mut LevelStart) -> Option<Self> {
        /// Of a behaviour in the level's image.
        const SIZE: u32 = 0xc;
        let actor = start.world.actor_id(start.hero?).index();
        let model = start.link.addr(Some(mind(&start.world, actor)?.model)).ok()?;
        let word = |start: &LevelStart, at: u32| start.image.read(at).map(u32::from_le_bytes).ok();
        let list = word(start, model).filter(|list| *list != 0)?;
        let (first, count) = (word(start, list)?, word(start, list + 4)? & 0xff);
        let mut behaviour = |number: u32| {
            let id = start.link.id::<Behaviour>(first + SIZE * number).filter(|_| number < count)?;
            // One that no script leads to was not read.
            (id.index() < start.world.minds.behaviours.len()).then_some(id)
        };
        let [a, b, c] = donald::IN_THE_AIR.map(&mut behaviour);
        Some(Self { actor, lands: behaviour(donald::LANDS)?, in_the_air: [a?, b?, c?] })
    }

    fn at(&self, world: &World) -> At {
        let Some(mind) = mind(world, self.actor).filter(|_| !world.play.is_paused && !world.play.is_away) else { return At::Elsewhere };
        let is_set = |number: usize| {
            let value = mind.variables.get(number).and_then(|v| v.value(world).ok());
            value.is_some_and(|v| v.is_true())
        };
        let behaviour = mind.intelligence.as_ref().map(|i| i.behaviour);
        if !is_set(donald::LISTENS) {
            At::Elsewhere
        } else if behaviour == Some(self.lands) {
            At::Ground
        } else if self.in_the_air.map(Some).contains(&behaviour) && !is_set(donald::HAS_SECOND_JUMP) {
            At::Air
        } else {
            At::Elsewhere
        }
    }

    fn listens(&self, world: &World) -> bool {
        let is_open = !world.play.is_paused && !world.play.is_away;
        let listens = |m: &Mind| m.variables.get(donald::LISTENS).and_then(|v| v.value(world).ok()).is_some_and(|v| v.is_true());
        is_open && mind(world, self.actor).is_some_and(listens)
    }
}

impl EarlyJump {
    pub fn new(start: &mut LevelStart) -> Self {
        Self { donald: Donald::find(start), ..Self::default() }
    }

    /// Whether Donald's scripts are as they are known here.
    pub fn is_ready(&self) -> bool {
        self.donald.is_some()
    }

    /// Whether Donald has just landed, before the step that comes now.
    pub fn has_landed(&self, world: &World) -> bool {
        self.donald.as_ref().is_some_and(|d| d.at(world) == At::Ground)
    }

    /// Whether a press is kept now.
    pub fn waits(&self) -> bool {
        matches!(self.state, State::Waits { .. })
    }

    /// Whether a kept press has begun to come in the last step.
    pub fn comes(&self) -> bool {
        matches!(self.state, State::Comes { since: 1, .. })
    }

    /// Drops what is kept. For counting in a play that goes on as it was.
    pub fn forget(&mut self) {
        self.state = State::Nothing;
    }

    /// Before a step, with what the player does in it. The scripts hear of that one step later.
    pub fn hear(&mut self, world: &World, input: &mut StepInput) {
        let Some(donald) = &self.donald else { return };
        let (at, listens) = (donald.at(world), donald.listens(world));
        self.go_on(at, listens, input);
    }

    fn go_on(&mut self, at: At, listens: bool, input: &mut StepInput) {
        let is_down = is_down(input);
        let is_new = is_down && !self.was_down;
        let was_lost = std::mem::replace(&mut self.was_new, is_new) && at == At::Air;
        self.was_down = is_down;
        if was_lost && matches!(self.state, State::Nothing | State::Late) {
            self.state = State::Waits { left: STEPS, held: 1 };
        }
        // Whatever is still held was heard already. In the air it stays hidden until it is let go of: seen again, it would be a new press.
        let without = if is_down && !is_new { State::Late } else { State::Nothing };
        self.state = match (self.state, at) {
            (State::Nothing, _) => return,
            (State::Late, _) => without,
            (State::Waits { held, .. }, At::Ground) => State::Comes { left: held, since: 0, is_seen: true },
            // Another try. The game hears it as it is: he may land in this very step. If it is lost, too, it is kept like the first.
            (State::Waits { .. }, At::Air) if is_new => State::Nothing,
            (State::Waits { left: left @ 1.., held }, At::Air) => State::Waits { left: left - 1, held: held.saturating_add(is_down.into()) },
            (State::Waits { .. }, _) => without,
            (State::Comes { .. } | State::Gap, _) if !listens => without,
            // Whoever presses again so soon has not seen yet that he jumps: they want the same jump and not already the second one.
            (State::Comes { left, since: since @ ..STEPS, is_seen }, _) => State::Comes { left, since, is_seen: is_seen && (left > 0 || is_down) },
            (State::Comes { is_seen: true, .. }, _) if is_new => State::Gap,
            (State::Comes { left, since, is_seen: true }, _) if left > 0 || is_down => State::Comes { left, since, is_seen: true },
            (State::Comes { .. }, _) => without,
            (State::Gap, _) => State::Comes { left: 1, since: STEPS, is_seen: true },
        };
        if self.state == State::Nothing {
            return;
        }
        hide(input);
        if let State::Comes { left, since, is_seen } = &mut self.state {
            if *is_seen {
                // A key, whatever the player has in hand: it is never an "ok" for somebody who stands there.
                input.press_key(KEYS[0]);
            }
            (*left, *since) = (left.saturating_sub(1), since.saturating_add(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_seam::GamePad;
    use At::{Air, Elsewhere, Ground};

    fn key(is_down: bool) -> StepInput {
        let mut input = StepInput::default();
        // To the right, all the time.
        input.press_key(205);
        if is_down {
            input.press_key(47);
        }
        input
    }

    /// What the game sees of the jump in each step. `held` has a mark for each step in which the player holds it.
    fn seen(at: &[At], held: &str) -> String {
        let mut early = EarlyJump::default();
        let steps = at.iter().zip(held.chars());
        let seen = steps.map(|(at, held)| {
            let mut input = key(held == 'x');
            early.go_on(*at, *at != Elsewhere, &mut input);
            assert!(input.key(205), "nothing but the jump is touched");
            if is_down(&input) { 'x' } else { '.' }
        });
        seen.collect()
    }

    /// The air for so many steps, then the step of landing, then the ground, or what a jump there becomes.
    fn falls(steps: usize) -> Vec<At> {
        [vec![Air; steps], vec![Ground], vec![Ground; 12]].concat()
    }

    #[test]
    fn a_press_before_the_landing_comes_after_it() {
        assert_eq!(seen(&falls(6), "..xxx.........."), "..x...xxx......", "as long as it was");
        assert_eq!(seen(&falls(6), "..xxxxxxxxx...."), "..x...xxxxx....", "as long as it is held");
        assert_eq!(seen(&falls(6), "..x............"), "..x...x........");
        // The scripts hear of it in the step in which he lands, and in the one after it.
        assert_eq!(seen(&falls(4), "..x........."), "..x.x.......");
        assert_eq!(seen(&falls(3), "..x........."), "..x.........", "the game hears that one itself");
    }

    #[test]
    fn one_that_is_too_early_stays_lost() {
        let least = usize::from(STEPS);
        for before in 0..least + 6 {
            // It is pressed in the first step, and the scripts hear of it in the second.
            let held = format!("x{}", ".".repeat(before + 10));
            let is_kept = seen(&falls(before + 1), &held).matches('x').count() == 2;
            assert_eq!(is_kept, (1..=least).contains(&before), "{before}");
        }
        assert_eq!(seen(&falls(12), "xxxxxxxxxxxxxxxxx.x."), "x.................x.", "what is held all the time is no new press");
    }

    #[test]
    fn two_presses_around_a_landing_are_one_jump() {
        assert_eq!(seen(&falls(8), "x..xx............"), "x..x....xx.......", "the last one counts");
        // The second comes in the step in which he lands: the game hears it itself, and at once.
        assert_eq!(seen(&falls(4), ".x..x............"), ".x..x............");
        // Pressed again because nothing has happened yet: before the kept one is over, and after it.
        assert_eq!(seen(&falls(6), ".xxxxx..xx......."), ".x....xxxxx......");
        assert_eq!(seen(&falls(6), "...x....xx......."), "...x..x..........");
    }

    #[test]
    fn a_later_press_is_the_second_jump() {
        // Eight steps after the kept one it is heard, whether that is over or not.
        assert_eq!(seen(&falls(3), "..xxxxxxxxxxx.x."), "..xxxxxxxxxxx.x.", "nothing was kept");
        assert_eq!(seen(&falls(4), "..x.........x...."), "..x.x.......x....");
        assert_eq!(seen(&falls(4), "..x........x....."), "..x.x............");
    }

    #[test]
    fn nothing_comes_where_a_press_is_something_else() {
        // A spring, a rope or a scene takes him.
        let caught = [vec![Air; 4], vec![Elsewhere; 6]].concat();
        assert_eq!(seen(&caught, ".x........"), ".x........");
        // He goes on falling after it, and lands: that press was for something else.
        let caught = [vec![Air; 3], vec![Elsewhere; 2], vec![Air; 1], vec![Ground; 4]].concat();
        assert_eq!(seen(&caught, ".x........"), ".x........");
        // A scene begins as he lands.
        let scene = [vec![Air; 4], vec![Ground], vec![Elsewhere; 5]].concat();
        assert_eq!(seen(&scene, ".xxx......"), ".x..x.....");
        // With the second jump, on the ground and in a menu the game hears all as it is.
        for at in [Elsewhere, Ground] {
            assert_eq!(seen(&[at; 10], ".xx.x..xxx"), ".xx.x..xxx");
        }
    }

    #[test]
    fn a_pad_is_only_an_ok_when_it_is_pressed() {
        let pad = |buttons: u32| {
            let mut input = StepInput::default();
            input.pad = Some(GamePad { axes: [0, 20_000, 0], buttons });
            input
        };
        let mut early = EarlyJump::default();
        // The jump with another button.
        let steps = [(Air, 0b110), (Air, 0b110), (Ground, 0b110), (Ground, 0)].map(|(at, buttons)| {
            let mut input = pad(buttons);
            early.go_on(at, true, &mut input);
            input
        });
        let mut jump = pad(0b100);
        jump.press_key(KEYS[0]);
        let mut after = pad(0);
        after.press_key(KEYS[0]);
        assert_eq!(steps[..3], [pad(0b110), pad(0b100), jump]);
        // It had been held for two steps before.
        assert_eq!(steps[3], after);
    }

    #[test]
    fn a_level_without_donald_keeps_nothing() {
        let world = World::empty(Default::default(), crate::stage::steady_random());
        let mut early = EarlyJump::default();
        for held in [true, false, true, true] {
            let mut input = key(held);
            early.hear(&world, &mut input);
            assert_eq!(input, key(held));
        }
        assert!(!early.is_ready());
    }
}
