//! How scripts run: rules, stories, statements, subroutines and the actions that take several steps.

use super::mind::{Action, Behaviour, Hold, Place, Runner, Waiting, What, LAST_FRAME, PLAY_STATE, STATE_OVER, WAIT};
use super::*;
use crate::parts::Occasion;
use crate::steps::Script;
use crate::world::Standard;

/// What a statement answers, as bits. No bit: go on with the next one.
pub mod answer {
    /// The rule ends here for this step.
    pub const STOP: u8 = 1;
    /// The script pauses here.
    pub const PAUSE: u8 = 2;
    /// An action that took several steps is over.
    pub const DONE: u8 = 4;
    /// The part has a new behaviour now.
    pub const CHANGED: u8 = 8;
    /// The script is over.
    pub const OVER: u8 = 0x10;
}

/// Changes of behaviour in one step that are more than any script means.
const MOST_CHANGES: u32 = 1000;

pub(super) mod keyword {
    pub const IF: u32 = 0;
    pub const IF_NOT: u32 = 1;
    /// "If", but only in every second, fourth, eighth and sixteenth run of the actor's scripts.
    pub const IF_EVERY_2: u32 = 2;
    pub const IF_EVERY_16: u32 = 5;
    /// Compiled in for the game consoles, or for all but one of them.
    pub const IF_NOT_U64: u32 = 7;
    pub const THEN: u32 = 8;
    pub const ELSE: u32 = 9;
    pub const ME: u32 = 11;
    pub const HERO: u32 = 12;
    pub const NOBODY: u32 = 13;
    pub const NOWHERE: u32 = 15;
}

impl World {
    /// Runs one part of an actor's mind for one step. True if an action that takes several steps goes on.
    ///
    /// # Errors
    /// If the script needs what is not known, or does what would crash the original. The rest of it does not run.
    pub fn think(&mut self, me: Id<Actor>, part: Script) -> Result<bool> {
        let Some(mind) = &mut self.actors[me.index()].brain.as_mut().and_then(|b| b.mind.as_mut()) else {
            return Ok(false);
        };
        mind.running = part;
        if mind.part(part).is_none() {
            return Ok(false);
        }
        Machine::new(self, me, part).run()
    }

    /// Puts an actor's scripts back to their beginning, and the variables that want it to their first values.
    pub fn start_mind(&mut self, node: Id<SceneNode>, occasion: Occasion) {
        self.start_mind_of(self.actor_id(node), occasion);
    }

    pub(crate) fn start_mind_of(&mut self, actor: Id<Actor>, occasion: Occasion) {
        let from = match occasion {
            Occasion::First | Occasion::LevelStart => 1,
            Occasion::Restart => 2,
            Occasion::Moved => 3,
            Occasion::Wake => 4,
            Occasion::Spawned => return,
        };
        let standard = self.actors[actor.index()].standard.as_ref().expect("a standard part");
        let keeps = standard.flags & Standard::REMEMBERED != 0;
        if from == 1 && !keeps && !matches!(self.loading.mode, 1 | 4) {
            return;
        }
        self.begin_mind(actor, from);
    }

    /// Its first behaviours again, and the variables that begin anew from some occasion on; 0: all.
    pub(crate) fn begin_mind(&mut self, actor: Id<Actor>, from: u32) {
        let Some(mind) = self.actors[actor.index()].brain.as_mut().and_then(|b| b.mind.as_mut()) else { return };
        self.minds.target = None;
        for runner in [&mut mind.intelligence, &mut mind.reflexes].into_iter().flatten() {
            runner.change(runner.first, &self.minds.behaviours);
            runner.previous = runner.behaviour;
        }
        let model = &self.minds.models[mind.model.index()];
        let initial = mind.initial.as_ref().unwrap_or(&model.initial);
        for ((slot, first), now) in model.slots.iter().zip(initial).zip(&mut mind.variables) {
            if slot.starts_again >= from {
                now.clone_from(first);
            }
        }
    }
}

impl Runner {
    pub fn change(&mut self, to: Id<Behaviour>, behaviours: &[Behaviour]) {
        self.previous = self.behaviour;
        self.behaviour = to;
        self.actions.fill(None);
        self.used = 0;
        self.current = 0;
        self.resume = behaviours[to.index()].story.map(Place::start);
    }

    fn find(&self, wanted: impl Fn(&Action) -> bool) -> Option<usize> {
        if self.used == 0 {
            return None;
        }
        self.actions.iter().position(|a| a.as_ref().is_some_and(&wanted))
    }

    /// Forgets the action last looked at.
    fn drop_current(&mut self) {
        if self.actions[usize::from(self.current)].take().is_some() {
            self.used = self.used.wrapping_sub(1);
        }
    }

    /// Forgets the actions of the rules after this one.
    fn drop_after(&mut self, rule: u8) {
        if self.used == 0 {
            return;
        }
        for action in &mut self.actions {
            if action.take_if(|a| a.rule > rule).is_some() {
                self.used = self.used.wrapping_sub(1);
            }
        }
    }

    /// Forgets the actions of the story. The original notes how many places there are now instead of how many are taken.
    fn drop_story_actions(&mut self) {
        if self.used == 0 {
            return;
        }
        let mut places = self.actions.len();
        let mut i = 0;
        while i < places {
            if self.actions[i].take_if(|a| a.rule == 0).is_some() {
                places -= 1;
            }
            i += 1;
        }
        self.used = places as u8;
    }

    /// Puts an action into the current place, unless that is taken.
    fn put(&mut self, action: Action) {
        let place = &mut self.actions[usize::from(self.current)];
        if place.is_none() {
            *place = Some(action);
            self.used = self.used.wrapping_add(1);
        }
    }
}

impl Machine<'_> {
    pub(super) fn runner(&mut self) -> Result<&mut Runner> {
        let mind = self.world.mind_mut(self.me)?;
        mind.part_mut(self.part).ok_or(ScriptError::MissingPart("part of the mind"))
    }

    /// The actor has taken itself back, and with it its mind. The original tidies up in what it has freed.
    pub(super) fn is_gone(&self) -> bool {
        self.world.actors[self.me.index()].brain.is_none()
    }

    fn run(&mut self) -> Result<bool> {
        let mut started = false;
        loop {
            self.has_started = false;
            let rules = self.run_rules()?;
            let answered = if rules & answer::STOP != 0 || self.has_started {
                self.leave_story()?;
                rules
            } else {
                self.run_story()?
            };
            started |= self.has_started;
            if answered & answer::CHANGED == 0 || answered & answer::STOP != 0 {
                return Ok(started);
            }
        }
    }

    /// Runs the rules one after the other, from the first again if one changes the behaviour. Answers whether one said
    /// that this is enough.
    fn run_rules(&mut self) -> Result<u8> {
        self.is_story = false;
        'behaviour: loop {
            let behaviour = self.runner()?.behaviour;
            if self.changes > MOST_CHANGES {
                return Err(ScriptError::Endless);
            }
            for i in 0..self.world.minds.behaviours[behaviour.index()].rules.len() {
                self.rule = i as u8 + 1;
                let start = Place::start(self.world.minds.behaviours[behaviour.index()].rules[i]);
                let from = self.go_on()?.unwrap_or(start);
                let (answered, _) = self.run_from(from)?;
                if answered & answer::STOP != 0 {
                    return Ok(answer::STOP);
                }
                if answered & answer::CHANGED != 0 {
                    self.has_started = false;
                    continue 'behaviour;
                }
                if answered & answer::OVER == 0 {
                    return Ok(0);
                }
            }
            return Ok(0);
        }
    }

    fn run_story(&mut self) -> Result<u8> {
        self.is_story = true;
        self.rule = 0;
        let runner = self.runner()?;
        let behaviour = runner.behaviour;
        let Some(resume) = runner.resume else { return Ok(answer::OVER) };
        let mut from = self.go_on()?.unwrap_or(resume);
        if self.world.minds.op(from)? == Op::End {
            let story = self.world.minds.behaviours[behaviour.index()].story;
            from = Place::start(story.ok_or(ScriptError::OutOfNodes)?);
        }
        let (answered, next) = self.run_from(from)?;
        if answered & (answer::CHANGED | answer::PAUSE) == 0 {
            self.runner()?.resume = Some(next);
        }
        Ok(answered)
    }

    /// The rules had enough to do: the story waits, and begins its action anew when it is its turn again.
    fn leave_story(&mut self) -> Result<()> {
        if self.is_gone() {
            return Ok(());
        }
        self.rule = 0;
        if let Some(place) = self.go_on()? {
            let runner = self.runner()?;
            runner.resume = Some(place);
            runner.drop_story_actions();
        }
        Ok(())
    }

    /// Where the current rule waits in an action.
    fn go_on(&mut self) -> Result<Option<Place>> {
        let rule = self.rule;
        let runner = self.runner()?;
        let Some(i) = runner.find(|a| a.rule == rule) else { return Ok(None) };
        let action = runner.actions[i].expect("the action just found");
        self.world.minds.hold = action.hold;
        Ok(Some(action.place))
    }

    /// Whatever the branches around this statement were taken for has a consequence now.
    fn does_something(&mut self, at: usize) {
        let code = self.code;
        for because in self.because.extract_if(.., |b| b.code == code && b.branch.contains(&at)).collect::<Vec<_>>() {
            because.found.into_iter().for_each(|(variable, is)| self.note(What::Finds { variable, is }));
        }
    }

    /// Runs statements until one says otherwise or the script ends. The place is that of the next one.
    fn run_from(&mut self, from: Place) -> Result<(u8, Place)> {
        let outer = std::mem::replace(&mut self.code, from.code);
        let result = self.run_statements(from.at);
        self.code = outer;
        result.map(|(answered, at)| (answered, Place { code: from.code, at }))
    }

    pub(super) fn run_statements(&mut self, mut at: usize) -> Result<(u8, usize)> {
        let (answered, next) = loop {
            let node = self.node(at)?;
            let depth = node.depth;
            if !self.because.is_empty() && !matches!(node.op, Op::Keyword(_) | Op::End) {
                self.does_something(at);
            }
            let (value, next) = self.eval(at)?;
            let given = match value {
                Value::Answer(given) => given,
                Value::Nothing => 0,
                // The original looks at the lowest byte, whatever it is of. A place comes here behind procedure 523.
                Value::Vector([x, ..]) => x.to_bits() as u8,
                _ => return Err(ScriptError::WrongType(value)),
            };
            self.answered = given;
            let answered = self.held(given, self.node(next)?.depth == depth);
            if answered & (answer::OVER | answer::CHANGED) != 0 {
                break (answered, next);
            }
            if answered & answer::DONE != 0 {
                self.runner()?.drop_current();
            }
            if answered & answer::STOP != 0 {
                let rule = self.rule;
                if !self.is_gone() {
                    self.runner()?.drop_after(rule);
                }
                break (answered, next);
            }
            if self.node(next)?.op == Op::End {
                break (answer::OVER, next);
            }
            if answered & answer::PAUSE != 0 {
                break (answered, next);
            }
            if self.is_story {
                let place = Place { code: self.code, at: next };
                self.runner()?.resume = Some(place);
            }
            at = next;
        };
        self.answered = answered;
        Ok((answered, next))
    }

    /// Adds what a script asked to happen after the statement that follows.
    fn held(&mut self, given: u8, another_follows: bool) -> u8 {
        let hold = &mut self.world.minds.hold;
        if hold.answer & Hold::FREE != 0 {
            return given;
        }
        if hold.skips_one {
            hold.skips_one = false;
            return given;
        }
        let asked = hold.answer;
        *hold = Hold::NOTHING;
        if given & answer::DONE != 0 && another_follows {
            return given;
        }
        given & (answer::DONE | answer::CHANGED | answer::OVER) | asked
    }

    pub(super) fn keyword(&mut self, id: u32, at: usize) -> Step {
        const NOTHING: Value = Value::Answer(0);
        match id {
            keyword::IF..=keyword::IF_EVERY_16 => Ok((NOTHING, self.branch(id, at)?)),
            keyword::IF_NOT_U64 => Ok((NOTHING, at)),
            keyword::THEN => {
                let (answered, next) = self.run_statements(at)?;
                Ok((Value::Answer(answered), next))
            }
            // Only reached from the branch before: the answer to its last statement counts once more.
            keyword::ELSE => Ok((Value::Answer(self.answered), self.skip_rest(at)?)),
            keyword::ME => Ok((Value::Actor(Some(self.me)), at)),
            keyword::HERO => {
                let hero = self.world.play.hero.ok_or(ScriptError::Nobody)?;
                Ok((Value::Actor(Some(self.world.actor_id(hero))), at))
            }
            keyword::NOBODY => Ok((Value::Actor(None), at)),
            keyword::NOWHERE => Ok((Value::Point(None), at)),
            _ => Err(ScriptError::Unknown(Op::Keyword(id))),
        }
    }

    /// Finds the first statement of the branch to take, or what follows if there is none.
    fn branch(&mut self, id: u32, at: usize) -> Result<usize> {
        let is_due = id < keyword::IF_EVERY_2 || self.world.play.script_number & ((1 << (id - 1)) - 1) == 0;
        let (holds, next) = if is_due {
            let outer = std::mem::take(&mut self.found);
            let result = self.eval(at);
            let found = std::mem::replace(&mut self.found, outer);
            let (value, next) = result?;
            if value.is_true() && id != keyword::IF_NOT && !found.is_empty() {
                // An empty branch has nothing to do.
                let end = self.skip_rest(next + 1).unwrap_or(next);
                self.because.push(Because { code: self.code, branch: next..end, found });
            }
            (value.is_true() != (id == keyword::IF_NOT), next)
        } else {
            (false, self.skip_rest(at)?)
        };
        if holds {
            return Ok(next + 1);
        }
        let next = if self.node(next)?.op == Op::End { next } else { self.skip_rest(next + 1)? };
        let other = Node { op: Op::Keyword(keyword::ELSE), depth: self.node(at - 1)?.depth };
        Ok(if self.node(next)? == other { next + 1 } else { next })
    }

    /// Runs a subroutine. While an action in it goes on, the script waits at the call.
    pub(super) fn call(&mut self, id: Id<Subroutine>, at: usize) -> Step {
        let here = Place { code: self.code, at };
        let outer = self.within.replace(here);
        let result = self.call_from(id, here);
        self.within = outer;
        result
    }

    fn call_from(&mut self, id: Id<Subroutine>, here: Place) -> Step {
        if self.go_on()? != Some(here) {
            self.world.minds.subroutines[id.index()].start_again();
        }
        let from = self.world.minds.subroutines[id.index()].resume;
        let (answered, _) = self.run_from(from)?;
        if answered & (answer::OVER | answer::CHANGED) != 0 {
            self.world.minds.subroutines[id.index()].start_again();
            let answered = if answered & answer::OVER != 0 { 0 } else { answered };
            return Ok((Value::Answer(answered), here.at + 1));
        }
        if let Some(place) = self.go_on()? {
            if !matches!(self.world.minds.op(place)?, Op::Subroutine(_)) {
                self.world.minds.subroutines[id.index()].resume = place;
                let (rule, hold) = (self.rule, self.world.minds.hold);
                let runner = self.runner()?;
                runner.drop_current();
                runner.put(Action { place: here, rule, hold, waiting: Waiting::Nothing });
            }
        }
        Ok((Value::Answer(answered), here.at))
    }

    /// An action that could not begin or go on: nobody shall come back to it.
    pub(super) fn drop_action(&mut self, places: [Place; 2]) -> Result<()> {
        let rule = self.rule;
        let runner = self.runner()?;
        for action in &mut runner.actions {
            if action.take_if(|a| a.rule == rule && places.contains(&a.place)).is_some() {
                runner.used = runner.used.wrapping_sub(1);
            }
        }
        Ok(())
    }

    /// An action that takes several steps: begins it or looks how far it is.
    pub(super) fn action(&mut self, id: u32, at: usize) -> Step {
        let here = Place { code: self.code, at };
        let (rule, key) = (self.rule, self.within.unwrap_or(here));
        let runner = self.runner()?;
        let next = if let Some(i) = runner.find(|a| a.rule == rule && a.place == key) {
            runner.current = i as u8;
            let depth = self.node(at)?.depth;
            self.first_after(at, |n| n.depth <= depth)?
        } else {
            runner.drop_after(rule);
            let free = runner.actions.iter().position(Option::is_none);
            let free = free.filter(|_| usize::from(runner.used) < runner.actions.len()).ok_or(ScriptError::TooManyActions)?;
            runner.current = free as u8;
            let hold = self.world.minds.hold;
            self.runner()?.put(Action { place: here, rule, hold, waiting: Waiting::Nothing });
            self.has_started = true;
            let (waiting, next) = self.begin_action(id, at + 1)?;
            let runner = self.runner()?;
            let current = usize::from(runner.current);
            runner.actions[current].as_mut().expect("the action just begun").waiting = waiting;
            next
        };
        self.has_started = true;
        let is_over = self.is_over(id)?;
        Ok((Value::Answer(if is_over { answer::DONE } else { answer::STOP }), next))
    }

    fn begin_action(&mut self, id: u32, at: usize) -> Result<(Waiting, usize)> {
        match id {
            WAIT => {
                let (span, next) = self.integer(at)?;
                Ok((Waiting::Time(self.world.clock.now.wrapping_add(span as u32)), next))
            }
            PLAY_STATE => {
                let (state, next) = self.state(at)?;
                let state = state.ok_or(ScriptError::Nobody)?;
                let node = self.world.scene_node_of(self.me).ok_or(ScriptError::MissingPart("scene node"))?;
                self.figure_mut(self.me)?.wanted = None;
                let is_taken = self.world.go_to_state(node, state, false, false, false);
                Ok((Waiting::State { is_taken, state: Some(state) }, next))
            }
            STATE_OVER | LAST_FRAME => Ok((Waiting::Nothing, at)),
            _ => Err(ScriptError::Unknown(Op::Action(id))),
        }
    }

    fn is_over(&mut self, id: u32) -> Result<bool> {
        let runner = self.runner()?;
        let action = runner.actions[usize::from(runner.current)].as_ref().ok_or(ScriptError::OutOfRange)?;
        let waiting = action.waiting;
        if let (WAIT, Waiting::Time(until)) = (id, waiting) {
            return Ok(until <= self.world.clock.now);
        }
        if matches!((id, waiting), (WAIT | PLAY_STATE, Waiting::Nothing)) {
            return Ok(true);
        }
        let figure = self.figure_mut(self.me)?;
        let stands_still = figure.is_over && figure.state == figure.next;
        match (id, waiting) {
            (STATE_OVER, _) => Ok(stands_still),
            (LAST_FRAME, _) => Ok(figure.at_end),
            (PLAY_STATE, Waiting::State { is_taken, state }) => {
                Ok(!is_taken || figure.wanted != state || stands_still)
            }
            _ => Err(ScriptError::Unknown(Op::Action(id))),
        }
    }
}
