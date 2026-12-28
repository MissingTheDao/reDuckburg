//! Figures: how an actor looks. A family has states ("walks", "falls"), each with an animation; the figure goes from
//! state to state and steps through the pictures by the clock.

use crate::animation::Bank;
use crate::chain::Chain;
use crate::contacts::Bounds;
use crate::dynamics::Kind;
use crate::limbs::{Joint, Limbs};
use crate::math::*;
use crate::scene::SceneNode;
use crate::sound::Source;
use crate::transform::Transform;
use crate::world::{custom, World};
use crate::zones;
use osp_image::{orig_struct, Field, Id, Image, LayoutError, Link, OrigLayout};
use std::collections::BTreeMap;

/// What the figures of a level share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Figures {
    pub families: Vec<Family>,
    pub states: Vec<State>,
    pub clips: Vec<Clip>,
    pub object_lists: Vec<ObjectList>,
    pub scales: Vec<Scale>,
    /// The lists of the level's animations, in the order of the original's table, all of them read before anything else.
    pub joints: Vec<Joint>,
    pub bank: Bank,
}

orig_struct! {
    /// All states of one sort of actor.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Family: 0x38 {
        0x10 first_state: Option<Id<State>>,
        /// Around an actor.
        0x2c bounds: Option<Id<Bounds>>,
        0x30 channel_count: u32,
    }
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct State: 0x30 {
        /// The next one of the family.
        0x00 next: Option<Id<State>>,
        0x04 clip: Option<Id<Clip>>,
        0x08 ways: Chain<Way>,
        /// States this one never goes to.
        0x14 forbidden: Chain<Id<State>>,
        /// Comes when the animation is over: often this state itself.
        0x20 after: Option<Id<State>>,
        /// How the body moves in this state.
        0x24 kind: Option<Id<Kind>>,
        /// How often the animation is repeated before that.
        0x28 repeats: u8,
        /// Pictures per second.
        0x29 rate: i8,
        /// 1: goes only where a way leads.
        0x2a only_by_ways: u8,
        /// What sort of state it is, for the scripts: one bit each.
        0x2b sorts: u8,
    }
}

orig_struct! {
    /// How a state goes to another: often through a state in between.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Way: 9 {
        0x00 to: Id<State>,
        0x04 first: Id<State>,
        /// 1: the new animation begins as far along as the old one was.
        0x08 keeps_progress: u8,
    }
}

/// An animation as a state uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub frame_count: u16,
    /// The animation's origin in the figure.
    pub origin: Vec3,
    pub animation: u16,
    pub events: Vec<FrameEvent>,
}

/// Something that happens in a certain frame: nearly always a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameEvent {
    /// The sound's number, or for an effect 6 to 13.
    pub what: u32,
    pub kind: u8,
    /// How many times the frame passes before the event happens, at first and from then on. -1: never; at first it means
    /// that it happens when the state ends.
    pub first_wait: i8,
    pub wait: i8,
    pub frame: u16,
    pub channel: u16,
}

const NEVER: i8 = -1;

impl FrameEvent {
    /// In a level's file most events do not know yet what they are; the level's start tells them.
    pub const NOT_CONNECTED: Self =
        Self { what: 0, kind: u8::MAX, first_wait: NEVER, wait: NEVER, frame: u16::MAX, channel: 0 };
}

orig_struct! {
    /// How an actor looks, and how it moves its limbs.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Figure: 0x118 {
        /// Where it begins.
        0x00 first_state: Option<Id<State>>,
        0x04 state: Option<Id<State>>,
        /// Where it was asked to go; on the way there it can be in others.
        0x08 wanted: Option<Id<State>>,
        /// The list that scripts change, if there is one: in the levels always the same as `objects`.
        0x0c changing_objects: Option<Id<ObjectList>>,
        /// Shared by all actors of the family that do not have their own.
        0x10 objects: Option<Id<ObjectList>>,
        0x14 family: Option<Id<Family>>,
        0x70 place: Option<Id<Transform>>,
        0x74 frame: u16,
        0x76 repeats: u8,
        /// The event that comes next in the direction of the animation.
        0x77 next_event: u8,
        /// For every event of the animation how many times it still waits.
        0x78 waits: Waits,
        /// First of the joints by which the limbs hang now, and how many there are.
        0x7c joints: Option<Id<Joint>>,
        0x80 joint_count: u16,
        0x84 before: Option<Id<State>>,
        0x88 next: Option<Id<State>>,
        /// Where the next animation begins.
        0x8c start_frame: u16,
        /// Nothing comes after the animation.
        0x8e is_over: bool,
        0x8f at_end: bool,
        0x90 limbs: Limbs,
        /// The picture that the limbs show, and whether they have their places in it.
        0xb0 shown_clip: Option<Id<Clip>>,
        0xb4 shown_frame: u16,
        0xb6 is_placed: bool,
        /// When the animation's first frame was, as if it had always run at this rate.
        0xbc started: u32,
        /// How long ago the animation should have ended.
        0xc0 late: u32,
        0xc4 last_step: u32,
        /// The frame shown before this one.
        0xc8 last_frame: i16,
        0xca is_new: bool,
        /// The frame stays the same, but the parts still move.
        0xcb stays: bool,
        /// How many pictures the state is old, if somebody counts.
        0xde age: i16,
        /// Pictures per second.
        0xe0 rate: u8,
        /// It goes to `next` without waiting for the end.
        0xe1 is_switched: bool,
        /// See [`SceneNode::drawing`]: the level's own value and the actor's.
        0xe4 first_drawing: u32,
        0xe8 drawing: u32,
        /// The scene update it was last stepped in; 0 before the first.
        0xec updated: u32,
        /// Where the last effect was.
        0xf0 effect_position: Vec3,
        /// The limbs get their places again even if the picture is the same.
        0xfc must_place: bool,
        /// Effects that began in this step, one bit each.
        0xfd effects: u8,
        /// The script runs in every so many steps, and the count since it last did; -1 before the first.
        0xfe script_every: u8,
        0xff script_count: i8,
        /// Counts the steps from a random beginning, so that actors do not all do the same at once.
        0x100 step_number: u16,
        /// 0 to 255.
        0x102 first_opacity: u8,
        /// The same for the display of the figure.
        0x103 shown_every: u8,
        0x104 shown_count: i8,
    }
}

/// What the engine asks of the sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundRequest {
    Start { source: Source, sound: u32 },
    /// Everything that comes from a node.
    StopAll { node: Id<SceneNode> },
    /// All of a kind.
    StopKind(crate::sound::Kind),
}

/// Which part of a second a rate covers. Whole numbers that wrap, like the clock.
fn frames_in(milliseconds: u32, rate: u32) -> u32 {
    milliseconds.wrapping_mul(rate) / 1000
}

impl Figures {
    pub fn state(&self, id: Id<State>) -> &State {
        &self.states[id.index()]
    }

    pub fn clip(&self, state: Id<State>) -> Option<&Clip> {
        self.state(state).clip.map(|c| &self.clips[c.index()])
    }

    fn events(&self, state: Option<Id<State>>) -> &[FrameEvent] {
        state.and_then(|s| self.clip(s)).map_or(&[], |c| &c.events)
    }

    /// The state's place in the family's list.
    fn place_of(&self, family: Id<Family>, state: Id<State>) -> usize {
        let next = |s: &Id<State>| self.state(*s).next;
        std::iter::successors(self.families[family.index()].first_state, next).take_while(|s| *s != state).count()
    }

    /// How far the whole actor moves per second, on average of the frames after `last` up to now.
    fn average_speed(&self, figure: &Figure, last: i16) -> Option<Vec3> {
        let clip = self.clip(figure.state?)?;
        let shift = |frame: u16| {
            let frame = Some(frame).filter(|f| *f < clip.frame_count)?;
            self.bank.frame_shift(clip.animation, frame)
        };
        let mut sum = shift(figure.frame).unwrap_or_default();
        let mut count = 1;
        for frame in i32::from(last) + 1..figure.frame.into() {
            sum = add(sum, shift(frame as u16).unwrap_or_default());
            count += 1;
        }
        let share = sum.map(|x| (1.0 / Wide::from(count) * Wide::from(x)) as f32);
        Some(share.map(|x| mul(figure.rate.into(), x) as f32))
    }

    /// How far the whole actor turned in the frames after `last`.
    fn turn_since(&self, figure: &Figure, last: i16) -> Option<Mat3> {
        let clip = self.clip(figure.state?)?;
        (i32::from(last) + 1..=figure.frame.into())
            .map(|frame| frame as u16)
            .filter(|frame| *frame < clip.frame_count)
            .filter_map(|frame| self.bank.frame_rotation(clip.animation, frame))
            .fold(None, |sum, turn| Some(product(&sum.unwrap_or(IDENTITY), &turn)))
    }
}

impl State {
    pub fn way_to(&self, state: Id<State>) -> Option<&Way> {
        self.ways.iter().find(|w| w.to == state)
    }

    pub fn forbids(&self, state: Id<State>) -> bool {
        self.forbidden.contains(&state)
    }

    /// Without a way: whether it may go there directly.
    fn lets_go_to(&self, state: Id<State>) -> bool {
        !self.forbids(state) && self.only_by_ways != 1
    }
}

impl Figure {
    /// Changes the rate so that the animation goes on from where it is.
    pub fn set_rate(&mut self, now: u32, rate: u8) {
        if rate > 1 {
            let run = now.wrapping_sub(self.started).wrapping_mul(self.rate.into()) / u32::from(rate);
            self.started = now.wrapping_sub(run);
        }
        self.rate = rate;
    }

    /// Sets the rate in percent of the state's own. What would not move any more is left as it is.
    pub fn set_rate_in_percent(&mut self, figures: &Figures, now: u32, percent: i32) {
        let own = i32::from(figures.state(self.state.expect("a state")).rate);
        let rate = (own.wrapping_mul(percent) as u32 / 100) as u8;
        if rate > 1 {
            self.set_rate(now, rate);
        }
    }

    /// Whether a script's wish for a state would be granted.
    pub fn may_go_to(&self, figures: &Figures, state: Id<State>) -> bool {
        let from = figures.state(self.next.expect("a state"));
        self.wanted == Some(state) || from.way_to(state).is_some() || from.lets_go_to(state)
    }

    fn start_events(&mut self, figures: &Figures, frame: u16) {
        let events = figures.events(self.state);
        if events.is_empty() {
            self.waits = Waits::default();
            return;
        }
        let is_forward = figures.state(self.state.expect("a state")).rate > 0;
        self.next_event = match frame {
            0 if is_forward => 0,
            0 => events.len() as u8 - 1,
            // The original can be one behind the end here when it goes backward, and reads nonsense then.
            _ => {
                let next = events.iter().position(|e| frame <= e.frame).unwrap_or(events.len());
                next.min(events.len() - usize::from(!is_forward)) as u8
            }
        };
        self.waits = Waits(events.iter().map(|e| e.first_wait).collect());
    }

    /// Whether an event happens now that its frame has come; else it waits once less.
    fn meet(&mut self, i: usize, event: &FrameEvent) -> bool {
        let wait = &mut self.waits.0[i];
        let happens = *wait == 0;
        *wait = match *wait {
            0 => event.wait,
            NEVER => NEVER,
            n => n.wrapping_sub(1),
        };
        happens
    }

    /// Events of the frames up to now.
    fn meet_events(&mut self, figures: &Figures) -> Vec<FrameEvent> {
        let mut happened = vec![];
        let events = figures.events(self.state);
        let Some(state) = self.state.filter(|_| !events.is_empty()) else { return happened };
        let is_forward = figures.state(state).rate > 0;
        loop {
            let i = usize::from(self.next_event);
            let event = if is_forward {
                events.get(i).filter(|e| self.frame >= e.frame)
            } else {
                Some(i).filter(|i| *i != 0xff).map(|i| &events[i]).filter(|e| self.frame <= e.frame)
            };
            let Some(event) = event else { return happened };
            if self.meet(i, event) {
                happened.push(*event);
            }
            self.next_event = if is_forward { self.next_event + 1 } else { self.next_event.wrapping_sub(1) };
        }
    }

    /// The events that are left when the animation is through, and back to the first.
    fn finish_events(&mut self, figures: &Figures) -> Vec<FrameEvent> {
        let events = figures.events(self.state);
        let Some(state) = self.state.filter(|_| !events.is_empty()) else { return vec![] };
        let next = self.next_event as i8;
        let (left, first): (Vec<usize>, _) = if figures.state(state).rate > 0 {
            ((i32::from(next)..events.len() as i32).map(|i| i as usize).collect(), 0)
        } else {
            ((0..=i32::from(next)).rev().map(|i| i as usize).collect(), events.len() as u8 - 1)
        };
        self.next_event = first;
        left.into_iter().filter(|i| self.meet(*i, &events[*i])).map(|i| events[i]).collect()
    }

    /// Ends the events of a state. `next` is the state that follows, if its events shall be asked: what happens at the end
    /// of the old state happens only if the new one does not do the same at its end.
    pub(crate) fn stop_events(&mut self, figures: &Figures, next: Option<Id<State>>) -> Vec<FrameEvent> {
        if self.state.is_none() {
            return vec![];
        }
        self.next_event = 0;
        self.waits = Waits::default();
        let Some(next) = next else { return vec![] };
        let at_the_end = |e: &&FrameEvent| e.first_wait == NEVER;
        let (own, new) = (figures.events(self.state), figures.events(Some(next)));
        if new.is_empty() {
            return own.iter().filter(at_the_end).copied().collect();
        }
        // They come first in the list.
        let goes_on = |e: &&FrameEvent| new.iter().take_while(at_the_end).any(|n| n.what == e.what);
        own.iter().take_while(at_the_end).filter(|e| !goes_on(e)).copied().collect()
    }

    /// The frame that belongs to the time, at most the one behind the last.
    fn frame_by_clock(&mut self, now: u32, clip: &Clip) -> u16 {
        let last = u32::from(clip.frame_count);
        let frame = frames_in(now.wrapping_sub(self.started), self.rate.into());
        self.late = 0;
        if frame <= last {
            return frame as u16;
        }
        self.late = now.wrapping_sub(last * 1000 / u32::from(self.rate)).wrapping_sub(self.started);
        clip.frame_count
    }

    /// An animation of one frame that comes after itself.
    fn is_still(&self, figures: &Figures, clip: &Clip) -> bool {
        clip.frame_count == 1 && !self.is_new && figures.state(self.state.expect("a state")).after == self.state
    }

    fn note_end(&mut self, figures: &Figures, clip: &Clip) {
        let ends = self.repeats == 0 && self.frame == clip.frame_count;
        if ends && figures.state(self.state.expect("a state")).after.is_none() {
            self.is_over = true;
        }
    }

    /// Goes on with the clock after a frame was shown.
    fn end_step(&mut self, figures: &Figures, now: u32) {
        let Some(clip) = self.state.and_then(|s| figures.clip(s)) else { return };
        let before = self.frame;
        self.last_frame = before as i16;
        let was_at_end = self.at_end;
        let mut frame = self.frame_by_clock(now, clip);
        if was_at_end && frames_in(now.wrapping_sub(self.started), self.rate.into()) > clip.frame_count.into() {
            self.late = 0;
            self.started = now;
            frame = 0;
        }
        if before == frame && !self.is_new && frame != clip.frame_count {
            self.stays = true;
        }
        if self.is_still(figures, clip) {
            self.stays = true;
            self.frame = 0;
        } else {
            self.frame = frame;
        }
        self.at_end = frame == clip.frame_count;
        self.note_end(figures, clip);
        self.is_new = false;
        self.last_step = now;
    }
}

impl World {
    /// Exchanges two objects of an actor's list.
    pub fn swap_objects(&mut self, node: Id<SceneNode>, a: usize, b: usize) {
        if let Some(list) = self.figure(node).objects {
            self.figures.object_lists[list.index()].now.swap(a, b);
        }
    }

    pub(crate) fn figure(&self, node: Id<SceneNode>) -> &Figure {
        self.actors[self.actor_id(node).index()].figure.as_ref().expect("a figure")
    }

    pub(crate) fn figure_mut(&mut self, node: Id<SceneNode>) -> &mut Figure {
        self.actor_mut(node).figure.as_mut().expect("a figure")
    }

    /// Lets a figure do something with its events, and lets them happen.
    fn with_events(&mut self, node: Id<SceneNode>, f: impl FnOnce(&mut Figure, &Figures) -> Vec<FrameEvent>) {
        const SOUND: u8 = 0;
        const EFFECT: u8 = 3;
        const FIRST_EFFECT: u8 = 6;
        let actor = self.actor_id(node);
        let figure = self.actors[actor.index()].figure.as_mut().expect("a figure");
        for event in f(figure, &self.figures) {
            let effect = (event.what as u8).wrapping_sub(FIRST_EFFECT);
            match event.kind {
                SOUND => self.sounds.push(SoundRequest::Start { source: Source::actor(node), sound: event.what }),
                EFFECT if effect < 8 => self.begin_effect(node, effect, event.channel),
                _ => {}
            }
        }
    }

    /// Notes an effect at the place of a limb, for the script.
    fn begin_effect(&mut self, node: Id<SceneNode>, effect: u8, limb: u16) {
        let limb = self.figure(node).limbs.all.get(usize::from(limb)).and_then(|l| l.node);
        let Some(limb) = limb else { return };
        if self.standard(node).custom & custom::LEADS_CHILDREN == 0 {
            // The others' limbs have old places now.
            self.place_children(node);
        }
        let place = self.nodes[limb.index()].to_world.expect("a transform");
        let position = self.transforms[place.index()].position;
        let figure = self.figure_mut(node);
        figure.effects |= 1 << effect;
        figure.effect_position = position;
    }

    /// Chooses the zones that belong to the figure's state.
    pub fn choose_zones(&mut self, node: Id<SceneNode>) {
        let figure = self.figure(node);
        let place = self.figures.place_of(figure.family.expect("a family"), figure.state.expect("a state"));
        let actor = self.actor_id(node);
        if let Some(zones) = &mut self.actors[actor.index()].zones {
            for kind in zones::Kind::ALL {
                let choice = zones.choices(kind).and_then(|c| self.zone_choices[c.index()].get(place));
                zones.set_current(kind, choice.copied().flatten());
            }
        }
    }

    /// Lets the animation move the body, if the actor has one.
    pub fn move_body_by_figure(&mut self, node: Id<SceneNode>, last: i16) {
        let actor = self.actor_id(node);
        let actor = &mut self.actors[actor.index()];
        let Some(body) = actor.mechanics.as_mut().and_then(|m| m.body.as_mut()) else { return };
        let figure = actor.figure.as_ref().expect("a figure");
        if let Some(speed) = self.figures.average_speed(figure, last) {
            body.basic.animation_speed = speed;
        }
        if let Some(turn) = self.figures.turn_since(figure, last) {
            body.turn_by(&turn);
        }
    }

    /// First half of a step: catches up with the clock. False if the figure needs the other half.
    pub fn begin_figure_step(&mut self, node: Id<SceneNode>) -> bool {
        let (now, noted, update) = (self.clock.now, self.clock.noted, self.scene_update);
        let figure = self.figure_mut(node);
        let Some(state) = figure.state else { return true };
        let Some(clip) = self.figures.clip(state).cloned() else { return false };
        let figure = self.figure_mut(node);
        if figure.rate == 0 {
            return true;
        }
        figure.effects = 0;
        if figure.updated == 0 {
            figure.started = figure.started.wrapping_add(now.wrapping_sub(noted));
            figure.last_step = now;
        }
        figure.updated = update;
        if figure.age != -1 {
            figure.age = figure.age.wrapping_add(1);
        }
        if !figure.stays {
            return false;
        }
        let (frame, last) = (figure.frame, figure.last_frame);
        if frame < clip.frame_count && self.figures.bank.frame_shift(clip.animation, frame).is_some() {
            self.move_body_by_figure(node, last);
        }
        let actor = self.actor_id(node);
        let figure = self.actors[actor.index()].figure.as_mut().expect("a figure");
        let frame = figure.frame_by_clock(now, &clip);
        figure.stays = figure.frame == frame && frame != clip.frame_count;
        if figure.is_still(&self.figures, &clip) {
            figure.stays = true;
            figure.frame = 0;
        } else {
            figure.frame = frame;
        }
        figure.at_end |= figure.frame == clip.frame_count;
        figure.note_end(&self.figures, &clip);
        true
    }

    /// Shows the figure's frame, unless `is_hidden`, and goes on. With `keeps_events` the new state does not repeat what the old one did.
    ///
    /// # Panics
    /// If the animation is over and nothing comes after it.
    pub fn step_figure(&mut self, node: Id<SceneNode>, is_hidden: bool, keeps_events: bool) -> bool {
        let now = self.clock.now;
        let figure = self.figure(node);
        let Some(state) = figure.state else { return false };
        if let Some(clip) = self.figures.clip(state) {
            if figure.frame == clip.frame_count || figure.is_switched {
                self.end_animation(node, state, keeps_events);
            }
            if !is_hidden {
                self.show_limbs(node);
            }
            if !keeps_events {
                self.with_events(node, Figure::meet_events);
            }
            let last = self.figure(node).last_frame;
            self.move_body_by_figure(node, last);
        }
        let actor = self.actor_id(node);
        self.actors[actor.index()].figure.as_mut().expect("a figure").end_step(&self.figures, now);
        true
    }

    /// Which picture of which animation a figure without limbs begins with, and by how much it is put aside for that: what [`Self::step_figure`] would do.
    /// `None`: it shows nothing. If `wanted` is another state than its own, that begins from the start.
    pub(crate) fn first_frame(&self, node: Id<SceneNode>, wanted: Id<State>) -> Option<(u16, u16, Vec3)> {
        let figure = self.figure(node);
        let state = figure.state?;
        let clip = self.figures.clip(state)?;
        if figure.is_over {
            return None;
        }
        let shift = |new: &Clip| std::array::from_fn(|i| clip.origin[i] - new.origin[i]);
        if wanted != state {
            return self.figures.clip(wanted).map(|new| (new.animation, 0, shift(new)));
        }
        if !figure.is_switched && figure.frame != clip.frame_count {
            return (figure.frame < clip.frame_count).then_some((clip.animation, figure.frame, [0.0; 3]));
        }
        // How it goes on in `end_animation`.
        let begin = |rate: u32, count: u16| (count != 0).then(|| (frames_in(figure.late, rate) % u32::from(count)) as u16);
        if !figure.is_switched && figure.repeats != 0 {
            return Some((clip.animation, begin(figure.rate.into(), clip.frame_count)?, [0.0; 3]));
        }
        let next = if figure.is_switched { figure.next? } else { self.figures.state(state).after? };
        let new = self.figures.clip(next)?;
        let is_new = next != state || figure.is_switched;
        let rate = if is_new { u32::from(self.figures.state(next).rate as u8) } else { figure.rate.into() };
        let frame = if figure.start_frame == 0 { begin(rate, new.frame_count)? } else { figure.start_frame };
        (frame < new.frame_count).then_some((new.animation, frame, shift(new)))
    }

    fn end_animation(&mut self, node: Id<SceneNode>, state: Id<State>, keeps_events: bool) {
        let now = self.clock.now;
        let is_switched = self.figure(node).is_switched;
        if is_switched {
            let next = self.figure(node).next;
            self.with_events(node, |f, figures| f.stop_events(figures, next));
        } else {
            self.with_events(node, Figure::finish_events);
            let after = self.figures.state(state).after;
            let frame_count = u32::from(self.figures.clip(state).expect("an animation").frame_count);
            let figure = self.figure_mut(node);
            if figure.repeats != 0 {
                let rate = u32::from(figure.rate);
                figure.frame = (frames_in(figure.late, rate) % frame_count) as u16;
                figure.last_frame = -1;
                figure.started = now.wrapping_sub(u32::from(figure.frame) * 1000 / rate);
                figure.repeats -= 1;
                return;
            }
            figure.next = after;
        }
        let next = self.figure(node).next.expect("a state after the last frame");
        let is_new = state != next || is_switched;
        if is_new {
            self.enter_state(node, state, next, keeps_events);
        }
        let repeats = self.figures.state(next).repeats;
        let frame_count = self.figures.clip(next).expect("an animation").frame_count;
        let figure = self.figure_mut(node);
        if is_new {
            figure.is_new = true;
        }
        if figure.start_frame == 0 {
            figure.frame = (frames_in(figure.late, figure.rate.into()) % u32::from(frame_count)) as u16;
            figure.started = figure.last_step.wrapping_sub(figure.late);
            figure.last_frame = -1;
        } else {
            figure.frame = std::mem::take(&mut figure.start_frame);
        }
        figure.is_over = false;
        figure.repeats = repeats;
        figure.is_switched = false;
    }

    fn enter_state(&mut self, node: Id<SceneNode>, old: Id<State>, new: Id<State>, keeps_events: bool) {
        let origin = |s: Id<State>| self.figures.clip(s).expect("an animation").origin;
        let (from, to) = (origin(old), origin(new));
        // The new animation goes on where the old one ended.
        let scene = self.nodes[node.index()];
        let (local, own) = (scene.to_parent.expect("a transform"), scene.to_world.expect("a transform"));
        let parent = self.nodes[scene.parent.expect("a parent").index()].to_world.expect("a transform");
        let place = &mut self.transforms[local.index()];
        place.set_position(std::array::from_fn(|i| place.position[i] - to[i] + from[i]));
        self.transforms[own.index()] = self.transforms[parent.index()].then_after(&self.transforms[local.index()]);

        self.figure_mut(node).state = Some(new);
        self.choose_zones(node);
        let now = self.clock.now;
        let actor = self.actor_id(node);
        let figure = self.actors[actor.index()].figure.as_mut().expect("a figure");
        figure.stop_events(&self.figures, None);
        figure.shown_clip = None;
        let start = figure.start_frame;
        if keeps_events {
            figure.start_events(&self.figures, 0);
            let events = self.figures.events(Some(new));
            for (wait, event) in figure.waits.0.iter_mut().zip(events).take_while(|(_, e)| start >= e.frame) {
                if event.kind == 0 {
                    *wait = if event.first_wait == 0 { 1 } else { event.first_wait };
                }
            }
        } else {
            figure.start_events(&self.figures, start);
        }
        figure.set_rate(now, self.figures.state(new).rate as u8);
    }

    /// Asks for a state. The figure goes there at once or through others, if its state lets it. `is_forced` also begins the
    /// wanted state anew, `is_direct` ignores the ways and rules.
    pub fn go_to_state(
        &mut self,
        node: Id<SceneNode>,
        state: Id<State>,
        is_forced: bool,
        keeps_events: bool,
        is_direct: bool,
    ) -> bool {
        let now = self.clock.now;
        let figure = self.figure(node);
        if figure.wanted == Some(state) && !is_forced {
            return true;
        }
        let from = self.figures.state(figure.next.expect("a state"));
        let way = from.way_to(state).filter(|_| !is_direct).copied();
        if way.is_none() && !is_direct && !from.lets_go_to(state) {
            return false;
        }
        let first = way.map_or(state, |w| w.first);
        let frames = |s: Id<State>| self.figures.clip(s).map_or(0, |c| c.frame_count);
        let (old_count, new_count) = (figure.state.map_or(0, frames), frames(first));
        let new_rate = self.figures.state(first).rate;
        let figure = self.figure_mut(node);
        if way.is_some_and(|w| w.keeps_progress == 1) {
            let (old, new) = (u32::from(old_count), u32::from(new_count));
            let frame = (u32::from(figure.frame) * new / old).min(new.wrapping_sub(1));
            let run = now.wrapping_sub(figure.started);
            figure.start_frame = frame as u16;
            figure.last_frame = frame as i16;
            figure.started = now.wrapping_sub(run.wrapping_mul(new) / old);
            figure.last_step = (frame * 1000 / i32::from(new_rate) as u32).wrapping_add(figure.started);
        } else {
            figure.late = 0;
            figure.frame = 0;
            figure.last_step = now;
        }
        figure.stays = false;
        figure.switch_to(first, state);
        figure.at_end = figure.start_frame == new_count;
        self.step_figure(node, false, keeps_events);
        true
    }

    /// Begins a state directly at a random frame, for a crowd that shall not move in step.
    pub fn go_to_random_frame(&mut self, node: Id<SceneNode>, state: Id<State>) -> bool {
        let figure = self.figure(node);
        if figure.wanted == Some(state) {
            return true;
        }
        if !self.figures.state(figure.next.expect("a state")).lets_go_to(state) {
            return false;
        }
        let last = i32::from(self.figures.clip(state).expect("an animation").frame_count) - 1;
        let start = self.random.integer(0, 0, last) as u16 & 0xff;
        let now = self.clock.now;
        let figure = self.figure_mut(node);
        figure.switch_to(state, state);
        figure.started = 0;
        figure.start_frame = start;
        figure.late = 0;
        figure.last_frame = start as i16 - 1;
        figure.last_step = now;
        self.step_figure(node, false, false);
        true
    }

    /// Shows one frame of the state: the nearest there is, or a random one for `None`.
    pub fn show_frame(&mut self, node: Id<SceneNode>, frame: Option<i16>) {
        let now = self.clock.now;
        let state = self.figure(node).state.expect("a state");
        let last = i32::from(self.figures.clip(state).expect("an animation").frame_count) - 1;
        let frame = match frame {
            None => self.random.integer(0, 0, last) as i16,
            Some(frame) => i32::from(frame).min(last).max(0) as i16,
        };
        let own_rate = self.figures.state(state).rate as u8;
        let figure = self.figure_mut(node);
        figure.start_frame = frame as u16;
        figure.last_frame = frame.wrapping_sub(1);
        figure.is_switched = true;
        figure.next = Some(state);
        figure.at_end = false;
        figure.is_over = false;
        let before = figure.rate;
        let mut rate = before;
        if rate == 0 {
            rate = own_rate;
            figure.set_rate(now, rate);
        }
        figure.started = now.wrapping_sub((i32::from(frame) * 1000 / i32::from(rate)) as u32);
        figure.last_step = now.wrapping_sub(1000 / u32::from(rate));
        self.step_figure(node, false, false);
        self.figure_mut(node).set_rate(now, before);
    }

    /// Puts a figure into a state, whatever it did before. False if the family has no states.
    pub fn set_state(&mut self, node: Id<SceneNode>, state: Id<State>) -> bool {
        let family = self.figure(node).family.expect("a family");
        if self.figures.families[family.index()].first_state.is_none() {
            return false;
        }
        let now = self.clock.now;
        let figure = self.figure_mut(node);
        figure.is_over = false;
        figure.is_switched = true;
        figure.frame = 0;
        figure.last_frame = 0;
        figure.next = Some(state);
        figure.state = Some(state);
        self.choose_zones(node);
        let actor = self.actor_id(node);
        let figure = self.actors[actor.index()].figure.as_mut().expect("a figure");
        figure.wanted = Some(state);
        figure.set_rate(now, self.figures.state(state).rate as u8);
        figure.start_events(&self.figures, 0);
        true
    }
}

impl Figure {
    /// How often the script runs.
    pub fn set_script_every(&mut self, steps: u8) {
        self.script_every = steps;
        if i32::from(steps) <= i32::from(self.script_count) {
            self.script_count = 0;
        }
    }

    fn switch_to(&mut self, next: Id<State>, wanted: Id<State>) {
        self.age = -1;
        self.before = self.state;
        self.next = Some(next);
        self.wanted = Some(wanted);
        self.is_switched = true;
    }
}

/// Other animated textures for some of a figure's parts, by channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides(pub BTreeMap<u16, u16>);

orig_struct! {
    /// An object's own scale.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Scale: 0xc {
        0x00 axes: Vec3,
    }
}

orig_struct! {
    /// An object that a part of a figure can show.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ListedObject: 0x14 {
        0x00 scale: Option<Id<Scale>>,
        /// Address of what is drawn, or of the record of a frame event.
        0x04 shape: u32,
        0x08 unknown_8: u32,
        /// The lower half: -1 nothing, 0 a shape, 4 an effect (no level has one), 5 a frame event.
        0x0c kind: u32,
        0x10 unknown_10: u32,
    }
}

/// The objects of a figure's parts, by the numbers in the animations. Scripts change them to change the actor's looks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectList {
    pub now: Vec<ListedObject>,
    /// Empty if nothing changes the list.
    pub initial: Vec<ListedObject>,
}

impl ObjectList {
    pub fn restore(&mut self) {
        if !self.initial.is_empty() {
            self.now.copy_from_slice(&self.initial);
        }
    }
}

impl OrigLayout for ObjectList {
    const SIZE: u32 = 0x10;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let count = u32::from(u16::from_image(image, at + 0xc, link)?);
        let mut list = |at: u32| -> Result<Vec<_>, LayoutError> {
            let first = u32::from_image(image, at, link)?;
            let count = if first == 0 { 0 } else { count };
            (0..count).map(|i| ListedObject::from_image(image, first + i * ListedObject::SIZE, link)).collect()
        };
        Ok(Self { now: list(at + 4)?, initial: list(at + 8)? })
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        let first = u32::from_image(image, at + 4, &mut Link::new())?;
        (0..).zip(&self.now).try_for_each(|(i, object)| object.to_image(image, first + i * ListedObject::SIZE, link))
    }
}

impl OrigLayout for Clip {
    const SIZE: u32 = 0x24;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let table = u32::from_image(image, at + 4, link)?;
        let count = if table == 0 { 0 } else { u8::from_image(image, at + EVENT_COUNT, link)?.into() };
        let events = (0..count).map(|i| table + 0xc * i).map(|entry| {
            let event = u32::from_image(image, entry, link)?;
            if event == 0 {
                return Ok(FrameEvent::NOT_CONNECTED);
            }
            Ok(FrameEvent {
                what: u32::from_image(image, event, link)?,
                kind: u8::from_image(image, event + 4, link)?,
                first_wait: u8::from_image(image, event + 6, link)? as i8,
                wait: u8::from_image(image, event + 7, link)? as i8,
                frame: u16::from_image(image, entry + 6, link)?,
                channel: u16::from_image(image, entry + 8, link)?,
            })
        });
        let events = events.collect::<Result<_, LayoutError>>()?;
        Ok(Self {
            frame_count: u16::from_image(image, at, link)?,
            origin: Vec3::from_image(image, at + 8, link)?,
            animation: u16::from_image(image, at + 0x18, link)?,
            events,
        })
    }
    /// Clips never change.
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}

const EVENT_COUNT: u32 = 0x1a;

/// Remaining waits of a figure's events: behind a pointer in the original, as many as the state's animation has events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waits(pub Vec<i8>);

impl OrigLayout for Waits {
    const SIZE: u32 = 4;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        const TO_STATE: u32 = 0x74;
        let first = u32::from_image(image, at, link)?;
        if first == 0 {
            return Ok(Self::default());
        }
        let state = u32::from_image(image, at - TO_STATE, link)?;
        let clip = u32::from_image(image, state + 4, link)?;
        let count: u8 = u8::from_image(image, clip + EVENT_COUNT, link)?;
        let waits = (0..count.into()).map(|i| u8::from_image(image, first + i, link).map(|w| w as i8));
        match waits.collect() {
            Ok(waits) => Ok(Self(waits)),
            // Levels were saved from a running game: in their files this leads to memory that is gone.
            Err(LayoutError::Image(_)) => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        if self.0.is_empty() {
            return 0u32.to_image(image, at, link);
        }
        let first = u32::from_image(image, at, &mut Link::new())?;
        if first == 0 {
            return Err(LayoutError::BadValue { at, what: "room for the waits", value: 0 });
        }
        (first..).zip(&self.0).try_for_each(|(at, wait)| (*wait as u8).to_image(image, at, link))
    }
}
