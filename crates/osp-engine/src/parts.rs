//! How the parts of an actor begin, begin again, and end.

use crate::dynamics::follow::Shot;
use crate::dynamics::response::Touched;
use crate::dynamics::{state, Advanced, Basic, Body, Complex, Report};
use crate::figure::Figure;
use crate::limbs::Limbs;
use crate::routes::Route;
use crate::scene::SceneNode;
use crate::steps::Game;
use crate::transform::Transform;
use crate::world::{Content, Actor, Mechanics, Standard, World};
use osp_image::{Id, Image, LayoutError, Link, OrigLayout};

/// Why an actor's parts are set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occasion {
    /// Before anything else.
    First,
    LevelStart,
    /// The level begins again, for example after the hero lost.
    Restart,
    /// The hero was put somewhere else.
    Moved,
    /// The actor's sector is awake again.
    Wake,
    /// Made from a model while the level runs.
    Spawned,
}

/// The sorts of bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Basic,
    Advanced,
    Complex,
}

/// A value whose original is all zeros.
fn zeros<T: OrigLayout>() -> T {
    const AT: u32 = 0x1000;
    let mut image = Image::new();
    let bytes = vec![0; T::SIZE as usize];
    let region = osp_image::Region { base: AT, kind: osp_image::RegionKind::Other, name: String::new(), bytes };
    let read = |image: &Image| -> Result<T, LayoutError> { T::from_image(image, AT, &mut Link::new()) };
    image.add_region(region).ok().and_then(|()| read(&image).ok()).expect("zeros are a value of this type")
}

impl Body {
    pub fn new(sort: Sort, has_report: bool, from_pool: bool) -> Self {
        let mut basic: Basic = zeros();
        basic.state = match sort {
            Sort::Basic => 1,
            Sort::Advanced => 1 | state::HAS_ADVANCED,
            Sort::Complex => 1 | state::HAS_ADVANCED | state::HAS_COMPLEX,
        };
        basic.state |= if has_report { state::HAS_REPORT } else { 0 } | if from_pool { state::FROM_POOL } else { 0 };
        Self {
            basic,
            report: has_report.then(zeros::<Report>),
            advanced: (sort != Sort::Basic).then(zeros::<Advanced>),
            complex: (sort == Sort::Complex).then(zeros::<Complex>),
        }
    }

    /// Forgets everything but its sort. It gets its place from the scene with the next step.
    pub fn reset(&mut self) {
        let s = self.basic.state;
        let sort = match (s & state::HAS_COMPLEX != 0, s & state::HAS_ADVANCED != 0) {
            (true, _) => Sort::Complex,
            (_, true) => Sort::Advanced,
            _ => Sort::Basic,
        };
        // Bit 3 of the state is kept too, although nothing sets it.
        let kept = s & 8;
        *self = Self::new(sort, s & state::HAS_REPORT != 0, s & state::FROM_POOL != 0);
        self.basic.state |= state::NEW | kept;
        self.basic.steps = 1;
        if let Some(advanced) = &mut self.advanced {
            advanced.stream_factor = 1.0;
        }
    }
}

impl Mechanics {
    pub fn new(from_pool: bool) -> Self {
        let body = Body::new(Sort::Basic, false, from_pool);
        Self { body: Some(Box::new(body)), shot: Box::new(zeros::<Shot>()), last_class: 0 }
    }

    /// Becomes like a model's, if the model has a body.
    pub fn copy_from(&mut self, model: &Self, from_pool: bool) {
        let Some(body) = &model.body else { return };
        *self = Self { body: Some(body.clone()), ..model.clone() };
        let state = &mut self.body.as_mut().expect("the copied body").basic.state;
        *state = *state & !state::FROM_POOL | if from_pool { state::FROM_POOL } else { 0 };
    }
}

impl Figure {
    /// As if it had never moved.
    fn reset(&mut self, now: u32) {
        self.must_place = true;
        (self.started, self.late, self.last_step) = (0, 0, 0);
        (self.shown_frame, self.is_placed) = (0, false);
        self.updated = 0;
        self.is_new = false;
        self.set_rate(now, 0);
        self.state = None;
        self.drawing = self.first_drawing;
        self.script_count = -1;
        self.shown_count = -1;
    }
}

impl Standard {
    pub const FROM_POOL: u8 = 0x10;
    /// Numbers of actors that were made while the level runs begin here.
    pub const FIRST_SPAWNED: u32 = 0x1_0000;
    /// Set while the actor takes part in the game.
    pub const ACTIVE: u8 = 0x02;
    /// Its script switched it off.
    pub const SWITCHED_OFF: u8 = 0x01;
    pub const REMEMBERED: u8 = 0x08;
    /// Near the hero.
    pub const AWAKE: u8 = 0x04;
    /// Is on the screen: always the opposite of [`custom::UNSEEN`], once it was near the camera.
    ///
    /// [`custom::UNSEEN`]: crate::world::custom::UNSEEN
    pub const SEEN: u8 = 0x20;
    /// The hero is far away; see [`Self::far_from`].
    pub const FAR: u8 = 0x80;

    /// Keeps what the level says, to begin again with it.
    pub fn remember(&mut self) {
        self.first_energy = [self.energy[0], self.energy[1]];
        self.first_custom = self.custom;
        self.first_flags = self.flags & 7;
    }
}

impl World {
    /// Sets a body up again. What was touched last is forgotten for all of them.
    pub fn start_mechanics(&mut self, actor: Id<Actor>, occasion: Occasion) {
        if occasion == Occasion::Spawned {
            return;
        }
        let mechanics = self.actors[actor.index()].mechanics.as_mut().expect("mechanics");
        if let Some(body) = &mut mechanics.body {
            body.reset();
        }
        *mechanics.shot = zeros();
        self.dynamics.touched = Touched::NOTHING;
    }

    /// Bodies of actors from the pool end with the level.
    pub fn end_mechanics(&mut self, actor: Id<Actor>, occasion: Occasion) {
        let mechanics = self.actors[actor.index()].mechanics.as_mut().expect("mechanics");
        let is_from_pool = mechanics.body.as_ref().is_some_and(|b| b.basic.is(state::FROM_POOL));
        if occasion == Occasion::LevelStart && is_from_pool {
            mechanics.body = None;
        }
    }

    /// Made from a model while the level runs, or such a model.
    pub fn is_spawnable(&self, actor: Id<Actor>) -> bool {
        let number = |a: Id<Actor>| self.actors[a.index()].standard.as_ref().map(|s| s.number);
        let own = number(actor).expect("a standard part");
        own as i32 >= Standard::FIRST_SPAWNED as i32 || self.models.iter().any(|m| number(*m) == Some(own))
    }

    /// Sets the standard part up.
    pub fn start_standard(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        use Occasion::*;
        /// How the actor comes back: 5 switches with every new place.
        const ALTERNATES: u32 = 5;
        let id = self.actor_id(node);
        let is_shared = self.loading.shared.contains(&id);
        let is_spawnable = self.is_spawnable(id);
        let standard = self.actors[id.index()].standard.as_mut().expect("a standard part");
        standard.last_step = 0;
        if matches!(occasion, Restart | Wake) || occasion == LevelStart && is_shared {
            standard.custom = standard.first_custom;
        }
        let mut comes_back = false;
        match occasion {
            First | LevelStart => {
                if occasion == LevelStart {
                    standard.flags |= Standard::ACTIVE;
                    if standard.comes_back == ALTERNATES && !self.kept.alternating.contains(&id) {
                        self.kept.alternating.push(id);
                    }
                }
                if standard.flags & Standard::REMEMBERED == 0 {
                    standard.remember();
                }
            }
            _ if is_spawnable => {}
            Restart => {
                standard.flags = standard.flags & !Standard::SWITCHED_OFF | Standard::ACTIVE;
                comes_back = true;
            }
            Moved => {
                if standard.comes_back == ALTERNATES {
                    if standard.flags & Standard::SWITCHED_OFF != 0 {
                        standard.flags &= !Standard::ACTIVE;
                    } else {
                        standard.flags |= Standard::ACTIVE;
                    }
                }
                comes_back = true;
            }
            Wake => {
                if standard.flags & Standard::SWITCHED_OFF == 0 || standard.flags & Standard::ACTIVE != 0 {
                    standard.flags = standard.flags & !Standard::SWITCHED_OFF | Standard::ACTIVE;
                    comes_back = true;
                }
            }
            Spawned => {
                standard.flags |= Standard::ACTIVE;
                comes_back = true;
            }
        }
        if comes_back {
            let place = self.actors[id.index()].figure.as_ref().and_then(|f| f.place).expect("a place of the figure");
            self.place_in_sector(node, self.transforms[place.index()].position);
        }
        let standard = self.actors[id.index()].standard.as_mut().expect("a standard part");
        let is_careful = standard.custom & crate::world::custom::CAREFUL != 0;
        if occasion == First || matches!(occasion, Restart | Wake) && !is_careful {
            standard.energy[0] = standard.first_energy[0];
        }
        if matches!(occasion, LevelStart | Restart) {
            standard.flags = standard.first_flags | standard.flags & 0xf8;
        }
    }

    pub fn end_standard(&mut self, actor: Id<Actor>, occasion: Occasion) {
        if occasion != Occasion::First {
            let standard = self.actors[actor.index()].standard.as_mut().expect("a standard part");
            standard.flags &= !Standard::ACTIVE;
        }
    }

    /// Sets an actor up: all its parts, one after the other.
    pub fn start_actor(&mut self, node: Id<SceneNode>, occasion: Occasion, game: &mut impl Game) {
        let actor = self.actor_id(node);
        let has = |world: &Self, part: fn(&Actor) -> bool| part(&world.actors[actor.index()]);
        if has(self, |a| a.figure.is_some()) {
            self.start_figure(node, occasion);
        }
        self.start_standard(node, occasion);
        if has(self, |a| a.mechanics.is_some()) {
            self.start_mechanics(actor, occasion);
        }
        if let Some(brain) = &mut self.actors[actor.index()].brain {
            brain.held_by_special = 0;
            game.start_brain(self, node, occasion);
        }
        if has(self, |a| a.camera.is_some()) {
            self.start_camera(node, occasion);
        }
        if has(self, |a| a.zones.is_some()) {
            self.start_zones(actor, occasion);
        }
        if has(self, |a| a.route.is_some()) {
            self.start_route(actor);
        }
        if has(self, |a| a.whereabouts.is_some()) {
            self.start_whereabouts(node, occasion);
        }
        if occasion == Occasion::LevelStart {
            let standard = self.actors[actor.index()].standard.as_mut().expect("a standard part");
            standard.flags |= Standard::REMEMBERED;
            self.keep(node);
        }
    }

    pub fn end_actor(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        let actor = self.actor_id(node);
        let has = |world: &Self, part: fn(&Actor) -> bool| part(&world.actors[actor.index()]);
        if has(self, |a| a.figure.is_some()) {
            self.end_figure(node, occasion);
        }
        self.end_standard(actor, occasion);
        if has(self, |a| a.mechanics.is_some()) {
            self.end_mechanics(actor, occasion);
        }
        if has(self, |a| a.route.is_some()) {
            self.start_route(actor);
        }
        if has(self, |a| a.whereabouts.is_some()) {
            self.end_whereabouts(node, occasion);
        }
    }

    /// Sets up a node's actor and everything below it, the lowest first. Actors that do not come back on this occasion end.
    pub fn start_tree(&mut self, node: Id<SceneNode>, above: Id<Transform>, occasion: Occasion, game: &mut impl Game) {
        use Occasion::*;
        self.update_node(node, above);
        self.invalidate(node);
        let own = self.nodes[node.index()].to_world.expect("a transform");
        let mut child = self.nodes[node.index()].first_child;
        while let Some(id) = child {
            self.start_tree(id, own, occasion, game);
            child = self.nodes[id.index()].next;
        }
        let Content::Actor(actor) = self.nodes[node.index()].content else { return };
        let standard = self.standard(node);
        let is_off = standard.flags & Standard::SWITCHED_OFF != 0;
        let how = standard.comes_back;
        let comes_back = match occasion {
            LevelStart | Moved => how <= 4 || how == 5 && !is_off,
            Wake | Spawned => matches!(how, 0..=2) || matches!(how, 3 | 5) && !is_off,
            _ => true,
        };
        if occasion == First {
            return;
        }
        if comes_back {
            // The fourth sort comes back as if the level began again.
            let occasion = if occasion == Moved && how == 4 { Restart } else { occasion };
            self.start_actor(node, occasion, game);
        } else {
            self.end_actor(node, occasion);
        }
        if matches!(occasion, LevelStart | Moved) {
            let family = self.figure(node).family.expect("a family");
            self.nodes[node.index()].bounds = self.figures.families[family.index()].bounds;
        }
        self.update_node(node, above);
        if self.actors[actor.index()].mechanics.is_some() {
            self.start_mechanics(actor, occasion);
        }
    }

    fn start_camera(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        if occasion == Occasion::First {
            return;
        }
        if occasion == Occasion::LevelStart {
            self.cameras.push(node);
        }
        let hero = self.play.hero;
        let camera = self.actor_mut(node).camera.as_mut().expect("a camera");
        camera.initial.target = hero;
        camera.reset();
        self.camera_target = None;
    }

    fn first_place(&mut self, node: Id<SceneNode>) -> &mut Option<Transform> {
        let actor = self.actor_id(node).index();
        if self.first_places.len() <= actor {
            self.first_places.resize(actor + 1, None);
        }
        &mut self.first_places[actor]
    }

    /// Puts a figure into its first state, and after the level's start its actor to where the level has it.
    pub fn start_figure(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        use Occasion::*;
        if occasion == LevelStart {
            let local = self.nodes[node.index()].to_parent.expect("a transform");
            *self.first_place(node) = Some(self.transforms[local.index()]);
        }
        if matches!(occasion, Moved | Wake) {
            let first_place = &self.first_place(node).expect("the level's place");
            let SceneNode { to_parent, to_world, parent, .. } = self.nodes[node.index()];
            self.transforms[to_parent.expect("a transform").index()] = *first_place;
            if let Some(parent) = parent {
                let parent = self.nodes[parent.index()].to_world.expect("a transform");
                self.transforms[to_world.expect("a transform").index()] =
                    self.transforms[parent.index()].then_after(first_place);
            }
        }
        self.nodes[node.index()].opacity = self.figure(node).first_opacity.into();
        if occasion == LevelStart {
            self.figure_mut(node).limbs = Limbs::default();
        }
        if !matches!(occasion, First | Spawned) {
            self.drop_limbs(node);
            let now = self.clock.now;
            self.figure_mut(node).reset(now);
        }
        if occasion != First {
            self.vary_figure(self.actor_id(node));
        }
        let first = self.figure(node).first_state.expect("a first state");
        self.set_state(node, first);
        self.nodes[node.index()].drawing = self.figure(node).drawing;
    }

    /// The figure has its own objects again, and its scripts do not all run at once with those of others.
    fn vary_figure(&mut self, actor: Id<Actor>) {
        let figure = self.actors[actor.index()].figure.as_mut().expect("a figure");
        if let Some(list) = figure.changing_objects {
            self.figures.object_lists[list.index()].restore();
        }
        figure.step_number = self.random.integer(0, 1, 0x11) as u16;
        figure.set_script_every(1);
    }

    /// Sets up an actor that others are made from. It is nowhere in the scene, but what its parts say goes to those.
    pub fn start_model(&mut self, model: Id<Actor>, occasion: Occasion) {
        let now = self.clock.now;
        let parts = &mut self.actors[model.index()];
        if let Some(figure) = &mut parts.figure {
            figure.limbs.used.clear();
            figure.reset(now);
            self.vary_figure(model);
        }
        let parts = &mut self.actors[model.index()];
        if let Some(standard) = &mut parts.standard {
            standard.last_step = 0;
            standard.custom = standard.first_custom;
            if standard.custom & crate::world::custom::CAREFUL == 0 {
                standard.energy[0] = standard.first_energy[0];
            }
            if occasion == Occasion::Restart {
                standard.flags = standard.first_flags | standard.flags & 0xf8;
            }
        }
        if parts.mechanics.is_some() {
            self.start_mechanics(model, occasion);
        }
        if let Some(brain) = &mut self.actors[model.index()].brain {
            brain.held_by_special = 0;
            self.start_mind_of(model, occasion);
        }
        if self.actors[model.index()].zones.is_some() {
            self.start_zones(model, occasion);
        }
        if self.actors[model.index()].route.is_some() {
            self.start_route(model);
        }
    }

    pub fn end_figure(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        if occasion == Occasion::LevelStart {
            self.drop_limbs(node);
        }
    }

    /// Finds the sector of an actor that was set up.
    pub fn start_whereabouts(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        use Occasion::*;
        if !self.may_change(node) {
            return;
        }
        if occasion == LevelStart {
            self.actor_mut(node).whereabouts.as_mut().expect("whereabouts").sector = None;
        }
        let position = match occasion {
            First => return,
            Spawned => {
                let sector = self.actor_mut(node).whereabouts.as_ref().and_then(|w| w.sector);
                self.enter_sector(node, sector.expect("a sector"));
                self.transforms[self.nodes[node.index()].to_world.expect("a transform").index()].position
            }
            _ => {
                // An actor that is set up hangs in the scene where nothing else moves it.
                let local = self.nodes[node.index()].to_parent.expect("a transform");
                let position = self.transforms[local.index()].position;
                self.place_in_sector(node, position);
                position
            }
        };
        self.actor_mut(node).whereabouts.as_mut().expect("whereabouts").position = position;
    }

    pub fn end_whereabouts(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        if occasion != Occasion::First {
            self.leave_sector(node);
        }
    }

    /// Scripts' wishes about the zones do not last.
    pub fn start_zones(&mut self, actor: Id<Actor>, occasion: Occasion) {
        if matches!(occasion, Occasion::First | Occasion::LevelStart | Occasion::Moved) {
            self.keep_zones(actor.index());
        }
        if occasion != Occasion::Spawned {
            self.actors[actor.index()].zones.as_mut().expect("zones").reset();
        }
    }

    /// Actors begin without a route, on every occasion; a copy of a model's too.
    pub fn start_route(&mut self, actor: Id<Actor>) {
        *self.actors[actor.index()].route.as_deref_mut().expect("a route part") = Route::default();
    }
}
