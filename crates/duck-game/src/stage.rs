//! A level that runs: it makes steps, and shows any moment between the last two of them.

use crate::display::Hanging;
use crate::early_jump::EarlyJump;
use crate::screen_page::{self, Sideways};
use osp_engine::draw::Sticks;
use crate::disk::PlayerSettings;
use crate::level_start::LevelStart;
use osp_engine::dynamics::contact::Contact;
use osp_engine::dynamics::step::Search;
use osp_engine::controls::Devices;
use osp_engine::effects::{Picture, Slide};
use osp_engine::figure::{SoundRequest, State};
use osp_engine::session::Moment;
use osp_engine::sound::{Slider, Source};
use osp_engine::math::{length_squared, Mat3, Vec3, Wide};
use osp_engine::parts::Occasion;
use osp_engine::random::Random;
use osp_engine::scene::SceneNode;
use duck_seam::{ScreenWish, StepInput};
use osp_engine::progress::Passage;
use osp_engine::sound::{Bank, Sounds};
use osp_engine::steps::{Game, Part, Script};
use osp_engine::transform::Transform;
use osp_engine::turn::Given;
use osp_engine::view::View;
use osp_engine::voice::{VoiceCommand, VoiceReport};
use osp_engine::world::{Content, World};
use osp_image::Id;
use std::collections::BTreeMap;
use std::fmt;
use std::time::Instant;

/// How long the parts of a step took, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Times {
    /// By [`Part`].
    pub parts: [f32; 5],
    /// The script that took longest, and the number of its actor.
    pub longest: f32,
    pub thinker: Option<u32>,
}

impl fmt::Display for Times {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [sounds, level, places, effects, view] = self.parts;
        write!(f, "sounds {sounds:.1}, level {level:.1}, places {places:.1}, effects {effects:.1}, view {view:.1}, ")?;
        write!(f, "longest script {:.1} of actor {:?}", self.longest, self.thinker)
    }
}

/// Lets the actors think. A script that asks for what is not known stops there and goes on in the next step.
#[derive(Default)]
struct Thinking {
    times: Times,
    /// When the last part was done.
    since: Option<Instant>,
    /// Why scripts stopped, and how often.
    stopped: BTreeMap<String, usize>,
    /// Reasons that are new since the last step.
    new: Vec<String>,
    /// How many things were asked for that are not known.
    unknown: usize,
}

impl Search for Thinking {
    fn contacts(&mut self, world: &World, node: Id<SceneNode>, from: &Transform, to: &Transform, _: usize) -> Vec<Contact> {
        world.find_contacts(node, from, to)
    }
}

impl Game for Thinking {
    fn run_script(&mut self, world: &mut World, node: Id<SceneNode>, part: Script) -> bool {
        let actor = world.actor_id(node);
        // Sounds draw from the same chance as particles: each begins where the original begins it, not all at the end.
        world.ask_sounds();
        let begin = Instant::now();
        let goes_on = world.think(actor, part);
        let took = begin.elapsed().as_secs_f32() * 1000.0;
        if took > self.times.longest {
            self.times.longest = took;
            self.times.thinker = world.actors[actor.index()].standard.as_ref().map(|s| s.number);
        }
        world.ask_sounds();
        self.new.extend(std::mem::take(&mut world.minds.newly_passed).into_iter().map(|what| format!("a script passed something over: {what}")));
        if world.minds.unknown.len() > self.unknown {
            self.unknown = world.minds.unknown.len();
            self.new.push(format!("something stood in for what is not known: {:?}", world.minds.unknown));
        }
        goes_on.unwrap_or_else(|why| {
            let why = format!("{why:?}");
            if !self.stopped.contains_key(&why) {
                // With the actor and what it was doing, so that the player's log leads to the place in the script.
                let number = world.actors[actor.index()].standard.as_ref().map(|s| s.number);
                let mind = world.actors[actor.index()].brain.as_ref().and_then(|b| b.mind.as_ref());
                let machine = mind.and_then(|m| if part == Script::Reflexes { m.reflexes.as_ref() } else { m.intelligence.as_ref() });
                let behaviour = machine.map(|m| m.behaviour);
                self.new.push(format!("a script stopped: {why}, actor {number:?}, {part:?}, {behaviour:?}"));
            }
            *self.stopped.entry(why).or_default() += 1;
            false
        })
    }

    fn start_brain(&mut self, world: &mut World, node: Id<SceneNode>, occasion: Occasion) {
        world.start_mind(node, occasion);
    }

    fn part_is_done(&mut self, part: Part) {
        let now = Instant::now();
        let since = self.since.replace(now).unwrap_or(now);
        self.times.parts[part as usize] = (now - since).as_secs_f32() * 1000.0;
    }
}

/// Of the picture that scripts think of; they count in parts of it.
const SIZE: [u32; 2] = [640, 480];

/// The same numbers in every run, for tools and tests.
pub fn steady_random() -> Random {
    Random::new((0..997).map(|i| i * 7919 % 30011).collect())
}

/// Where a picture is taken from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub place: Transform,
    /// Angle between the left and the right edge.
    pub opening: f32,
}

/// What a node was before a step.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Before {
    parent: Option<Id<SceneNode>>,
    content: Content,
    place: Option<Transform>,
}

/// A place that the last step changed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moved {
    /// Of [`World::transforms`].
    place: usize,
    from: Transform,
    to: Transform,
}

pub struct Stage {
    world: World,
    origin: Id<Transform>,
    before: Vec<Before>,
    moved: Vec<Moved>,
    thinking: Thinking,
    /// The event of the level's music.
    music: Option<u32>,
    hanging: Hanging,
    sideways: Sideways,
    early_jump: EarlyJump,
    /// Between the last two steps, which is shown: 0 to 1.
    moment: f32,
}

impl Stage {
    /// Begins a level for a player who brings nothing along. `period` is the length of one picture of the display in seconds.
    /// `bank` has what the level's events lead to; without them it is silent. `None` if the level has no scene or no hero.
    pub fn begin(start: LevelStart, bank: Bank, period: f32) -> Option<Self> {
        let passage = start.first_passage();
        Self::arrive(start, bank, period, passage, &StepInput::default())
    }

    /// The same for a player who comes from another level, with what [`Stage::leave`] gave there. `devices` is what is held now:
    /// what was held all the time while the level was read is no new press in it.
    pub fn arrive(mut start: LevelStart, bank: Bank, period: f32, passage: Passage, devices: &impl Devices) -> Option<Self> {
        let early_jump = EarlyJump::new(&mut start);
        let LevelStart { name, mut world, scene, hero, music, shared, .. } = start;
        let (_, origin) = scene?;
        let loose = world.loose?;
        world.play.hero = Some(hero?);
        world.hero_sector = None;
        world.clock.period = period;
        world.sound = Sounds::new(bank, passage.dice);
        let mut thinking = Thinking::default();
        world.minds.passes_over = true;
        // While a level begins, the actors that all levels share enter their sectors after the others.
        world.loading.shared = shared.into_iter().flatten().map(|node| world.actor_id(node)).collect();
        world.loading.mode = 4;
        world.start_tree(loose, origin, Occasion::LevelStart, &mut thinking);
        // What new actors are made from starts too, and that draws random numbers.
        for model in world.models.clone() {
            world.start_model(model, Occasion::LevelStart);
        }
        // What was reached starts everybody once more, so it comes before anything is seen, heard or pressed.
        world.arrive(passage, name.as_bytes(), origin, &mut thinking);
        world.loading.mode = 1;
        // The original looks at the devices twice before the first step.
        (0..2).for_each(|_| world.step_controls(devices));
        let mut stage = Self { world, origin, before: vec![], moved: vec![], thinking, moment: 1.0, hanging: Hanging::default(), sideways: Sideways::default(), early_jump, music: music.map(|event| event.0) };
        stage.begin_music();
        stage.world.view = stage.shot().map(|shot| View::new(&shot.place, shot.opening, SIZE));
        Some(stage)
    }

    /// The player leaves the level and takes along what outlives it. No step may follow.
    pub fn leave(&mut self) -> Passage {
        self.world.leave()
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// For tests that set by hand what a player would have to reach first.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// For games that are kept: the player's date and time, and whether the disk takes them.
    pub fn set_clock(&mut self, now: Moment, can_write: bool) {
        (self.world.session.clock, self.world.session.can_write) = (now, can_write);
    }

    /// Keeps a jump that comes a moment before Donald lands. Before a step, and before it is recorded, with what goes into it.
    pub fn hear_jump(&mut self, input: &mut StepInput) {
        self.early_jump.hear(&self.world, input);
    }

    pub fn early_jump(&self) -> &EarlyJump {
        &self.early_jump
    }

    /// The player's stick for the camera in the next step, from -1 for looking to the left to 1 for the right.
    pub fn turn_camera(&mut self, wish: f32) {
        self.world.players_turn.wish = wish;
    }

    /// The size of the picture that the player wants from now on, by its number among all sizes. From then on it counts as chosen.
    pub fn take_wanted_screen(&mut self) -> Option<usize> {
        let screen = &mut self.world.session.screen;
        if screen.ours {
            return None;
        }
        let size = screen.wanted.take().and_then(|n| *screen.offered.get(n)?)?;
        screen.current = size;
        Some(size)
    }

    /// What the player asks for on the page of the graphics, where its lines are ours. After every step, with what went into it.
    pub fn take_screen_wish(&mut self, input: &StepInput) -> Option<ScreenWish> {
        if !self.world.session.screen.ours {
            return None;
        }
        let taken = self.world.session.screen.wanted.take().and_then(screen_page::taken);
        let sideways = self.sideways.note(&self.world, input);
        taken.or(sideways)
    }

    /// What the player set, for the disk.
    pub fn player_settings(&self) -> PlayerSettings {
        PlayerSettings {
            volumes: [Slider::Effects, Slider::Music].map(|slider| self.world.sound.slider(slider)),
            stick: self.world.minds.steering.adjustment(),
        }
    }

    /// In which state some actors will be as soon as the game sees them, `None` for those that will not be there: see [`World::rehearse`]. A copy of the
    /// world takes the step, so nothing here changes.
    pub fn rehearse(&self, actors: &[Id<SceneNode>]) -> Vec<Option<Id<State>>> {
        let (mut then, mut thinking) = (self.world.clone(), Thinking::default());
        actors.iter().map(|actor| then.rehearse(*actor, &mut thinking)).collect()
    }

    /// How long a picture of the display lasts from now on, in seconds.
    pub fn note_picture_length(&mut self, period: f32) {
        self.world.clock.period = period;
    }

    /// How long the last step took.
    pub fn times(&self) -> Times {
        self.thinking.times
    }

    /// Why scripts stopped so far, or what they had to pass over, and how often.
    pub fn stopped(&self) -> BTreeMap<String, usize> {
        let passed = self.world.minds.passed.values().cloned();
        self.thinking.stopped.iter().map(|(why, n)| (why.clone(), *n)).chain(passed).collect()
    }

    /// What scripts did to the textures since this was asked last: the surfaces, by their number in the effects.
    pub fn take_slides(&mut self) -> Vec<(Id<Picture>, Slide)> {
        let slid = std::mem::take(&mut self.world.slid);
        slid.into_iter().map(|p| (p, self.world.effects.pictures[p.index()].slide)).collect()
    }

    /// What stopped a script for the first time since this was asked last.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.thinking.new)
    }

    /// One step. The next one is `milliseconds` later. `devices` is what the player holds: scripts answer to it in the next step.
    /// `voices` is what the mixer said since the last one; gives what it has to do now.
    pub fn step(&mut self, milliseconds: u32, devices: &impl Devices, voices: &VoiceReport) -> Vec<VoiceCommand> {
        self.finish_blend();
        // The picture of the last step still showed how the run before ended.
        if self.world.begin_again_if_asked(self.origin, &mut self.thinking) {
            self.begin_music();
        }
        self.before.clear();
        self.before.extend(self.world.nodes.iter().map(|n| Before {
            parent: n.parent,
            content: n.content,
            place: n.to_world.map(|t| self.world.transforms[t.index()]),
        }));
        (self.thinking.times, self.thinking.since) = (Times::default(), Some(Instant::now()));
        self.world.turn(self.origin, &mut self.thinking, Given { milliseconds, devices, voices, size: SIZE });
        self.note_moved();
        self.hanging.note(&self.world);
        self.world.sound.take_commands()
    }

    fn begin_music(&mut self) {
        self.world.sounds.extend(self.music.map(|sound| SoundRequest::Start { source: Source::MUSIC, sound }));
        self.world.ask_sounds();
    }

    fn note_moved(&mut self) {
        self.moved.clear();
        for (node, before) in self.world.nodes.iter().zip(&self.before) {
            let (Some(place), Some(from)) = (node.to_world, before.place) else { continue };
            // A limb that went to another actor or shows something else begins where it is.
            if (node.parent, node.content) != (before.parent, before.content) {
                continue;
            }
            let to = self.world.transforms[place.index()];
            if from != to && !is_jump(&from, &to) {
                self.moved.push(Moved { place: place.index(), from, to });
            }
        }
    }

    /// Moves everything to the moment `t` of the way from the step before the last (0) to the last (1), for drawing.
    pub fn show_moment(&mut self, t: f32) {
        self.moment = t;
        for m in &self.moved {
            self.world.transforms[m.place] = if t >= 1.0 { m.to } else { between(&m.from, &m.to, t) };
        }
    }

    /// The moment that is shown, see [`Self::show_moment`].
    pub fn moment(&self) -> f32 {
        self.moment
    }

    /// For a search that tries many ways from one moment: goes on from a copy of the world as it was between two steps.
    pub fn go_back_to(&mut self, then: &World) {
        self.world.clone_from(then);
        self.moved.clear();
        self.moment = 1.0;
    }

    fn finish_blend(&mut self) {
        self.show_moment(1.0);
    }

    /// How something on the display goes along with the edges of a wide picture at the moment that is shown.
    pub fn sticks(&self, node: Id<SceneNode>) -> Sticks {
        self.hanging.sticks(node, self.moment)
    }

    /// What the camera of the main view sees at the moment that is shown.
    pub fn shot(&self) -> Option<Shot> {
        self.world.shown_shot(self.moment).map(|(place, opening)| Shot { place, opening })
    }
}

/// Whether something was put elsewhere rather than moved.
fn is_jump(from: &Transform, to: &Transform) -> bool {
    /// In one step. Donald, cameras and actors that really move stay below 1.5 in ten levels; the shortest cut of a camera,
    /// when a level begins again, is 2.3.
    const FAR: Wide = 2.0;
    let way: Vec3 = std::array::from_fn(|i| to.position[i] - from.position[i]);
    // Whoever turns by more than a right angle at once was turned: half of the way would be flat.
    let is_turned = from.rotation.iter().zip(&to.rotation).any(|(a, b)| (0..3).map(|i| Wide::from(a[i] * b[i])).sum::<Wide>() < 0.0);
    length_squared(way) > FAR * FAR || is_turned
}

/// A place between two that lie one step apart.
fn between(from: &Transform, to: &Transform, t: f32) -> Transform {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let mix_vectors = |a: Vec3, b: Vec3| -> Vec3 { std::array::from_fn(|i| mix(a[i], b[i])) };
    // Axes turn: their length is mixed for itself, or they would get shorter on the way.
    let mix_axis = |a: Vec3, b: Vec3| {
        let [length_a, length_b] = [a, b].map(|v| length_squared(v).sqrt() as f32);
        let mixed = mix_vectors(a, b);
        let length = length_squared(mixed).sqrt() as f32;
        if length == 0.0 { b } else { mixed.map(|x| x * mix(length_a, length_b) / length) }
    };
    let mix_axes = |a: &Mat3, b: &Mat3| -> Mat3 { std::array::from_fn(|c| mix_axis(a[c], b[c])) };
    Transform {
        kind: from.kind.max(to.kind),
        position: mix_vectors(from.position, to.position),
        rotation: mix_axes(&from.rotation, &to.rotation),
        linear: mix_axes(&from.linear, &to.linear),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::world::Clock;

    #[test]
    fn cuts_are_told_from_movement() {
        let from = Transform::default();
        let with = |x: f32, turn: f32| {
            let mut to = from;
            to.set_position([x, 0.0, 0.0]);
            to.set_rotation_about_z(turn);
            to
        };
        assert!(![with(1.5, 0.0), with(0.1, 1.5)].iter().any(|to| is_jump(&from, to)));
        assert!([with(2.3, 0.0), with(0.1, 3.1)].iter().all(|to| is_jump(&from, to)));
    }

    #[test]
    fn half_way_of_a_turn_keeps_its_size() {
        let mut from = Transform::default();
        from.set_position([1.0, 0.0, 0.0]);
        let mut to = from;
        to.set_position([3.0, 0.0, 0.0]);
        to.set_rotation_about_z(0.6);
        let middle = between(&from, &to, 0.5);
        assert_eq!(middle.position, [2.0, 0.0, 0.0]);
        let (sin, cos) = 0.3f32.sin_cos();
        for (a, b) in middle.linear[0].iter().zip([cos, sin, 0.0]) {
            assert!((a - b).abs() < 1e-6, "{:?}", middle.linear);
        }
        assert!(!is_jump(&from, &to));
        to.position[2] = 5.0;
        assert!(is_jump(&from, &to));
    }

    /// Three nodes with their own places; what each was and is.
    fn stage() -> Stage {
        let mut world = World::empty(Clock::default(), Random::new(vec![0]));
        crate::figures::fill_limb_pool(&mut world);
        world.nodes.truncate(3);
        let before = world.nodes.iter().map(|n| Before { parent: n.parent, content: n.content, place: Some(Transform::default()) });
        let before = before.collect();
        Stage { world, origin: Id::new(0), before, moved: vec![], thinking: Thinking::default(), moment: 1.0, hanging: Hanging::default(), sideways: Sideways::default(), early_jump: EarlyJump::default(), music: None }
    }

    #[test]
    fn only_what_goes_on_is_blended() {
        let mut stage = stage();
        let place = |stage: &Stage, node: usize| stage.world.nodes[node].to_world.unwrap().index();
        for node in 0..3 {
            let at = place(&stage, node);
            stage.world.transforms[at].set_position([2.0, 0.0, 0.0]);
        }
        // This limb was given to another actor.
        stage.world.nodes[1].parent = Some(Id::new(2));
        stage.note_moved();
        let x = |stage: &Stage| [0, 1, 2].map(|n| stage.world.transforms[place(stage, n)].position[0]);
        stage.show_moment(0.25);
        assert_eq!(x(&stage), [0.5, 2.0, 0.5]);
        stage.show_moment(0.5);
        assert_eq!(x(&stage), [1.0, 2.0, 1.0]);
        stage.finish_blend();
        assert_eq!(x(&stage), [2.0; 3]);
    }
}
