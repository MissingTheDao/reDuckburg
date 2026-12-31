//! The program's loop: input in, steps, picture and sound out.

use crate::cut_out::Signs;
use crate::adapts::{Adapts, Shown};
use crate::ahead::Ahead;
use crate::screen;
use crate::clock::Clock;
use crate::controls;
use crate::keep::{self, Answer, Folder, Writer};
use crate::glyph::Family;
use crate::felt::Told;
use crate::hold::{Dim, Hold};
use crate::own_buttons::{self, OwnButtons};
use crate::own_settings;
use crate::prompts::Prompts;
use crate::patient::Patient;
use crate::record::Recorder;
use crate::scan::key_name;
use crate::title::Titles;
use crate::times::Times;
use crate::window::Window;
use duck_audio::retro_audio::backend::{AudioOutput, NullOutput, Sdl3Output};
use duck_audio::{original, Voices};
use duck_render::{picture_size, GameRenderer};
use duck_seam::{Assets, Game, MenuLine, MenuRow, MenuSettings, MenuWish, Own, OwnMenu, StepCause, StepInput, OWN_VOICE};
use duck_settings::{Resolution, Settings, Value};
use osp_engine::draw::DrawList;
use osp_engine::voice::VoiceReport;
use retro_wgpu::present::Presenter;
use retro_wgpu::replace::save_png;
use retro_wgpu::{Backend, Gpu, GpuOptions, Image};
use std::time::{Duration, Instant};

/// Where sound goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Device,
    /// Mixed but not played, for tests.
    Silent,
}

/// What a run has besides the game and its settings.
#[derive(Default)]
pub struct Extras {
    /// Ends after so many.
    pub most_pictures: Option<u64>,
    pub player: Option<Player>,
    pub record: Option<Recorder<Patient>>,
    /// Goes on while the player is in another window. For tests: the original stands still then.
    pub runs_on: bool,
    /// For tests: these are pressed in the place of what the real keyboard and pad say.
    pub presses: Vec<Press>,
    pub shots: Option<Shots>,
    /// Reads the files of the next level before the game does.
    pub ahead: Option<Ahead>,
}

/// For tests: the picture after each of these steps, as it goes to the screen, is written into the folder as `<step>.png`.
pub struct Shots {
    pub folder: std::path::PathBuf,
    /// Rising.
    pub steps: std::collections::VecDeque<u64>,
}

impl Shots {
    /// Which one is due. If several are, the last.
    fn due(&mut self, step: u64) -> Option<u64> {
        std::iter::from_fn(|| self.steps.pop_front_if(|s| *s <= step)).last()
    }

    fn keep(&self, step: u64, image: &Image) {
        let file = self.folder.join(format!("{step}.png"));
        match save_png(&file, image.width, image.height, &image.rgba) {
            Ok(()) => crate::tell!("picture of step {step}: {} x {}", image.width, image.height),
            Err(why) => crate::tell!("no picture of step {step}: {why}"),
        }
    }
}

/// Something that is held for a moment from this step on: a key, or the lowest button of a pad of this kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub step: u64,
    pub of: PressOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressOf {
    Key(u8),
    Pad(Family),
    /// Its button for the menu.
    Start(Family),
    /// Its cable is pulled out.
    NoPad,
}

/// What the player holds in a step, or in a turn without one while a page of our own is open: scan codes, and the pad if there is one.
fn in_hand(presses: &[Press], step: u64) -> (Vec<u8>, Option<(controls::RealPad, Family)>) {
    const MOMENT: u64 = 6;
    let held = presses.iter().find(|p| (p.step..p.step + MOMENT).contains(&step));
    // A pad that was used stays connected.
    let pad = presses.iter().filter(|p| p.step <= step).fold(None, |pad, p| match p.of {
        PressOf::Pad(family) | PressOf::Start(family) => Some(family),
        PressOf::NoPad => None,
        PressOf::Key(_) => pad,
    });
    let pad = pad.map(|family| {
        let mut pad = controls::RealPad::default();
        match held.map(|p| p.of) {
            Some(PressOf::Pad(_)) => pad.press(controls::Part::South),
            Some(PressOf::Start(_)) => pad.press(controls::Part::Start),
            _ => {}
        }
        (pad, family)
    });
    let keys = held.and_then(|p| match p.of { PressOf::Key(key) => Some(key), PressOf::Pad(_) | PressOf::Start(_) | PressOf::NoPad => None });
    (keys.into_iter().collect(), pad)
}

/// Who plays: where games are kept, and what the menu can choose from.
pub struct Player {
    pub folder: Folder,
    /// Names of the languages in the settings, in the order in which the game counts them.
    pub languages: Vec<String>,
    /// In the order in which the game was given them.
    pub sizes: Vec<[u32; 2]>,
    /// Shows messages over the window. A test has nobody who reads them.
    pub is_there: bool,
}

/// What the player keeps, on its way to the disk.
struct Keeper {
    writer: Writer,
    place: String,
    languages: Vec<String>,
    sizes: Vec<[u32; 2]>,
    is_there: bool,
    can_write: bool,
    /// Steps until the disk is tried again.
    again_in: u32,
    /// What the player should know before they begin.
    at_first: Option<String>,
}

impl Keeper {
    /// Between two tries while nothing can be written.
    const PATIENCE: u32 = 60;

    fn new(Player { folder, languages, sizes, is_there }: Player) -> Self {
        let place = std::path::absolute(folder.root()).unwrap_or_else(|_| folder.root().to_path_buf()).display().to_string();
        let can_write = folder.takes_files();
        let at_first = can_write.as_ref().err().map(|why| {
            crate::tell!("nothing can be kept in {place}: {why}");
            format!("You can play, but your games and settings cannot be saved.\n\n{why}\n\nThey belong in the folder\n{place}")
        });
        let (can_write, at_first) = (can_write.is_ok(), at_first.filter(|_| is_there));
        Self { writer: Writer::new(folder), place, languages, sizes, is_there, can_write, again_in: Self::PATIENCE, at_first }
    }

    /// Before each step. The game does not try by itself again after it was told that it cannot.
    fn look_again(&mut self) {
        if self.can_write {
            return;
        }
        self.again_in -= 1;
        if self.again_in == 0 {
            self.writer.try_again();
            self.again_in = Self::PATIENCE;
        }
    }

    /// Gives what the player should be told, once until something can be written again.
    fn listen(&mut self, answers: Vec<Answer>) -> Option<String> {
        let mut message = None;
        for answer in answers {
            match answer {
                Answer::Kept => {}
                Answer::CanWrite(can) => self.can_write = can,
                Answer::Lost { what, why } => {
                    crate::tell!("NOT KEPT: {what}: {why}");
                    if self.can_write {
                        let place = &self.place;
                        message = Some(format!("Your game or your settings could not be saved.\n\n{why}\n\nThey belong in the folder\n{place}"));
                    }
                    (self.can_write, self.again_in) = (false, Self::PATIENCE);
                }
            }
        }
        message.filter(|_| self.is_there)
    }

    /// What of the size, full screen and widescreen is other than before.
    fn keep_screen(&self, before: &Settings, settings: &Settings) {
        self.writer.settings(screen::kept(before, settings));
    }

    /// A language that the player chose in the game. Until then none is kept, and the game asks again.
    fn choose_language(&self, number: u8, settings: &mut Settings) {
        let Some(name) = self.languages.get(usize::from(number)) else { return };
        let before = settings.language;
        match settings.set("language", name) {
            Ok(()) if settings.language != before => self.writer.settings(vec![("language".into(), name.clone())]),
            Ok(()) => {}
            Err(why) => crate::tell!("the language {name} is not in the settings: {why:?}"),
        }
    }

    /// What was chosen in the game's menu, except for what the game does itself.
    fn choose(&self, menu: &MenuSettings, settings: &mut Settings) {
        let before = settings.resolution;
        if let Some([_, lines]) = menu.screen.and_then(|i| self.sizes.get(i)) {
            settings.resolution = Resolution::Lines(*lines);
        }
        if before != settings.resolution {
            self.writer.settings(vec![("resolution".into(), settings.resolution.write())]);
        }
    }
}

/// A picture that came late, and what the time went to, in milliseconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Late {
    /// Seconds since the program began.
    pub at: f64,
    /// Since the picture before it.
    pub apart: f32,
    /// Number of the last step that it shows, counted from 1, and how many were made for it.
    pub step: u64,
    pub steps: u32,
    pub stepping: f32,
    /// Of that, what the mixer took.
    pub mixing: f32,
    pub drawing: f32,
    /// Until its time had come.
    pub waiting: f32,
    /// Commands to the graphics card, and until the screen took the picture.
    pub showing: f32,
    /// The window changed its size.
    pub resized: bool,
    /// See [`Game::about`].
    pub about: String,
}

/// So many of them are kept, the longest ones; and beyond that all that took longer than this, up to a limit for a whole day.
const LATE_KEPT: usize = 10;
const LONG: f32 = 30.0;
const MOST_KEPT: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub steps: u64,
    pub pictures: u64,
    /// What the game's own clock went on by, and how long the loop really ran. A pause that is not made up for is not in the first.
    pub game_ms: u64,
    /// Pictures per second that the screen said it has.
    pub screen_hz: f32,
    pub seconds: f64,
    /// Milliseconds from each picture to the next.
    pub apart: Times,
    /// Milliseconds of work for each picture, without the waiting: steps, list, and the commands for the graphics card.
    pub work: Times,
    /// Milliseconds before each level for its textures and sounds. They are in none of the times above.
    pub loading: Vec<f32>,
    /// Pictures that came more than half a step too late, the longest first.
    pub late: Vec<Late>,
}

/// Of the mixer when nothing is heard.
const SILENT_RATE: u32 = 48000;

fn sound_output(sound: Sound, settings: &Settings) -> Box<dyn AudioOutput> {
    let device = || {
        if settings.coarse_mixing { Sdl3Output::open_default_at(original::RATE) } else { Sdl3Output::open_default() }
    };
    if sound == Sound::Device {
        match device() {
            Ok(output) => return Box::new(output),
            // A machine without sound still plays.
            Err(e) => crate::tell!("no sound: {e:?}"),
        }
    }
    Box::new(NullOutput::new(SILENT_RATE, 2))
}

/// Between two looks at a window without the focus.
const HALTED: Duration = Duration::from_millis(30);
/// So long after its last change the window has the size it keeps.
const SETTLED: Duration = Duration::from_millis(500);

/// A window that is minimised has no place for a picture on Windows, and a locked screen or a driver that starts anew has none for a
/// moment. That is no reason to end a game; only if it lasts while somebody plays, nothing will come any more.
#[derive(Default)]
struct Blind {
    since: Option<Instant>,
}

impl Blind {
    const MOST: Duration = Duration::from_secs(10);
    const BETWEEN_TRIES: Duration = Duration::from_millis(30);

    /// What came of a picture. `Ok(false)`: it was not shown, and the game may go on.
    fn note(&mut self, shown: Result<(), String>, now: Instant, is_played: bool) -> Result<bool, String> {
        let Err(why) = shown else {
            if self.since.take().is_some() {
                crate::tell!("pictures can be shown again");
            }
            return Ok(true);
        };
        if self.since.is_none() {
            crate::tell!("the picture is not shown: {why}");
        }
        // While nobody plays no time counts.
        let since = self.since.filter(|_| is_played).unwrap_or(now);
        self.since = Some(since);
        if now - since > Self::MOST { Err(why) } else { Ok(false) }
    }

    /// With `keeps` the picture comes back.
    fn show(&mut self, presenter: &mut Presenter, renderer: &mut GameRenderer, is_played: bool, keeps: bool) -> Result<(bool, Option<Image>), String> {
        let shown = presenter.present(&mut renderer.inner, keeps);
        if shown.is_err() {
            // Else its lists would grow with every picture.
            renderer.inner.end_frame();
            std::thread::sleep(Self::BETWEEN_TRIES);
        }
        let (shown, image) = match shown {
            Ok(image) => (Ok(()), image),
            Err(why) => (Err(why), None),
        };
        Ok((self.note(shown, Instant::now(), is_played)?, image))
    }
}

/// Which graphics card draws, and with which driver: the first question when a player reports something. A slow one that is no card at all
/// says so.
pub fn adapter(gpu: &Gpu) -> String {
    let about = &gpu.info;
    let driver = [&about.driver, &about.driver_info].map(|t| t.trim()).into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
    format!("the graphics card is {} ({:?}, {:?}), driver {}", about.name, about.device_type, about.backend, if driver.is_empty() { "unknown" } else { &driver })
}

/// Notes the screen of the window, and gives how long a picture usually lasts there, in milliseconds.
fn usual_time(clock: &Clock, done: &mut Summary, window: &Window) -> f32 {
    done.screen_hz = window.refresh_rate();
    let (w, h) = window.size();
    crate::tell!("the window is on {}, {:.2} pictures a second, {w} x {h} pixels", window.screen_name(), done.screen_hz);
    let screen = if done.screen_hz > 0.0 { done.screen_hz } else { 60.0 };
    1000.0 / clock.pictures_per_second().map_or(screen, |held| held.min(screen))
}

/// Puts the textures and sounds of a level in the place of those of the last one.
fn take_over(
    assets: &Assets,
    gpu: &Gpu,
    window: (u32, u32),
    renderer: &mut GameRenderer,
    titles: &mut Titles,
    signs: &mut Signs,
    voices: &mut Voices,
) -> Result<(), String> {
    renderer.unload_all();
    titles.forget();
    voices.unload_all();
    signs.prepare(assets);
    for (id, texture) in &assets.textures {
        let title = titles.instead_of(*id, texture, window.1);
        renderer.load(gpu, *id, title.as_ref().or(signs.instead_of(*id)).unwrap_or(texture))?;
    }
    assets.sounds.iter().try_for_each(|(id, sound)| voices.load(*id, sound))?;
    renderer.prepare(gpu, window);
    Ok(())
}

/// So long the pad shows how strong a chosen strength is.
const SAMPLE: Duration = Duration::from_millis(500);

/// The game knows nothing of the sound of our own lines in its menu.
fn without_ours(mut report: VoiceReport) -> VoiceReport {
    report.ended.retain(|v| *v != OWN_VOICE);
    report
}

/// For the log: what a player sees may be drawn at another size than their window has.
fn say_size(settings: &Settings, monitor: [u32; 2], window: (u32, u32)) {
    let (w, h) = picture_size(window, &screen::drawn(settings, monitor));
    crate::tell!("drawn at {w} x {h}, on a screen of {} x {}", monitor[0], monitor[1]);
}

/// So begins the error of [`run`] if it was the game that ended, and not the window, the card or the sound.
pub const CANNOT_GO_ON: &str = "the game cannot go on";

/// Runs the game in a window until it ends, the window is closed, or `most_pictures` were shown.
pub fn run(
    game: &mut dyn Game,
    settings: &mut Settings,
    size: (u32, u32),
    backend: Backend,
    sound: Sound,
    extras: Extras,
) -> Result<Summary, String> {
    let Extras { most_pictures, player, mut record, runs_on, presses, mut shots, mut ahead } = extras;
    // The window is made here on the caller's thread and outlives the presenter: locals are dropped in reverse order.
    let (mut window, handles) = unsafe { Window::open(size, settings.fullscreen)? };
    let (w, h) = window.size();
    let mut presenter =
        unsafe { Presenter::new(backend, handles, w, h, settings.wait_for_screen, &GpuOptions::default())? };
    crate::tell!("{}", adapter(&presenter.gpu));
    let mut renderer = GameRenderer::new(&presenter.gpu, presenter.format(), &screen::drawn(settings, window.screen_size()))?;

    let mut output = sound_output(sound, settings);
    let (mut voices, mixer) = Voices::new(settings, output.format().sample_rate);
    if let Err(e) = output.start(mixer) {
        // SDL says only here that there is no device. A machine without sound still plays.
        crate::tell!("no sound: {e:?}");
        output = Box::new(NullOutput::new(SILENT_RATE, 2));
        let (silent, mixer) = Voices::new(settings, SILENT_RATE);
        voices = silent;
        output.start(mixer).map_err(|e| format!("sound: {e:?}"))?;
    }

    let has_language = settings.language.is_some();
    let mut keeper = player.map(Keeper::new);
    if let Some(message) = keeper.as_mut().and_then(|k| k.at_first.take()) {
        window.tell(&message);
    }
    let mut clock = Clock::new(settings.step_length, settings.frame_rate, window.refresh_rate());
    let begin = Instant::now();
    let mut next_picture = begin;
    let mut list = DrawList::default();
    let mut pad_memory = controls::PadMemory::default();
    let (mut layout, problems) = controls::Layout::of(settings);
    problems.iter().for_each(|why| crate::tell!("the chosen buttons do not count, {why}"));
    let mut own_buttons = OwnButtons::default();
    // The player has just chosen how strongly it vibrates, and feels it.
    let mut sample: Option<Instant> = None;
    let mut told = Told::default();
    let mut pad_watch = controls::PadWatch::default();
    let mut asked = false;
    let mut hold = Hold::default();
    let mut dim = Dim::default();
    let mut prompts = Prompts::new(settings);
    let mut titles = Titles::new(settings);
    let mut signs = Signs::new(settings);
    let mut done = Summary { screen_hz: window.refresh_rate(), ..Summary::default() };
    let mut shown: Option<Instant> = None;
    let mut is_halted = false;
    // By a page of our own.
    let mut is_held = false;
    // Turns without a step for that, so far.
    let mut held_turns = 0;
    let mut resized: Option<Instant> = None;
    let mut usual = usual_time(&clock, &mut done, &window);
    crate::tell!("waits for the screen: {}", if settings.wait_for_screen { "yes" } else { "no" });
    let mut broken = None;
    let mut blind = Blind::default();
    let mut adapts = Adapts::default();
    'playing: while most_pictures.is_none_or(|most| done.pictures < most) {
        let started = Instant::now();
        let events = window.poll();
        if events.close {
            break;
        }
        if events.switch_fullscreen {
            let before = settings.clone();
            settings.fullscreen = !window.is_fullscreen();
            window.set_fullscreen(settings.fullscreen)?;
            keeper.iter().for_each(|k| k.keep_screen(&before, settings));
        }
        // The first of these events only says where the window is; then nothing changes.
        if events.other_screen && window.refresh_rate() != done.screen_hz {
            clock.change_screen(window.refresh_rate());
            renderer.change_settings(&screen::drawn(settings, window.screen_size()));
            usual = usual_time(&clock, &mut done, &window);
        }
        if events.resized || events.switch_fullscreen {
            let (w, h) = window.size();
            presenter.resize(w, h);
            resized = Some(started);
        }
        // While a player pulls at its edge it has another size in every picture; the last one is worth a line.
        if resized.is_some_and(|at| at.elapsed() > SETTLED) {
            resized = None;
            let (w, h) = window.size();
            crate::tell!("the window now has {w} x {h} pixels");
            say_size(settings, window.screen_size(), (w, h));
            if let Some((id, title)) = titles.fit(h) {
                renderer.load(&presenter.gpu, id, &title)?;
            }
        }

        if let Some(has_focus) = events.focus.filter(|_| !runs_on) {
            is_halted = !has_focus;
            let what = if is_halted { "another window has the focus: the game halts" } else { "the game goes on" };
            crate::tell!("{:.2} s, step {}: {what}", begin.elapsed().as_secs_f64(), done.steps);
            voices.halt(is_halted);
            window.show_halted(is_halted);
            // No time has passed for the game.
            clock.resume();
        }
        if is_halted {
            hold.halt();
            window.vibrate([0.0; 2]);
            // The last picture stays; it is drawn again in case the window has changed.
            if !window.is_minimized() {
                renderer.draw(&presenter.gpu, &list, presenter.size());
                blind.show(&mut presenter, &mut renderer, false, false)?;
            }
            shown = None;
            std::thread::sleep(HALTED);
            continue;
        }

        let mut mixing = 0.0;
        let turn = clock.turn(begin.elapsed().as_secs_f64());
        for _ in 0..turn.steps {
            let mut input = StepInput::default();
            let (mut keys, mut pad) = (window.take_keys(settings.short_presses), window.pad().map(|pad| (pad, window.pad_family())));
            if !presses.is_empty() {
                (keys, pad) = in_hand(&presses, done.steps + held_turns);
            }
            prompts.note(&keys, pad.as_ref().map(|(pad, family)| (pad, *family)));
            let now = begin.elapsed().as_secs_f64();
            if hold.waits(now, game.loading(), settings.loading_picture_seconds.0.into(), &mut keys, pad.as_mut().map(|(pad, _)| pad)) {
                continue;
            }
            if ahead.as_mut().is_some_and(|ahead| ahead.waits(game.next_level())) {
                continue;
            }
            if let Some((seconds, by_press)) = hold.ended() {
                crate::tell!("the picture before the level was there for {seconds:.2} s{}", if by_press { ", until a press" } else { "" });
            }
            let mut raw = pad.map(|(pad, _)| pad);
            // While the player is asked for a button, nobody else hears one.
            if let Some(has_changed) = own_buttons.listen(&keys, raw.as_ref(), &mut layout) {
                if has_changed {
                    let lines = own_buttons::keep(&layout, settings);
                    keeper.iter().for_each(|k| k.writer.settings(lines.clone()));
                }
                keys.clear();
                raw = raw.map(|_| controls::RealPad::default());
            }
            keys.iter().for_each(|key| input.press_key(layout.key(*key)));
            // The game hears a key, so it is in the recorded play like any other.
            let asks = settings.pause_without_pad && pad_watch.presses(raw.is_some(), prompts.held().is_some(), game.is_played());
            if asks {
                input.press_key(controls::key::ESCAPE);
            }
            if asks && !std::mem::replace(&mut asked, asks) {
                crate::tell!("step {}: the pad is gone, so the menu is opened", done.steps + 1);
            }
            asked = asks;
            if let Some(mut pad) = raw {
                if !game.can_pause() {
                    pad.release(controls::Part::Start);
                }
                controls::apply_pad(&mut input, &pad, &mut pad_memory, &layout, settings.stick_rest, settings.stick_camera);
            }
            let mut own = Own { saves_after_level: settings.save_after_level && keeper.is_some(), ..Own::default() };
            if settings.own_settings_page || settings.continue_line || settings.pause_on_plates {
                let inner = own_buttons.page();
                let rows = settings.own_settings_page.then(|| match inner {
                    Some(_) => own_buttons.rows(&layout, prompts.held().unwrap_or(Family::Xbox), key_name),
                    None => own_settings::rows(settings),
                });
                let line = if game.can_continue() { MenuLine::Ready { begins: true } } else { MenuLine::Faint };
                let menu = OwnMenu { rows: rows.as_deref(), inner, continues: Some(line).filter(|_| settings.continue_line), on_plates: settings.pause_on_plates };
                let (wish, sounds) = game.hear_menu(&mut input, &menu);
                own.continues = wish == Some(MenuWish::Continue);
                own.leaves_map = wish == Some(MenuWish::LeaveMap);
                if wish == Some(MenuWish::Outer) {
                    own_buttons.close();
                }
                if let Some(MenuWish::Change { row, more }) = wish {
                    if own_buttons.take(row, &mut layout) {
                        // A changed one is kept when the press comes; this is for the row that brings the usual ones back.
                        let lines = own_buttons::keep(&layout, settings);
                        keeper.iter().for_each(|k| k.writer.settings(lines.clone()));
                    } else {
                        own_settings::change(settings, row, more);
                        if row == MenuRow::Vibration {
                            sample = Some(Instant::now());
                        }
                        voices.change_settings(settings);
                        prompts.turn(settings.button_pictures);
                        keeper.iter().for_each(|k| k.writer.settings(vec![own_settings::kept(settings, row)]));
                    }
                }
                voices.step(&sounds).iter().for_each(|problem| crate::tell!("sound: {problem:?}"));
                let was_held = std::mem::replace(&mut is_held, game.is_held());
                if is_held != was_held {
                    crate::tell!("{:.2} s, step {}: {}", begin.elapsed().as_secs_f64(), done.steps, if is_held { "our page halts the game" } else { "the game goes on" });
                    // The sound of the cursor is ours.
                    voices.hold(is_held.then_some(OWN_VOICE));
                    // No time has passed for the game.
                    clock.resume();
                }
                if is_held {
                    held_turns += 1;
                    continue;
                }
            }
            // After the menu: a press that was for one of its lines is no jump.
            if settings.early_jump {
                game.hear_jump(&mut input);
            }
            if settings.passes_language_page && has_language {
                game.hear_language_page(&mut input);
            }
            let step = clock.step();
            keeper.iter_mut().for_each(Keeper::look_again);
            let cause = StepCause {
                input,
                step_ms: step.milliseconds,
                picture: step.picture,
                lost_ms: step.lost,
                voices: without_ours(voices.report()),
                now: keep::now(),
                can_write: keeper.as_ref().is_none_or(|k| k.can_write),
                own,
            };
            if let Some(recorder) = &mut record {
                if let Err(why) = recorder.note(&cause, raw) {
                    crate::tell!("the play is not recorded any more: {why}");
                    record = None;
                }
            }
            let stepped = game.step(&cause);
            done.steps += 1;
            told.note(game.felt(), prompts.is_pad_in_use() && settings.vibration.gain() > 0.0, settings.vibration.gain(), window.commands());
            done.game_ms += u64::from(step.milliseconds);
            if let Some(assets) = &stepped.assets {
                let loading = Instant::now();
                take_over(assets, &presenter.gpu, presenter.size(), &mut renderer, &mut titles, &mut signs, &mut voices)?;
                prompts.new_level(assets);
                adapts.new_level();
                done.loading.push(loading.elapsed().as_secs_f32() * 1000.0);
                shown = None;
                // Loading is no time the game has to make up for.
                clock.resume();
            }
            for (id, texture) in &stepped.pictures {
                let title = titles.instead_of(*id, texture, presenter.size().1);
                renderer.load(&presenter.gpu, *id, title.as_ref().unwrap_or(texture))?;
            }
            for (id, sound) in &stepped.sounds {
                voices.load(*id, sound)?;
            }
            if let (Some(keeper), Some(menu)) = (&keeper, &stepped.settings) {
                keeper.choose(menu, settings);
                renderer.change_settings(&screen::drawn(settings, window.screen_size()));
            }
            if let (Some(keeper), Some(number)) = (&keeper, stepped.chosen_language) {
                keeper.choose_language(number, settings);
            }
            if let Some(wish) = stepped.screen_wish {
                let before = settings.clone();
                screen::carry_out(wish, settings, window.screen_size());
                if settings.fullscreen != window.is_fullscreen() {
                    window.set_fullscreen(settings.fullscreen)?;
                }
                renderer.change_settings(&screen::drawn(settings, window.screen_size()));
                say_size(settings, window.screen_size(), presenter.size());
                keeper.iter().for_each(|k| k.keep_screen(&before, settings));
                shown = None;
            }
            if let Some(keeper) = &mut keeper {
                stepped.files.iter().for_each(|change| keeper.writer.change(change.clone()));
                let answers = keeper.writer.answers();
                if let Some(message) = keeper.listen(answers) {
                    window.tell(&message);
                    // Reading is no time the game has to make up for.
                    clock.resume();
                    shown = None;
                }
            }
            for note in &stepped.notes {
                crate::tell!("game: {note}");
                if let Some(Err(why)) = record.as_mut().map(|r| r.say(note)) {
                    crate::tell!("the play is not recorded any more: {why}");
                    record = None;
                }
            }
            let before = Instant::now();
            for problem in voices.step(&stepped.voices) {
                crate::tell!("sound: {problem:?}");
            }
            mixing += before.elapsed().as_secs_f32() * 1000.0;
            if stepped.end {
                broken = stepped.broken;
                break 'playing;
            }
            if stepped.assets.is_some() {
                break;
            }
        }

        let vibrates = prompts.is_pad_in_use() && !is_held;
        sample = sample.filter(|since| since.elapsed() < SAMPLE);
        let motors = if sample.is_some() { [1.0; 2] } else if vibrates { game.vibration() } else { [0.0; 2] };
        window.vibrate(motors.map(|m| m * settings.vibration.gain()));
        let stepped = Instant::now();
        list.clear();
        if settings.own_screen_page {
            let (monitor, size) = (window.screen_size(), presenter.size());
            list.screen_state = Some(screen::state(settings, monitor, picture_size(size, &screen::drawn(settings, monitor))));
        }
        crate::wish(&mut list, settings);
        list.loading = hold.share(begin.elapsed().as_secs_f64(), settings.loading_picture_seconds.0.into());
        let may_flash = settings.quick_loading_dark && settings.loading_picture_seconds.0 == 0;
        list.loading_darkness = dim.darkness(begin.elapsed().as_secs_f64(), may_flash && game.is_loading());
        list.buttons = prompts.show(&presenter.gpu, &mut renderer, &layout);
        game.draw(if game.is_held() { 1.0 } else { turn.blend }, &mut list);
        renderer.draw(&presenter.gpu, &list, presenter.size());
        let drawn = Instant::now();
        done.work.note((drawn - started).as_secs_f32() * 1000.0);
        if let Some(rate) = clock.pictures_per_second() {
            next_picture = (next_picture + Duration::from_secs_f64(1.0 / f64::from(rate))).max(Instant::now());
            crate::clock::wait_until(next_picture);
        }
        let waited = Instant::now();
        let shot = shots.as_mut().and_then(|s| s.due(done.steps));
        let (is_shown, image) = blind.show(&mut presenter, &mut renderer, !window.is_minimized(), shot.is_some())?;
        if let (Some(shots), Some(step), Some(image)) = (&shots, shot, &image) {
            shots.keep(step, image);
        }
        if !is_shown {
            shown = None;
            continue;
        }
        done.pictures += 1;
        let now = Instant::now();
        if let Some(before) = shown.replace(now) {
            let ms = |from: Instant, to: Instant| (to - from).as_secs_f32() * 1000.0;
            let apart = ms(before, now);
            done.apart.note(apart);
            if settings.smaller_when_slow && settings.drawn_resolution() == Resolution::Window {
                // No more than the screen shows, if the game waits for it.
                let screen = Some(window.refresh_rate()).filter(|rate| settings.wait_for_screen && *rate > 0.0);
                let wanted = clock.pictures_per_second().into_iter().chain(screen).reduce(f32::min);
                let shown = Shown { seconds: apart / 1000.0, prepared: (drawn - started).as_secs_f32(), most: wanted, is_played: game.is_in_hand() && !game.is_loading() && !window.is_minimized() };
                if adapts.note(shown) {
                    let (at, rate, part) = ((now - begin).as_secs_f64(), adapts.rate(), adapts.size() * 100.0);
                    crate::tell!("{at:.2} s, step {}: weak graphics: {rate:.1} pictures a second; from now on pictures are drawn at {part:.0} % of the window's height", done.steps);
                }
                if let Some(after) = adapts.came_of_it() {
                    let (at, longest) = ((now - begin).as_secs_f64(), after.longest * 1000.0);
                    crate::tell!("{at:.2} s, step {}: weak graphics: since then {:.1} pictures a second, the longest took {longest:.1} ms", done.steps, after.rate());
                }
            } else {
                adapts = Adapts::default();
            }
            renderer.part = adapts.size();
            if apart > usual + 500.0 / 60.0 {
                done.late.push(Late {
                    at: (now - begin).as_secs_f64(),
                    apart,
                    step: done.steps,
                    steps: turn.steps,
                    stepping: ms(started, stepped),
                    mixing,
                    drawing: ms(stepped, drawn),
                    waiting: ms(drawn, waited),
                    showing: ms(waited, now),
                    resized: events.resized || events.switch_fullscreen,
                    about: game.about(turn.steps),
                });
                done.late.sort_by(|a, b| b.apart.total_cmp(&a.apart));
                let long = done.late.partition_point(|l| l.apart > LONG);
                done.late.truncate(long.clamp(LATE_KEPT, MOST_KEPT));
            }
        }
    }
    if let (Some(keeper), None) = (&keeper, &broken) {
        // Without a picture and without a sound, and no part of the play that is recorded: the player has already gone.
        let begin = Instant::now();
        let own = Own { saves_after_level: settings.save_after_level, ..Own::default() };
        let cause = StepCause {
            input: StepInput::default(),
            step_ms: 16,
            picture: 1.0 / 60.0,
            lost_ms: 0,
            voices: VoiceReport::default(),
            now: keep::now(),
            can_write: keeper.can_write,
            own,
        };
        let files = game.finish(&cause);
        if !files.is_empty() {
            crate::tell!("the game was kept as the window was closed, after {:.0} ms", begin.elapsed().as_secs_f32() * 1000.0);
        }
        files.into_iter().for_each(|change| keeper.writer.change(change));
    }
    if let Some(mut keeper) = keeper {
        let answers = keeper.writer.end();
        if let Some(message) = keeper.listen(answers) {
            window.tell(&message);
        }
    }
    if let Some(Err(why)) = record.map(Recorder::end) {
        crate::tell!("the end of the play is not recorded: {why}");
    }
    done.seconds = begin.elapsed().as_secs_f64();
    window.vibrate([0.0; 2]);
    told.summary().iter().chain(&window.about_motors()).for_each(|line| crate::tell!("{line}"));
    output.stop();
    broken.map_or(Ok(done), |why| Err(format!("{CANNOT_GO_ON}: {why}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_without_a_picture_ends_the_game_only_if_somebody_waits_for_it() {
        let mut blind = Blind::default();
        let begin = Instant::now();
        let at = |seconds: u64| begin + Duration::from_secs(seconds);
        const WHY: &str = "no surface";
        let lost = || Err(WHY.to_string());
        assert_eq!(blind.note(Ok(()), at(0), true), Ok(true));
        // An hour in the bar at the bottom.
        assert_eq!(blind.note(lost(), at(1), false), Ok(false));
        assert_eq!(blind.note(lost(), at(3600), false), Ok(false));
        assert_eq!(blind.note(lost(), at(3609), true), Ok(false));
        assert_eq!(blind.note(Ok(()), at(3610), true), Ok(true));
        assert_eq!(blind.note(lost(), at(3611), true), Ok(false), "counted anew");
        assert_eq!(blind.note(lost(), at(3621), true), Ok(false));
        assert_eq!(blind.note(lost(), at(3622), true), Err(WHY.to_string()));
    }

    #[test]
    fn a_language_is_kept_when_the_player_has_chosen_it() {
        let root = std::env::temp_dir().join(format!("reduckburg-language-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let kept = |play: &dyn Fn(&Keeper, &mut Settings)| {
            let languages = ["english", "french"].map(String::from).to_vec();
            let mut settings = Settings::new(duck_settings::Preset::Modern);
            let mut keeper = Keeper::new(Player { folder: Folder::new(root.clone()), languages, sizes: vec![[640, 480]], is_there: false });
            play(&keeper, &mut settings);
            assert!(keeper.writer.end().iter().all(|a| *a == Answer::Kept));
            (settings.language.map(|l| l.write()), keep::Folder::new(root.clone()).read_settings().unwrap())
        };
        // The game tells what is set in its first step, before anybody was asked.
        let told = MenuSettings { brightness: 0.5, language: 0, screen: None };
        assert_eq!(kept(&|keeper, settings| keeper.choose(&told, settings)), (None, String::new()));
        assert_eq!(kept(&|keeper, settings| keeper.choose_language(0, settings)), (Some("english".into()), "language = english\n".into()));
        assert_eq!(kept(&|keeper, settings| keeper.choose_language(1, settings)), (Some("french".into()), "language = french\n".into()));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
