//! The way from level to level: runs one, and when it is left, brings the next one with all that goes along.

use crate::between::{dark, Between, Passed, Sources};
use crate::disk::{Disk, Found, PlayerSettings};
use crate::extra_lines::plates;
use crate::language_page::{self, Passing};
use crate::level_start::StartError;
use crate::loading::Film;
use crate::own_saves::{Continues, OwnSaves, Sign};
use crate::shocks::{self, Shocks};
use crate::sounds::{load, LevelSounds};
use crate::visit::Visit;
use duck_seam::{Felt, FileChange, Game, Loading, MenuSettings, MenuWish, NextLevel, OwnMenu, StepCause, StepInput, Stepped};
use osp_engine::draw::DrawList;
use osp_engine::progress::Passage;
use osp_engine::random::Random;
use osp_engine::voice::VoiceCommand;
use osp_engine::world::World;
use osp_engine::session::{Departure, Destination, Moment, Screen, Session};

/// Where the game begins: the choice of the language, then the menu.
pub const FIRST_LEVEL: &str = "Menu";
/// Where the player goes when the game is over.
const MAP: &str = "MapMonde";
const ESCAPE: u8 = 1;
/// What the menu leaves for the map after a game was loaded.
const LOADED: [u8; 2] = [17, 7];
/// The names of those who made the game, after the last boss.
const CREDITS: &str = "credits";
/// Milliseconds at most from a won fight to the map, when the window is closed, and from the plate at the end of another level.
const SCENE: u32 = 60_000;
const LEAVING: u32 = 10_000;
/// Milliseconds at most that the game goes on for on the map then.
const FINISHES: u32 = 10_000;

enum Place {
    Level(Box<Visit>),
    Between(Box<Between>),
}

/// What the host knows when the program starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// Everything in the folders of the kept games and of the settings.
    pub found: Vec<Found>,
    pub now: Moment,
    pub screen: Screen,
    /// Number of the language that the player chose the last time.
    pub language: u8,
    /// See the setting of this name.
    pub exact_brightness: bool,
    /// See the setting of this name.
    pub more_keys_end_films: bool,
    /// For trying out single levels: Escape ends the program at once. In the game it leads to the menu.
    pub escape_ends: bool,
    /// Each level begins as if the player had never touched the stick, as all did in plays that were recorded before it went along.
    pub forgets_stick: bool,
}

pub struct Journey {
    sources: Sources,
    disk: Disk,
    own_saves: OwnSaves,
    changes: Vec<FileChange>,
    /// As the host knows them.
    settings: MenuSettings,
    has_told_settings: bool,
    more_keys_end_films: bool,
    escape_ends: bool,
    forgets_stick: bool,
    /// Escape was down when a level began, to end a film. It does not end the program until it is let go of.
    holds_escape: bool,
    /// For the player, about files that were damaged.
    complaints: Vec<String>,
    /// The language that was set when the program started, and whether its page is passed over.
    first_language: u8,
    passing: Passing,
    place: Place,
    /// Of the level, or of the last one.
    name: String,
    shocks: Shocks,
}

/// What a player brings along who has just started the program: nothing but chance. The same `seed` gives the same game.
pub fn first_passage(seed: u32) -> Passage {
    let (random, dice) = Random::from_seed(seed);
    // As loud as it gets; the mixer cuts it.
    Passage { to: None, session: Session::default(), random, dice, volumes: [u8::MAX; 2], stick: Default::default(), held: Default::default(), smoothed: [0.0; 2] }
}

impl Journey {
    /// `first` is what the player brings along, see [`first_passage`]. The level itself is read by the first steps.
    pub fn begin(level: &str, mut first: Passage, start: Start, sources: Sources) -> Result<Self, StartError> {
        let Start { found, now, screen, language, exact_brightness, more_keys_end_films, escape_ends, forgets_stick } = start;
        let (own_saves, damaged) = OwnSaves::read(found.iter().filter_map(|f| Some((f.path.as_str(), f.bytes.as_deref()?))));
        let (disk, settings, mut complaints) = Disk::read(found, exact_brightness, &mut first.session);
        complaints.extend(damaged);
        (first.volumes, first.stick) = (settings.volumes, settings.stick);
        (first.session.clock, first.session.screen, first.session.language) = (now, screen, language);
        let first_brightness = first.session.brightness;
        let films = if level.eq_ignore_ascii_case(FIRST_LEVEL) { &[Film::Logo][..] } else { &[] };
        let place = Place::Between(Box::new(Between::new(level, films, first, more_keys_end_films, &sources)?));
        let settings = MenuSettings { brightness: first_brightness, language, screen: None };
        Ok(Self { sources, disk, own_saves, changes: vec![], settings, has_told_settings: false, more_keys_end_films, escape_ends, forgets_stick, holds_escape: false, complaints, first_language: language, passing: Passing::default(), place, name: String::new(), shocks: Shocks::default() })
    }

    /// What the last step brought that a hand can feel, for whoever counts.
    pub fn moments(&self) -> &[shocks::Moment] {
        self.shocks.new()
    }

    /// `None` between two levels.
    pub fn level(&self) -> Option<&Visit> {
        match &self.place {
            Place::Level(level) => Some(level),
            Place::Between(_) => None,
        }
    }

    /// See [`crate::stage::Stage::world_mut`]. `None` between two levels.
    pub fn world_mut(&mut self) -> Option<&mut World> {
        match &mut self.place {
            Place::Level(level) => Some(level.world_mut()),
            Place::Between(_) => None,
        }
    }

    /// See [`crate::stage::Stage::go_back_to`]. Only within a level.
    pub fn go_back_to(&mut self, then: &World) {
        if let Place::Level(level) = &mut self.place {
            level.go_back_to(then);
        }
    }

    /// As the game's own list writes it.
    pub fn name(&self) -> &str {
        &self.name
    }

    fn leave(&mut self, mut passage: Passage) -> Result<(), StartError> {
        if self.forgets_stick {
            passage.held = Default::default();
        }
        // The original writes the settings only at the end of the program. Here nothing is lost if that comes early.
        self.changes.extend(self.disk.changes(&passage.session, PlayerSettings { volumes: passage.volumes, stick: passage.stick }));
        let (level, films) = match &passage.to {
            Some(Destination::Level(name)) => (String::from_utf8_lossy(name).into_owned(), &[][..]),
            Some(Destination::TheEnd) => (MAP.into(), &[Film::Lost][..]),
            None => return Err(StartError::File("nobody said where to go".into())),
        };
        self.place = Place::Between(Box::new(Between::new(&level, films, passage, self.more_keys_end_films, &self.sources)?));
        Ok(())
    }

    /// What stands in the corner now.
    pub fn sign(&self) -> Option<Sign> {
        self.own_saves.sign().filter(|_| !self.is_in(FIRST_LEVEL) && !self.is_in(CREDITS))
    }

    fn is_in(&self, level: &str) -> bool {
        self.level().is_some() && self.name.eq_ignore_ascii_case(level)
    }

    /// For a player who closes the window: goes on until the map, where it would be kept, if something was won and that is where the way leads.
    /// In a level nobody knows yet: only as it is left it says that it was won, and a boss has a scene before that. So it runs on for a while,
    /// and nobody presses anything. Whoever is in the middle of it stays there, and nothing comes of it.
    fn go_to_the_map(&mut self, cause: &StepCause) -> Vec<FileChange> {
        const RETURN: u8 = 28;
        const EVERY: u32 = 480;
        const HELD: u32 = 96;
        let (mut files, mut gone) = (vec![], 0);
        let is_in_level = self.level().is_some() && ![MAP, FIRST_LEVEL, CREDITS].iter().any(|l| self.is_in(l));
        let most = if is_in_level && !self.name.to_ascii_lowercase().ends_with("boss") { LEAVING } else { SCENE };
        while gone < most {
            let mut cause = cause.clone();
            match &self.place {
                Place::Between(between) => {
                    let leads_there = [MAP, CREDITS].iter().any(|l| l.eq_ignore_ascii_case(between.leads_to()));
                    if !leads_there || between.session().is_some_and(|s| !self.own_saves.is_behind_of(s)) {
                        break;
                    }
                    // It ends a film.
                    if gone % EVERY < HELD {
                        cause.input.press_key(RETURN);
                    }
                }
                Place::Level(_) if is_in_level && !self.is_in(MAP) && !self.is_in(CREDITS) => {}
                // It is kept in the first step there.
                Place::Level(level) if self.is_in(CREDITS) && self.own_saves.is_behind_of(&level.stage().world().session) => {}
                Place::Level(_) => break,
            }
            let stepped = self.step(&cause);
            files.extend(stepped.files);
            if stepped.end {
                break;
            }
            gone += cause.step_ms.max(1);
        }
        files
    }

    /// Does what the menu does with a game that is loaded, without its list and its question.
    fn continue_game(&mut self) {
        let is_in_menu = self.is_in(FIRST_LEVEL);
        let Place::Level(level) = &mut self.place else { return };
        let session = &mut level.world_mut().session;
        if !is_in_menu || session.departure.is_some() {
            return;
        }
        self.complaints.extend(self.own_saves.why(session));
        match self.own_saves.newest(session) {
            Some(Continues::Own(save)) => self.own_saves.go_on_with(save, session),
            Some(Continues::Named(number)) => drop(session.load_game(number)),
            None => return,
        }
        let world = level.world_mut();
        world.session.was_loaded |= world.go_on();
        world.session.notes = LOADED;
        world.session.departure = Some(Departure { to: Destination::Level(MAP.into()), keeps_progress: false });
    }

    /// From the plates of a world to the menu, as from the house. Before the player's games are looked after: what was won and is not kept yet is kept then.
    fn leave_map(&mut self) {
        let is_on_map = self.is_in(MAP);
        let Place::Level(level) = &mut self.place else { return };
        if is_on_map && self.own_saves.is_settled(level.stage().world()) && level.stage().world().session.departure.is_none() {
            plates::leave(level.world_mut());
        }
    }

    /// After a step in a level: what became of the player's games, and whether one has to be kept.
    fn look_after_games(&mut self, cause: &StepCause) {
        let (is_on_map, is_in_credits) = (self.is_in(MAP), self.is_in(CREDITS));
        let Place::Level(level) = &mut self.place else { return };
        let session = &mut level.world_mut().session;
        let deeds = std::mem::take(&mut session.deeds);
        self.changes.extend(self.own_saves.hear(deeds, session));
        if is_in_credits && cause.own.saves_after_level {
            self.changes.extend(self.own_saves.keep_brought(session));
        }
        if is_on_map && cause.own.saves_after_level {
            let world = level.stage().world();
            self.changes.extend(self.own_saves.watch(world, cause.step_ms, world.session.departure.is_some()));
        }
    }

    fn go_on(&mut self, cause: &StepCause) -> Result<Stepped, StartError> {
        let is_escape = cause.input.key(ESCAPE);
        self.changes.extend(self.own_saves.time_passes(cause.step_ms, cause.can_write));
        match &mut self.place {
            Place::Between(between) => {
                let Passed { mut stepped, level } = between.step(cause, &self.sources)?;
                if let Some((level, name)) = level {
                    stepped.notes.push(format!("level {name}"));
                    (self.place, self.name) = (Place::Level(Box::new(level)), name);
                    self.holds_escape = is_escape;
                    self.own_saves.arrives(self.name.eq_ignore_ascii_case(MAP));
                }
                Ok(stepped)
            }
            Place::Level(level) => {
                level.set_clock(cause.now, cause.can_write);
                let was_asked = language_page::is_shown(level.stage().world());
                let mut stepped = level.step(cause);
                self.holds_escape &= is_escape;
                stepped.end = level.stage().world().session.ends_program || self.escape_ends && is_escape && !self.holds_escape;
                let stage = level.stage();
                if stepped.end || self.disk.is_behind(&stage.world().session) {
                    self.changes.extend(self.disk.changes(&stage.world().session, stage.player_settings()));
                }
                stepped.screen_wish = level.take_screen_wish(&cause.input);
                let wanted = level.take_wanted_screen();
                let session = &level.stage().world().session;
                let screen = wanted.or(self.settings.screen);
                let settings = MenuSettings { brightness: session.brightness, language: session.language, screen };
                stepped.settings = Some(settings).filter(|s| *s != self.settings);
                // A page that does not have the language that is set takes its first one as it opens.
                let has_opened = !was_asked && language_page::is_shown(level.stage().world());
                let was_set = std::mem::take(&mut level.world_mut().session.language_was_set);
                stepped.chosen_language = Some(settings.language).filter(|_| was_set && !has_opened);
                if settings.language != self.settings.language {
                    match load(level.events(), self.sources.speech_in(settings.language), &self.sources.data) {
                        Ok(LevelSounds { samples, spoken, .. }) => {
                            stepped.sounds = samples.into_iter().filter(|(id, _)| spoken.contains(id)).collect();
                        }
                        Err(why) => stepped.notes.push(format!("the speech stays as it was: {why}")),
                    }
                }
                self.settings = settings;
                if let Some(name) = level.take_cover() {
                    match self.sources.whole_picture(&name) {
                        Ok(picture) => stepped.pictures.push(level.cover_with(picture)),
                        Err(why) => stepped.notes.push(format!("no picture behind the menu: {why}")),
                    }
                }
                if cause.own.continues {
                    self.continue_game();
                }
                if cause.own.leaves_map {
                    self.leave_map();
                }
                self.look_after_games(cause);
                let Place::Level(level) = &mut self.place else { unreachable!("nobody has left it") };
                if level.stage().world().session.departure.is_some() {
                    let again = level.stage().stopped().into_iter().filter(|(_, times)| *times > 1);
                    stepped.notes.extend(again.map(|(what, times)| format!("{times} times until the level was left: {what}")));
                    let passage = level.leave();
                    self.leave(passage)?;
                    // What the level still wanted to be heard ends with it.
                    stepped.voices = vec![osp_engine::voice::VoiceCommand::StopAll];
                }
                Ok(stepped)
            }
        }
    }
}

/// How wide a level may be shown. Behind the names of those who made the game stands a wall that ends beside the original's picture, and
/// behind it is nothing; the camera stays where it is, and what it sees has no gap up to 1.610.
fn widest(level: &str) -> Option<f32> {
    level.eq_ignore_ascii_case(CREDITS).then_some(16.0 / 10.0)
}

impl Game for Journey {
    fn step(&mut self, cause: &StepCause) -> Stepped {
        // Without the next level there is nothing to go on with.
        let mut stepped =
            self.go_on(cause).unwrap_or_else(|why| Stepped { broken: Some(why.to_string()), end: true, ..Stepped::default() });
        match &self.place {
            Place::Level(level) => self.shocks.step(level.stage().world(), &self.name, &stepped),
            Place::Between(_) => self.shocks = Shocks::default(),
        }
        stepped.notes.append(&mut self.complaints);
        stepped.files.append(&mut self.changes);
        if !std::mem::replace(&mut self.has_told_settings, true) {
            stepped.settings = Some(self.settings);
        }
        stepped
    }

    fn draw(&mut self, blend: f32, list: &mut DrawList) {
        let sign = self.sign();
        let is_first = self.is_in(FIRST_LEVEL);
        match &mut self.place {
            Place::Level(level) if is_first && self.passing.hides(level.stage().world()) => dark(list),
            Place::Level(level) => {
                list.widest = widest(&self.name);
                level.draw(blend, list);
                if let Some(sign) = sign {
                    level.draw_sign(sign, list);
                }
            }
            Place::Between(between) => between.draw(list),
        }
    }

    fn can_continue(&self) -> bool {
        self.is_in(FIRST_LEVEL) && self.level().is_some_and(|level| self.own_saves.newest(&level.stage().world().session).is_some())
    }

    fn finish(&mut self, cause: &StepCause) -> Vec<FileChange> {
        let mut files = if cause.own.saves_after_level && cause.can_write { self.go_to_the_map(cause) } else { vec![] };
        let mut left = FINISHES;
        let is_open = |own: &Self| own.is_in(MAP) && own.level().is_some_and(|level| own.own_saves.is_behind(level.stage().world()));
        while cause.own.saves_after_level && cause.can_write && left > 0 && is_open(self) {
            files.extend(self.step(cause).files);
            left = left.saturating_sub(cause.step_ms.max(1));
        }
        files
    }

    /// Escape leads to the menu, which halts the game. Where it ends the program instead, a pad shall not do that.
    fn can_pause(&self) -> bool {
        !self.escape_ends
    }

    fn hear_menu(&mut self, input: &mut StepInput, menu: &OwnMenu) -> (Option<MenuWish>, Vec<VoiceCommand>) {
        let is_on_map = self.is_in(MAP);
        match &mut self.place {
            Place::Level(level) => {
                let can_leave = is_on_map && self.own_saves.is_settled(level.stage().world());
                let (wish, sounds) = if is_on_map { level.hear_plates(input, menu, can_leave) } else { (None, vec![]) };
                if level.is_held() || wish.is_some() { (wish, sounds) } else { level.hear_menu(input, menu) }
            }
            Place::Between(_) => (None, vec![]),
        }
    }

    fn is_held(&self) -> bool {
        self.level().is_some_and(Visit::is_held)
    }

    fn hear_jump(&mut self, input: &mut StepInput) {
        if let Place::Level(level) = &mut self.place {
            level.hear_jump(input);
        }
    }

    fn hear_language_page(&mut self, input: &mut StepInput) {
        let is_first = self.is_in(FIRST_LEVEL);
        match &self.place {
            Place::Level(level) if is_first => self.passing.hear(Some(level.stage().world()), self.first_language, input),
            Place::Level(_) => self.passing.end(),
            Place::Between(_) => self.passing.hear(None, self.first_language, input),
        }
    }

    fn loading(&self) -> Loading {
        match &self.place {
            // Without a name there was no level yet: the program has just started.
            Place::Between(between) if !self.name.is_empty() => between.loading(),
            _ => Loading::No,
        }
    }

    fn is_loading(&self) -> bool {
        matches!(&self.place, Place::Between(between) if between.is_loading())
    }

    fn is_in_hand(&self) -> bool {
        self.level().is_some_and(|level| {
            let world = level.stage().world();
            let is_quiet = !world.play.is_away && !world.effects.hides_scene && world.session.departure.is_none();
            !self.is_in(FIRST_LEVEL) && is_quiet && world.play.hero.is_some_and(|hero| plates::is_players(world, hero))
        })
    }

    fn vibration(&self) -> [f32; 2] {
        self.shocks.motors()
    }

    fn felt(&self) -> Vec<Felt> {
        self.shocks.new().iter().map(|m| shocks::feel(*m)).zip(self.shocks.new()).map(|(s, m)| Felt { name: format!("{m:?}"), motors: s.motors, steps: s.lasts }).collect()
    }

    fn next_level(&self) -> Option<NextLevel<'_>> {
        match &self.place {
            Place::Between(between) => between.reads_next(),
            Place::Level(_) => None,
        }
    }

    fn is_played(&self) -> bool {
        const NOT_PLAYED: [&str; 3] = [FIRST_LEVEL, MAP, CREDITS];
        let goes_on = |level: &Visit| {
            let play = &level.stage().world().play;
            !play.is_paused && !play.is_away
        };
        self.can_pause() && !NOT_PLAYED.iter().any(|n| n.eq_ignore_ascii_case(&self.name)) && self.level().is_some_and(goes_on)
    }
}
