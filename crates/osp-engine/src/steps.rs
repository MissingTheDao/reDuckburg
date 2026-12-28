//! A step of the whole level: who is stepped, in which order, and what an actor's step is.

use crate::again::Beginning;
use crate::camera;
use crate::dynamics::step::Search;
use crate::dynamics::does;
use crate::figure::{SoundRequest, State};
use crate::parts::Occasion;
use crate::scene::{End, SceneNode};
use crate::sectors::Crossing;
use crate::sound::Source;
use crate::transform::Transform;
use crate::world::{custom, Content, Standard, World};
use osp_image::Id;

/// The two scripts of an actor. They run one after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// What it answers at once. If it answers anything, the other one waits.
    Reflexes,
    Intelligence,
}

/// The parts of [`World::turn`], in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// What sounds follows its actor.
    Sounds,
    /// Everybody is stepped, scripts included.
    Level,
    Places,
    Effects,
    /// The view, who is seen, and the devices.
    View,
}

/// What a step needs from the rest of the game.
pub trait Game: Search {
    /// Runs a script of an actor. True if it wants no other in this step.
    fn run_script(&mut self, world: &mut World, node: Id<SceneNode>, script: Script) -> bool;
    /// Sets the variables of an actor's scripts up.
    fn start_brain(&mut self, world: &mut World, node: Id<SceneNode>, occasion: Occasion);
    /// A part of the turn is done: for whoever measures how long each takes.
    fn part_is_done(&mut self, _part: Part) {}
    /// Carries out what sounds were asked for, where the original does it: chance is drawn there.
    fn ask_sounds(&mut self, world: &mut World) {
        world.ask_sounds();
    }
}

/// Who plays, and how far the game is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Play {
    /// Counts the steps.
    pub steps: u32,
    pub hero: Option<Id<SceneNode>>,
    /// Comes in place of the hero with the next step.
    pub next_hero: Option<Id<SceneNode>>,
    /// Whose way through the sectors is heard.
    pub listener: Option<Id<SceneNode>>,
    /// Only actors that never stop are stepped.
    pub is_paused: bool,
    /// No level is played: it is just being loaded, or a menu is there instead.
    pub is_away: bool,
    /// Cameras that say so do not follow the sectors.
    pub lets_cameras_stay: bool,
    /// The number of the actor's script run, low byte. Scripts choose their random numbers by it.
    pub script_number: u8,
    /// After this step and its picture the level begins again: see [`World::begin_again_if_asked`].
    pub begins_again: bool,
    /// Where, if not where it always begins.
    pub beginning: Option<Beginning>,
    /// The hero's sector before the current one.
    pub last_sector: Option<Id<SceneNode>>,
}

impl World {
    /// Stops the game's clock, or lets it go on from where it stopped. How long the pause was, the host leaves out.
    pub fn pause(&mut self, stops: bool) {
        if stops {
            self.clock.noted = self.clock.now;
        } else if self.play.is_paused {
            self.clock.now = self.clock.noted;
        }
        self.play.is_paused = stops;
    }

    /// One step of the level: everything that lives, then the cameras. `origin` is the place of the scene's root. The clock goes on between two steps, see [`Clock::advance`].
    ///
    /// The faces that change are not here.
    ///
    /// [`Clock::advance`]: crate::world::Clock::advance
    pub fn step_level(&mut self, origin: Id<Transform>, game: &mut impl Game) {
        self.begin_scene_update();
        if let Some(hero) = self.play.next_hero.take() {
            self.play.hero = Some(hero);
        }
        if !self.play.is_paused {
            self.follow_hero();
        }
        self.clear_made_actors(game);
        let loose = self.loose.expect("a root for loose things");
        self.step_carriers(loose, origin, game);
        self.step_tree(loose, origin, game);
        self.step_cameras(origin, game);
    }

    fn is_camera(&self, node: Id<SceneNode>) -> bool {
        matches!(self.nodes[node.index()].content, Content::Actor(a) if self.actors[a.index()].camera.is_some())
    }

    fn is_actor(&self, node: Id<SceneNode>) -> bool {
        matches!(self.nodes[node.index()].content, Content::Actor(_))
    }

    fn standard_mut(&mut self, node: Id<SceneNode>) -> &mut Standard {
        self.actor_mut(node).standard.as_mut().expect("a standard part")
    }

    fn is_far(&self, node: Id<SceneNode>) -> bool {
        self.standard(node).flags & Standard::FAR != 0
    }

    /// Notes whether the hero is too far away for the actor to do everything.
    fn note_distance(&mut self, node: Id<SceneNode>) {
        let hero = self.play.hero.expect("a hero");
        let at = |n: Id<SceneNode>| {
            self.transforms[self.nodes[n.index()].to_world.expect("a transform").index()].position
        };
        let (here, there) = (at(node), at(hero));
        let distance: f64 = (0..3).map(|i| f64::from((here[i] - there[i]).abs())).sum();
        let standard = self.standard_mut(node);
        let is_far = if node == hero {
            false
        } else if standard.custom & custom::RESTS_WHEN_FAR != 0 {
            f64::from(standard.far_from) <= distance
        } else {
            return;
        };
        standard.flags = standard.flags & !Standard::FAR | if is_far { Standard::FAR } else { 0 };
    }

    /// The script and the body.
    fn step_parts(&mut self, node: Id<SceneNode>, game: &mut impl Game) {
        let does = |world: &Self, never: u32, not_when_far: u32| {
            let custom = world.standard(node).custom;
            custom & never == 0 && !(custom & not_when_far != 0 && world.is_far(node))
        };
        const STILL: u32 = custom::UNSEEN | custom::STILL_UNSEEN;
        if self.standard(node).custom & STILL == STILL {
            return;
        }
        if does(self, custom::NO_SCRIPT, custom::NO_SCRIPT_WHEN_FAR) {
            self.step_scripts(node, game);
        }
        if self.actor_mut(node).standard.is_some() && does(self, custom::NO_BODY, custom::NO_BODY_WHEN_FAR) {
            self.step_mechanics(node, game);
        }
    }

    fn step_scripts(&mut self, node: Id<SceneNode>, game: &mut impl Game) {
        if let Some(figure) = &mut self.actor_mut(node).figure {
            figure.script_count = figure.script_count.wrapping_add(1);
            if i32::from(figure.script_every) <= i32::from(figure.script_count) {
                figure.script_count = 0;
            }
            if figure.script_count != 0 {
                return;
            }
        }
        let thinks = |world: &mut Self| world.actor_mut(node).brain.as_ref().is_some_and(|b| b.mind.is_some());
        if !thinks(self) {
            return;
        }
        let number = self.actor_mut(node).figure.as_mut().map_or(0, |f| {
            f.step_number = f.step_number.wrapping_add(1);
            f.step_number as u8
        });
        self.play.script_number = number;
        if !game.run_script(self, node, Script::Reflexes) && thinks(self) {
            game.run_script(self, node, Script::Intelligence);
        }
    }

    /// Moves the body or the camera, in the way that the figure's state asks for.
    fn step_mechanics(&mut self, node: Id<SceneNode>, game: &mut impl Game) {
        let actor = self.actor_id(node);
        let actor = &mut self.actors[actor.index()];
        let Some(body) = actor.mechanics.as_mut().and_then(|m| m.body.as_mut()) else { return };
        let state = actor.figure.as_ref().and_then(|f| f.state);
        let kind = state.and_then(|s| self.figures.state(s).kind);
        let Some(kind) = kind else { return };
        if body.basic.kind != Some(kind) {
            body.set_kind(kind, &self.dynamics.kinds[kind.index()]);
        }
        let seconds = self.clock.step as f32 * 0.001;
        let class = self.dynamics.kinds[kind.index()].class;
        if class == 0 {
            let mut shot = *self.actor_mut(node).mechanics.as_ref().expect("mechanics").shot;
            self.step_camera(node, &mut shot, seconds, game);
            *self.actor_mut(node).mechanics.as_mut().expect("mechanics").shot = shot;
        } else {
            self.step_body(node, seconds, game);
        }
        let mechanics = self.actor_mut(node).mechanics.as_mut().expect("mechanics");
        mechanics.last_class = class;
        if let Some(report) = mechanics.body.as_mut().and_then(|b| b.report.as_mut()) {
            report.kinds_before = report.kinds;
        }
    }

    /// Everything an actor does in a step.
    fn step_actor(&mut self, node: Id<SceneNode>, game: &mut impl Game) {
        self.standard_mut(node).last_step = self.play.steps;
        if self.actor_mut(node).figure.is_some() {
            self.step_figure_of(node);
            self.step_parts(node, game);
            if self.actor_mut(node).standard.is_none() {
                return;
            }
        }
        // Cameras can be told to stay in their sector.
        if self.nodes[node.index()].flags & crate::scene::flag::ACTIVE != 0 {
            return;
        }
        if self.play.lets_cameras_stay
            && self.actor_mut(node).camera.as_ref().is_some_and(|c| c.now.behaviour & camera::STAYS_IN_SECTOR != 0)
        {
            return;
        }
        // A body that looks for contacts only now and then follows its sector then, too.
        let has_looked = self.body(node).is_none_or(|b| match &b.advanced {
            Some(advanced) if b.basic.does(does::COLLIDE) => advanced.steps_to_look == 0,
            _ => true,
        });
        if has_looked {
            if let Some(crossing) = self.follow_actor(node) {
                self.note_crossing(node, crossing, game);
            }
            self.note_place(node);
        }
    }

    /// For a copy of the world: takes the step with which an actor begins as soon as it is seen. Gives the state in which it is then, or `None` if it takes
    /// itself away. Many scripts only run when somebody looks, and decide only then: a star that Donald has already goes, a checkpoint shows that it was
    /// reached. One that sleeps or rests is woken for it.
    pub fn rehearse(&mut self, node: Id<SceneNode>, game: &mut impl Game) -> Option<Id<State>> {
        let standard = self.standard_mut(node);
        standard.custom &= !custom::UNSEEN;
        standard.flags = standard.flags & !Standard::FAR | Standard::AWAKE;
        self.step_actor(node, game);
        let actor = &self.actors[self.actor_id(node).index()];
        let is_there = actor.standard.as_ref().is_some_and(|s| s.flags & (Standard::SWITCHED_OFF | Standard::AWAKE) == Standard::AWAKE);
        actor.figure.as_ref().filter(|_| is_there)?.state
    }

    fn step_figure_of(&mut self, node: Id<SceneNode>) {
        let custom = self.standard(node).custom;
        let has = |bits: u32| custom & bits != 0;
        let figure = self.figure(node);
        let is_hidden = figure.state.and_then(|s| self.figures.clip(s)).is_none()
            || has(custom::SHOWS_CHILDREN_ONLY) && self.nodes[node.index()].child_count > 0
            || has(custom::UNSEEN) && has(custom::NO_LIMBS_UNSEEN | custom::STILL_UNSEEN)
            || has(custom::HIDDEN_WHEN_FAR) && self.is_far(node);
        if is_hidden && !has(custom::MOVES_WHEN_HIDDEN) {
            return;
        }
        let is_done = self.begin_figure_step(node) && !self.figure(node).must_place;
        if !is_done && !self.figure(node).is_over {
            self.step_figure(node, is_hidden, false);
        }
    }

    fn note_crossing(&mut self, node: Id<SceneNode>, crossing: Crossing, game: &mut impl Game) {
        if self.play.listener == Some(node) {
            let sounds: Vec<_> = self.crossing_sounds(crossing).collect();
            self.sounds.extend(sounds.into_iter().map(|sound| SoundRequest::Start { source: Source::MUSIC, sound }));
        }
        if self.play.hero == Some(node) {
            self.wake_new_sectors(crossing, game);
        }
    }

    /// What the hero had not near him before begins again, as far as it comes back.
    fn wake_new_sectors(&mut self, Crossing { from, to }: Crossing, game: &mut impl Game) {
        let before = from.map_or(vec![], |from| self.sector(from).awake.clone());
        let is_new = |sector: Id<SceneNode>| !before.contains(&sector);
        let mut new: Vec<_> = self.sector(to).awake.iter().copied().filter(|s| is_new(*s) && Some(*s) != from).collect();
        new.extend(Some(to).filter(|to| is_new(*to)));
        for sector in new {
            for node in self.sector(sector).actors.clone() {
                let standard = self.standard(node);
                let comes_back = if standard.flags & Standard::SWITCHED_OFF != 0 {
                    standard.comes_back <= 1
                } else {
                    standard.goes == 0
                };
                if comes_back && standard.flags & Standard::FROM_POOL == 0 {
                    self.start_actor(node, Occasion::Wake, game);
                }
            }
        }
    }

    fn may_step(&self, node: Id<SceneNode>) -> bool {
        !self.play.is_paused || self.standard(node).custom & custom::NEVER_STOPS != 0
    }

    /// Children in a list that can change while they are stepped: the next one is known before each step.
    fn step_children(&mut self, first: Option<Id<SceneNode>>, next: fn(&SceneNode) -> Option<Id<SceneNode>>, mut step: impl FnMut(&mut Self, Id<SceneNode>) -> bool) {
        let after = |world: &Self, node: Option<Id<SceneNode>>| node.and_then(|n| next(&world.nodes[n.index()]));
        let mut current = first;
        let mut following = after(self, current);
        while let Some(node) = current {
            if !step(self, node) {
                break;
            }
            current = following;
            following = after(self, following);
        }
    }

    /// Actors that carry others, before those: they are the first below `parent`.
    pub fn step_carriers(&mut self, parent: Id<SceneNode>, above: Id<Transform>, game: &mut impl Game) {
        self.update_node(parent, above);
        let own = self.nodes[parent.index()].to_world.expect("a transform");
        self.step_children(self.nodes[parent.index()].first_child, |n| n.next, |world, node| {
            let Some(standard) = world.is_actor(node).then(|| *world.standard(node)) else { return true };
            // While the game is paused the original asks for this flag alone.
            let may_step = !world.play.is_paused || standard.custom == custom::NEVER_STOPS;
            if standard.flags & Standard::AWAKE == 0 || !may_step {
                return true;
            }
            if standard.carries == 0 {
                return false;
            }
            if standard.last_step != world.play.steps {
                world.note_distance(node);
                world.update_node(node, own);
                world.step_actor(node, game);
            }
            true
        });
    }

    /// Everything below a node that is awake and was not stepped yet, except cameras.
    pub fn step_tree(&mut self, node: Id<SceneNode>, above: Id<Transform>, game: &mut impl Game) {
        let own = self.nodes[node.index()].to_world.expect("a transform");
        let SceneNode { first_child, last_child, .. } = self.nodes[node.index()];
        let step_below = |world: &mut Self, child: Id<SceneNode>| {
            if world.is_actor(child) && !world.is_camera(child) {
                world.step_tree(child, own, game);
            }
            true
        };
        if !self.is_actor(node) {
            self.update_node(node, above);
            self.step_children(first_child, |n| n.next, step_below);
            return;
        }
        let actor = self.actor_id(node);
        let Some(standard) = self.actors[actor.index()].standard.as_deref().copied() else { return };
        if standard.carries != 0 {
            self.update_node(node, above);
            if !self.is_camera(node) {
                self.step_children(last_child, |n| n.previous, step_below);
            }
            return;
        }
        if standard.flags & Standard::AWAKE == 0 || standard.last_step == self.play.steps {
            return;
        }
        self.update_node(node, above);
        if self.may_step(node) {
            self.note_distance(node);
            self.step_actor(node, game);
        }
        self.update_node(node, above);
        if self.play.hero == Some(node) {
            let first = self.nodes[node.index()].first_child;
            self.step_children(first, |n| n.next, |world, child| {
                if world.is_actor(child) && !world.is_camera(child) {
                    world.step_tree(child, own, game);
                }
                true
            });
        }
    }

    /// A camera, and what hangs at it. `is_new` places the cameras' children again in any case.
    pub fn step_camera_tree(&mut self, node: Id<SceneNode>, above: Id<Transform>, is_new: bool, game: &mut impl Game) {
        self.update_node(node, above);
        let own = self.nodes[node.index()].to_world.expect("a transform");
        let mut is_new_below = false;
        if self.is_actor(node) && self.may_step(node) {
            is_new_below = is_new;
            let standard = self.standard(node);
            if standard.flags & Standard::ACTIVE != 0 && standard.last_step != self.play.steps {
                self.note_distance(node);
                self.step_actor(node, game);
                is_new_below = true;
            }
            self.update_node(node, above);
        }
        let mut child = self.nodes[node.index()].first_child;
        while let Some(id) = child {
            self.step_camera_tree(id, own, is_new_below, game);
            child = self.nodes[id.index()].next;
        }
    }

    /// All cameras that are on or feed a view, in the order of the level.
    pub fn step_cameras(&mut self, above: Id<Transform>, game: &mut impl Game) {
        for node in &self.cameras.clone() {
            let camera = self.actor_mut(*node).camera.as_ref().expect("a camera");
            let settings = if camera.flags & camera::flag::FOR_THIS_STEP != 0 { &camera.now } else { &camera.wanted };
            let feeds_a_view = settings.view != 0;
            if settings.on != 0 || feeds_a_view {
                self.step_camera_tree(*node, above, feeds_a_view, game);
            }
        }
    }

    /// Puts to sleep what is loose, wakes what is near the hero's new sector, and cleans up after the sleepers.
    pub fn follow_hero(&mut self) {
        let hero = self.play.hero.expect("a hero");
        let sector = self.actor_mut(hero).whereabouts.as_ref().and_then(|w| w.sector);
        if sector == self.hero_sector {
            return;
        }
        let old = std::mem::replace(&mut self.hero_sector, sector);
        self.play.last_sector = old;
        self.put_to_sleep(old);
        self.wake_near(sector.expect("the hero's sector"), old.is_none());
        self.drop_limbs_of_sleepers();
    }

    fn put_to_sleep(&mut self, old: Option<Id<SceneNode>>) {
        let asleep = self.asleep.expect("a root for sleeping things");
        let first = self.nodes[self.loose.expect("a root for loose things").index()].first_child;
        self.step_children(first, |n| n.next, |world, node| {
            if world.is_actor(node) && !world.is_camera(node) {
                world.hang_at_end(node, asleep);
            }
            true
        });
        let Some(old) = old else { return };
        let now = self.play.steps as u8;
        for sector in [vec![old], self.sector(old).awake.clone()].concat() {
            self.sector_mut(sector).near_until = now;
        }
    }

    /// Carriers come first, so that they are stepped first.
    pub(crate) fn hang_at_end(&mut self, node: Id<SceneNode>, parent: Id<SceneNode>) {
        let end = if self.standard(node).carries == 0 { End::Last } else { End::First };
        self.hang_under(node, parent, end);
    }

    /// Wakes the actors in a sector and those near it. `is_first`: nothing was awake before.
    fn wake_near(&mut self, sector: Id<SceneNode>, is_first: bool) {
        // Only the low byte is kept: what was near exactly 256 steps ago counts as near until now.
        let now = self.play.steps as u8;
        let is_new = |world: &Self, sector: Id<SceneNode>| is_first || world.sector(sector).near_until != now;
        for near in [vec![sector], self.sector(sector).awake.clone()].concat() {
            let is_new = is_new(self, near);
            for node in self.sector(near).actors.clone() {
                self.wake(node, is_new);
            }
        }
        for node in self.companions.clone() {
            self.wake(node, is_first);
        }
        for node in self.pool.clone() {
            if self.actor_mut(node).standard.is_some() {
                let sector = self.actor_mut(node).whereabouts.as_ref().and_then(|w| w.sector);
                let is_new = is_first || sector.is_some_and(|s| is_new(self, s));
                self.wake(node, is_new);
            }
        }
        for i in 0..self.active.count {
            if let Some(node) = self.active.get(i) {
                self.wake(node, is_first);
            }
        }
    }

    fn wake(&mut self, node: Id<SceneNode>, is_new: bool) {
        let standard = self.standard(node);
        let is_off = standard.flags & Standard::SWITCHED_OFF != 0;
        let may_wake = standard.flags & Standard::ACTIVE != 0 && (!is_off || is_new && (standard.comes_back as i32) < 2);
        if !may_wake || self.nodes[node.index()].parent != self.asleep {
            return;
        }
        self.hang_at_end(node, self.loose.expect("a root for loose things"));
        let standard = self.standard_mut(node);
        standard.flags |= Standard::AWAKE;
        if is_new {
            standard.custom |= custom::UNSEEN;
        }
    }

    /// Those that were awake until now give up their limbs and sounds.
    fn drop_limbs_of_sleepers(&mut self) {
        let mut sleeper = self.nodes[self.asleep.expect("a root for sleeping things").index()].first_child;
        while let Some(node) = sleeper {
            if self.standard(node).flags & Standard::AWAKE != 0 {
                if self.standard(node).carries != 0 {
                    let mut child = self.nodes[node.index()].first_child;
                    while let Some(id) = child {
                        if self.is_actor(id) {
                            self.rest(id);
                        }
                        child = self.nodes[id.index()].next;
                    }
                }
                self.rest(node);
            }
            sleeper = self.nodes[node.index()].next;
        }
    }

    fn rest(&mut self, node: Id<SceneNode>) {
        self.drop_limbs(node);
        self.standard_mut(node).flags &= !Standard::AWAKE;
        self.sounds.push(SoundRequest::StopAll { node });
    }
}
