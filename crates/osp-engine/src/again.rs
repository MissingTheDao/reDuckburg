//! How a level begins again, after the hero lost or because a script wants it.

use crate::effects::{Effects, Line, Trembling, Wave};
use crate::figure::SoundRequest;
use crate::parts::Occasion;
use crate::scene::{End, SceneNode};
use crate::sound::Kind;
use crate::steps::Game;
use crate::transform::Transform;
use crate::world::{Actor, Content, World};
use osp_image::Id;

/// What the level says of its actors, by their numbers in [`World::actors`]: noted when it starts, for when it begins again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// `look_every` and `flags` of the zones.
    pub zones: Vec<Option<[u8; 2]>>,
    pub sound_ranges: Vec<Option<[i32; 2]>>,
    /// Those that a new place switches off or on, in the order in which they started.
    pub alternating: Vec<Id<Actor>>,
}

/// Where the hero and the main camera begin, this once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beginning {
    /// Their usual places, to be put back after it.
    pub usual: [Option<Transform>; 2],
}

fn note<T: Clone>(list: &mut Vec<Option<T>>, at: usize, value: T) {
    if list.len() <= at {
        list.resize(at + 1, None);
    }
    list[at] = Some(value);
}

/// Bits of [`SceneNode::drawing`] that every part of a sector has when the level begins.
const SECTORS: u32 = 0xefff_ffff;
/// Bit of [`SceneNode::flags`]: is in the list of the active ones.
const ACTIVE: u32 = 1 << 5;

impl World {
    /// Notes what an actor's parts are like in the level.
    pub(crate) fn keep(&mut self, node: Id<SceneNode>) {
        let actor = self.actor_id(node).index();
        let parts = &self.actors[actor];
        if let Some(range) = parts.sound_range.as_deref() {
            note(&mut self.kept.sound_ranges, actor, *range);
        }
    }

    pub(crate) fn keep_zones(&mut self, actor: usize) {
        if let Some(zones) = self.actors[actor].zones.as_deref() {
            note(&mut self.kept.zones, actor, [zones.look_every, zones.flags]);
        }
    }

    /// Puts back what was noted: always the places and how far sounds reach, on request the zones too.
    fn restore_kept(&mut self, with_zones: bool) {
        for (actor, place) in self.first_places.iter().enumerate() {
            let node = self.actors[actor].standard.as_ref().and_then(|s| s.node);
            let own = node.and_then(|n| self.nodes[n.index()].to_parent);
            if let (Some(own), Some(place)) = (own, place) {
                self.transforms[own.index()] = *place;
            }
        }
        for (actor, range) in self.actors.iter_mut().zip(&self.kept.sound_ranges) {
            if let (Some(own), Some(range)) = (&mut actor.sound_range, range) {
                **own = *range;
            }
        }
        if with_zones {
            for (actor, kept) in self.actors.iter_mut().zip(&self.kept.zones) {
                if let (Some(zones), Some(kept)) = (&mut actor.zones, kept) {
                    [zones.look_every, zones.flags] = *kept;
                }
            }
        }
    }

    /// Asks for a new beginning after this step, on request with the hero and the camera somewhere else.
    pub fn ask_to_begin_again(&mut self, hero: Option<Id<SceneNode>>, camera: Option<Id<SceneNode>>) {
        let who = [self.play.hero, self.main_camera()];
        let mut usual = [None; 2];
        for ((actor, usual), at) in who.into_iter().zip(&mut usual).zip([hero, camera]) {
            let Some(actor) = actor else { continue };
            let actor = self.actor_id(actor).index();
            let Some(place) = self.first_places.get_mut(actor) else { continue };
            *usual = *place;
            if let Some(at) = at.and_then(|n| self.nodes[n.index()].to_world) {
                *place = Some(self.transforms[at.index()]);
            }
        }
        self.play.beginning = Some(Beginning { usual });
        self.end_after_step();
    }

    /// The level begins again after this step.
    pub fn end_after_step(&mut self) {
        self.sounds.push(SoundRequest::StopKind(Kind::Actor));
        (self.play.begins_again, self.play.is_away) = (true, true);
        // The original has one number for what comes after the step, so the last wish counts.
        self.session.departure = None;
    }

    /// The camera of the main view.
    pub fn main_camera(&self) -> Option<Id<SceneNode>> {
        self.cameras.iter().copied().find(|c| self.actors[self.actor_id(*c).index()].ears.is_some())
    }

    /// Ends what runs: everybody stands on his own again, and what was made is taken back.
    pub fn end_run(&mut self) {
        let hero = self.play.hero.expect("a hero");
        let loose = self.loose.expect("a root for loose things");
        for child in self.actors_below(hero) {
            self.attach(child, loose, self.end_of_row(child));
        }
        for root in [loose, self.asleep.expect("a root for sleeping things")] {
            self.unload(root);
        }
        let sector = self.actor_mut(hero).whereabouts.as_ref().expect("the hero's whereabouts").sector;
        for node in self.pool.clone() {
            if self.nodes[node.index()].flags & ACTIVE != 0 {
                self.deactivate(node);
                self.actor_mut(node).whereabouts.as_mut().expect("whereabouts").sector = sector;
                self.enter_sector(node, sector.expect("the hero's sector"));
            }
            if let Some(standard) = &self.actors[self.actor_id(node).index()].standard {
                self.take_back(standard.number);
            }
        }
        self.effects.begin();
    }

    fn actors_below(&self, node: Id<SceneNode>) -> Vec<Id<SceneNode>> {
        self.children(node).filter(|c| matches!(self.nodes[c.index()].content, Content::Actor(_))).collect()
    }

    /// Those that carry others stand first in their row.
    fn end_of_row(&self, node: Id<SceneNode>) -> End {
        if self.standard(node).carries == 0 { End::Last } else { End::First }
    }

    /// Takes off what stands on the carriers of a row.
    fn unload(&mut self, root: Id<SceneNode>) {
        let carriers = self.actors_below(root).into_iter().take_while(|n| self.standard(*n).carries != 0);
        for carrier in carriers.collect::<Vec<_>>() {
            for load in self.actors_below(carrier) {
                self.attach(load, root, End::Last);
            }
        }
    }

    /// Begins the level again, after [`Self::end_run`]. `origin` is the place of the scene's root. A hero with energy left only
    /// goes back to his place, and the others are as if they woke; otherwise everything is new. The level's music begins
    /// anew too; that is for the caller.
    pub fn begin_again(&mut self, origin: Id<Transform>, game: &mut impl Game) {
        let hero = self.play.hero.expect("a hero");
        (self.play.begins_again, self.play.is_away) = (false, false);
        self.play.is_paused = false;
        self.play.lets_cameras_stay = false;
        self.begin_clock();
        let sectors = self.sector_root.expect("a root for the sectors");
        self.show_sectors(sectors);
        let occasion = if self.standard(hero).energy[0] == 0 {
            self.sounds.push(SoundRequest::StopKind(Kind::Actor));
            self.deactivate_all();
            self.play.beginning = None;
            self.end_run();
            self.restore_kept(true);
            Occasion::Restart
        } else {
            self.restore_kept(false);
            Occasion::Wake
        };
        self.transforms[origin.index()] = Transform::default();
        for root in [self.loose, self.asleep] {
            self.start_tree(root.expect("a root"), origin, occasion, game);
        }
        for model in self.models.clone() {
            self.start_model(model, occasion);
        }
        if occasion == Occasion::Restart {
            self.minds.loops.clear();
            self.begin_clock();
        }
        self.restart_controls();
        // The run that ended may have made things tremble.
        (self.effects.trembles, self.effects.wave) = (Trembling::Nothing, Wave::default());
        if let Some(Beginning { usual }) = self.play.beginning.take() {
            for (actor, usual) in [Some(hero), self.main_camera()].into_iter().zip(usual) {
                if let (Some(actor), Some(_)) = (actor, usual) {
                    let actor = self.actor_id(actor).index();
                    self.first_places[actor] = usual;
                }
            }
        }
        self.hero_sector = None;
        let loose = self.loose.expect("a root for loose things");
        self.attach(hero, loose, self.end_of_row(hero));
    }

    /// The first step of a level is number 1, at the time 0, and as long as one picture. Only after a step the clock goes on.
    ///
    /// The original also shows all sectors here and puts the hero at the end of his row. Both are so in the files of all
    /// levels already.
    pub(crate) fn begin_first_step(&mut self) {
        self.begin_clock();
        self.clock.step = self.clock.whole_pictures(0);
        (self.play.is_paused, self.play.lets_cameras_stay) = (false, false);
    }

    fn begin_clock(&mut self) {
        self.play.steps = 1;
        self.clock.now = 0;
        self.clock.cycles = Default::default();
    }

    fn show_sectors(&mut self, node: Id<SceneNode>) {
        self.nodes[node.index()].drawing |= SECTORS;
        for child in self.children(node).collect::<Vec<_>>() {
            self.show_sectors(child);
        }
    }
}

impl Effects {
    /// Nothing is on the screen. What the level has for effects stays.
    pub fn begin(&mut self) {
        self.particles.clear();
        self.crowd = 0;
        self.splash = None;
        (self.last_step, self.next_rings) = (0.0, 0.0);
        // Hidden, but like the original they keep place, size and pictures: a script may show them without setting those.
        for bar in &mut self.bars {
            (bar.percent, bar.opacity) = (0.0, 0);
        }
        self.panels.iter_mut().for_each(|panel| panel.opacity = 0);
        for line in &mut self.lines {
            *line = Line { place: line.place, height: line.height, ..Line::default() };
        }
    }
}
