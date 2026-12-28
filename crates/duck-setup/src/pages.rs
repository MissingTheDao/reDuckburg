//! The pages, what stands on them and where they lead. Nothing here knows of a window or of how it is drawn.

use crate::disc::{Discs, Fault, Place, Trouble};
use crate::words::{self, is_offered, is_spoken, Words, OFFERED};
use crate::work::{Good, News, Worker};
use crate::Done;
use duck_settings::Preset;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The pages are laid out for a picture of this size. A wider window shows more beside it.
pub const SIZE: [f32; 2] = [640.0, 480.0];

/// Left, top, width, height.
pub type Rect = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
}

/// What the player does, whatever they do it with.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Press(Press),
    Point([f32; 2]),
    Click([f32; 2]),
    /// Chosen in the system's window, or dropped on ours.
    Path(PathBuf),
    /// The system could not open its window.
    NoDialog,
}

/// What a page wants from the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    PickImage,
    PickFolder,
    /// In the system's own program for it: the player looks through a list before they send it.
    ShowFile(PathBuf),
    End(Option<Done>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Language(u8),
    Next,
    Back,
    Quit,
    Drive(usize),
    PickImage,
    PickFolder,
    Search,
    AnotherDisc,
    Copy,
    Stop,
    Keep,
    CopyAnew,
    TryAgain,
    MakeList,
    ShowList,
    Look(Preset),
    Play,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub act: Act,
    pub label: String,
    pub rect: Rect,
    /// The language that is chosen now.
    pub is_marked: bool,
    /// A sentence below the label and a picture above it, for a look.
    pub about: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    /// Where the setup begins. If the game's files are there already, it says so, and leads past the pages of the disc.
    Welcome,
    Disc,
    Looking,
    Found,
    Copying,
    /// The whole disc is read, for a list that the player can send to us.
    Reading,
    Stopping,
    /// The list is written, or could not be.
    List,
    Trouble(Trouble),
    Look,
    Done,
}

/// All that is to be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub heading: &'static str,
    /// The logo stands in the place of the heading.
    pub has_logo: bool,
    pub text: String,
    pub text_rect: Rect,
    /// From 0 to 1.
    pub bar: Option<f32>,
    pub buttons: Vec<Button>,
    pub selected: usize,
    /// Whether the key for going back does something here.
    pub goes_back: bool,
}

pub struct Setup<D: Discs> {
    worker: Worker<D>,
    /// Where the files go.
    game: PathBuf,
    /// Whether they are there, whole.
    is_there: bool,
    saves: PathBuf,
    language: u8,
    /// See [`Setup::take_as_given`].
    is_given: bool,
    page: Page,
    since: Instant,
    selected: usize,
    /// Until the player does something, a better first choice may take the place of another.
    is_untouched: bool,
    drives: Option<Vec<Place>>,
    /// What was looked at last.
    place: Option<PathBuf>,
    good: Option<Good<D::Found>>,
    /// The list of a disc, if it could be written.
    list: Option<PathBuf>,
    /// Why there is to be a list. It is shown again if there is none.
    cause: Option<Trouble>,
    preset: Preset,
}

/// Puts something in the place of each `{name}`.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        // What is put in is not looked at again: a file may be called "{why}".
        match after.split_once('}').and_then(|(name, after)| Some((values.iter().find(|v| v.0 == name)?.1, after))) {
            Some((value, after)) => {
                out.push_str(value);
                rest = after;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out + rest
}

/// Rounded up: nobody shall make too little room.
pub fn size(bytes: u64) -> String {
    const MEGABYTE: u64 = 1_000_000;
    format!("{} MB", bytes.div_ceil(MEGABYTE))
}

/// Names come from a disc and from the system, and may hold anything.
fn clean(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn shown(path: &Path) -> String {
    clean(&path.to_string_lossy())
}

fn centre([left, top, width, height]: Rect) -> [f32; 2] {
    [left + width / 2.0, top + height / 2.0]
}

fn holds([left, top, width, height]: Rect, [x, y]: [f32; 2]) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

/// The next button in a direction: near counts, and in line counts more.
fn next(buttons: &[Button], from: usize, press: Press) -> Option<usize> {
    let [x, y] = centre(buttons.get(from)?.rect);
    let far = |button: &Button| {
        let [there_x, there_y] = centre(button.rect);
        let (right, down) = (there_x - x, there_y - y);
        let (along, beside) = match press {
            Press::Up => (-down, right),
            Press::Down => (down, right),
            Press::Left => (-right, down),
            Press::Right => (right, down),
            Press::Confirm | Press::Back => return None,
        };
        (along > 1.0).then(|| along + 3.0 * beside.abs())
    };
    let all = buttons.iter().enumerate().filter_map(|(i, b)| Some((i, far(b)?)));
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

/// Two presses that follow each other faster are one that was meant for the page before.
const TWICE: Duration = Duration::from_millis(500);
/// Whoever stops waits so long before the setup offers to quit.
const HANGS: Duration = Duration::from_secs(3);

const TEXT_LEFT: f32 = 70.0;
const TEXT_TOP: f32 = 96.0;
/// Below it stands what the keys do.
const BOTTOM: f32 = 432.0;

impl<D: Discs> Setup<D> {
    pub fn new(discs: D, game: PathBuf, saves: PathBuf, language: u8) -> Self {
        let language = if is_offered(language) { language } else { 0 };
        let is_there = discs.is_whole(&game);
        let mut setup = Self {
            worker: Worker::new(discs),
            game,
            is_there,
            saves,
            language,
            is_given: false,
            page: Page::Welcome,
            since: Instant::now(),
            selected: 0,
            is_untouched: true,
            drives: None,
            place: None,
            good: None,
            list: None,
            cause: None,
            preset: Preset::Modern,
        };
        setup.go(Page::Welcome);
        // While the player reads the first page.
        setup.worker.search();
        setup
    }

    /// The look that is chosen beforehand, where the player has one already. Whoever only wants another language keeps it.
    pub fn preferring(mut self, preset: Option<Preset>) -> Self {
        self.preset = preset.unwrap_or(self.preset);
        self
    }

    /// The files are in a folder that the player named. It is not ours, so nothing is ever copied there.
    pub fn take_as_given(&mut self) {
        (self.is_given, self.is_there) = (true, true);
        self.select_first();
    }

    pub fn is_searching(&self) -> bool {
        self.drives.is_none()
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn discs(&self) -> Arc<D> {
        self.worker.discs()
    }

    /// Where the game's own menu can be read from now, to stand behind the pages.
    pub fn menu(&self) -> Option<Place> {
        let is_at_work = matches!(self.page, Page::Copying | Page::Stopping);
        if self.is_there {
            // While these files are exchanged for new ones nobody else may have one of them open.
            return Some(Place::Folder(self.game.clone())).filter(|_| !is_at_work);
        }
        let place = &self.good.as_ref()?.place;
        // A drive reads one thing at a time, and the copy matters more.
        Some(place.clone()).filter(|p| matches!(p, Place::Image(_)) || !is_at_work)
    }

    /// The page for the log: with the disc, the number of files and the reason of a fault, but without the player's folders.
    pub fn step(&self) -> String {
        match &self.page {
            Page::Trouble(Trouble::Unknown { .. }) => "Trouble(Unknown)".into(),
            Page::Trouble(Trouble::Incomplete { edition, wrong }) => format!("Trouble(Incomplete), {} files of {edition}", wrong.len()),
            Page::Trouble(Trouble::Write { file, fault }) => {
                let name = Path::new(file).file_name().map_or("a file".into(), |n| n.to_string_lossy());
                format!("Trouble(Write), {name}: {fault:?}")
            }
            Page::Found => {
                let about = self.good.as_ref().map(|g| &g.about);
                about.map_or("Found".into(), |a| format!("Found, {}, {} files, {}", a.edition, a.files, size(a.bytes)))
            }
            Page::Done => format!("Done, {:?}", self.preset),
            page => format!("{page:?}"),
        }
    }

    /// The last line for the log if the player leaves without playing. Without it such a log looks like that of a crash.
    pub fn closed(&self) -> String {
        format!("closed on {}", self.step())
    }

    pub fn words(&self) -> &'static Words {
        words::of(self.language)
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.since = Instant::now();
        self.is_untouched = true;
        self.select_first();
    }

    fn select(&mut self, act: Act) {
        self.selected = self.buttons().iter().position(|b| b.act == act).unwrap_or(0);
    }

    fn select_first(&mut self) {
        match self.page {
            Page::Welcome => self.select(if self.is_there { Act::Keep } else { Act::Next }),
            Page::Look => self.select(Act::Look(self.preset)),
            _ => self.selected = 0,
        }
    }

    fn search(&mut self) {
        self.drives = None;
        self.is_untouched = true;
        self.worker.search();
    }

    fn look_at(&mut self, path: PathBuf) {
        self.good = None;
        self.place = Some(path.clone());
        let begins = self.worker.look_at(path);
        self.go(if begins { Page::Looking } else { Page::Trouble(no_thread()) });
    }

    fn copy(&mut self) {
        let Some(good) = &self.good else { return self.go(Page::Disc) };
        let begins = self.worker.copy(good, self.game.clone());
        self.go(if begins { Page::Copying } else { Page::Trouble(no_thread()) });
    }

    fn make_list(&mut self) {
        let (Page::Trouble(trouble), Some(place)) = (&self.page, self.place.clone()) else { return };
        self.cause = Some(trouble.clone());
        let begins = self.worker.list(place);
        self.go(if begins { Page::Reading } else { Page::Trouble(no_thread()) });
    }

    /// `None`: the player did not want to wait. Then there is still the short list of an unknown edition, without sums.
    fn note_list(&mut self, list: Option<String>) {
        let cause = self.cause.take();
        let short = match &cause {
            Some(Trouble::Unknown { report }) => Some(report.clone()),
            _ => None,
        };
        match (list.or(short), cause) {
            (Some(text), _) => {
                self.list = write_list(&self.game, &text);
                self.go(Page::List);
            }
            (None, Some(trouble)) => self.go(Page::Trouble(trouble)),
            (None, None) => self.go(Page::Disc),
        }
    }

    /// Between two pictures: what the threads have to say.
    pub fn look_after(&mut self) {
        while let Some(news) = self.worker.news() {
            match news {
                Ok(News::Drives(drives)) => self.note_drives(drives),
                Ok(News::Looked { place, result }) => match result {
                    // Somebody went back meanwhile.
                    _ if self.page != Page::Looking => {}
                    Ok(good) => {
                        self.good = Some(good);
                        self.go(Page::Found);
                    }
                    Err(trouble) => {
                        self.place = Some(place.path().to_path_buf());
                        self.go(Page::Trouble(trouble));
                    }
                },
                Ok(News::Copied(Ok(()))) => {
                    self.is_there = true;
                    self.go(Page::Look);
                }
                // Whoever stopped sees what they stopped, and can begin again.
                Ok(News::Copied(Err(Trouble::Stopped))) => self.go(Page::Found),
                Ok(News::Listed(Ok(list))) => self.note_list(list),
                Ok(News::Copied(Err(trouble)) | News::Listed(Err(trouble))) => self.go(Page::Trouble(trouble)),
                // Somebody went back meanwhile.
                Err(_) if !(self.is_busy() || self.page == Page::Looking) => {}
                Err(trouble) => self.go(Page::Trouble(trouble)),
            }
        }
    }

    fn note_drives(&mut self, drives: Vec<Place>) {
        let before = self.buttons().get(self.selected).map(|b| b.act);
        self.drives = Some(drives);
        if self.page != Page::Disc {
            return;
        }
        match before.filter(|_| !self.is_untouched) {
            Some(act) => self.select(act),
            None => self.select_first(),
        }
    }

    /// Something is read or written that is not to be left half done.
    pub fn is_busy(&self) -> bool {
        matches!(self.page, Page::Copying | Page::Reading | Page::Stopping)
    }

    pub fn hear(&mut self, heard: Heard) -> Option<Wish> {
        match heard {
            Heard::Press(Press::Back) => {
                let back = self.back()?;
                self.carry_out(back)
            }
            // Whoever pressed twice meant the page before, and would stop at once what has just begun.
            Heard::Press(Press::Confirm) if matches!(self.page, Page::Looking | Page::Copying | Page::Reading) && self.since.elapsed() < TWICE => None,
            Heard::Press(Press::Confirm) => {
                let act = self.buttons().get(self.selected)?.act;
                self.carry_out(act)
            }
            Heard::Press(press) => {
                self.is_untouched = false;
                self.selected = next(&self.buttons(), self.selected, press).unwrap_or(self.selected);
                None
            }
            Heard::Point(at) => {
                if let Some(i) = self.buttons().iter().position(|b| holds(b.rect, at)) {
                    self.is_untouched = false;
                    self.selected = i;
                }
                None
            }
            Heard::Click(at) => {
                let act = self.buttons().iter().find(|b| holds(b.rect, at))?.act;
                self.carry_out(act)
            }
            Heard::Path(path) => {
                // While something is copied, and after it, a disc that falls on the window changes nothing.
                if !(self.is_given || self.is_busy() || matches!(self.page, Page::Look | Page::Done)) {
                    self.look_at(path);
                }
                None
            }
            Heard::NoDialog => {
                if self.page == Page::Disc {
                    self.go(Page::Trouble(Trouble::NoDialog));
                }
                None
            }
        }
    }

    /// What Escape and the pad's button for going back do on this page.
    fn back(&self) -> Option<Act> {
        // It has no button for it: both of its cards are an answer.
        if self.page == Page::Look {
            return Some(Act::Back);
        }
        let wanted = [Act::Back, Act::AnotherDisc, Act::Stop];
        self.buttons().iter().map(|b| b.act).find(|act| wanted.contains(act))
    }

    fn carry_out(&mut self, act: Act) -> Option<Wish> {
        match act {
            Act::Language(language) => {
                self.language = language;
                self.select_first();
            }
            Act::Next => self.go(Page::Disc),
            Act::Back => match self.page {
                Page::Trouble(_) | Page::Looking => self.go(Page::Disc),
                Page::Done => self.go(Page::Look),
                _ => self.go(Page::Welcome),
            },
            Act::Quit => return Some(Wish::End(None)),
            Act::Drive(i) => {
                let path = self.drives.as_ref()?.get(i)?.path().to_path_buf();
                self.look_at(path);
            }
            Act::PickImage => return Some(Wish::PickImage),
            Act::PickFolder => return Some(Wish::PickFolder),
            Act::Search => {
                self.search();
                self.select_first();
            }
            Act::AnotherDisc | Act::CopyAnew => {
                // The disc may have been changed since the last look.
                self.search();
                self.go(Page::Disc);
            }
            Act::Copy => self.copy(),
            Act::Stop => {
                self.worker.stop();
                self.go(Page::Stopping);
            }
            Act::Keep => self.go(Page::Look),
            Act::TryAgain => match (&self.good, self.place.clone()) {
                (Some(_), _) => self.copy(),
                (None, Some(place)) => self.look_at(place),
                (None, None) => self.go(Page::Disc),
            },
            Act::MakeList => self.make_list(),
            Act::ShowList => return self.list.clone().map(Wish::ShowFile),
            Act::Look(preset) => {
                self.preset = preset;
                self.go(Page::Done);
            }
            Act::Play => return Some(Wish::End(Some(Done { preset: self.preset, language: Some(self.language) }))),
        }
        None
    }

    /// The window is closed. A half copy is not left behind. Also when the setup ends for another reason, see `drop`.
    pub fn end(&mut self) {
        if self.is_busy() {
            self.worker.end();
        }
    }

    pub fn view(&self) -> View {
        let words = self.words();
        let buttons = self.buttons();
        let first = buttons.iter().map(|b| b.rect[1]).fold(BOTTOM, f32::min);
        let mut text_rect = [TEXT_LEFT, TEXT_TOP, SIZE[0] - 2.0 * TEXT_LEFT, first - 14.0 - TEXT_TOP];
        let (heading, text) = self.heading_and_text(words);
        let mut bar = None;
        match self.page {
            Page::Copying | Page::Reading | Page::Stopping => {
                let now = self.worker.progress();
                bar = Some((now.done as f64 / now.all.max(1) as f64).clamp(0.0, 1.0) as f32);
                text_rect[1] = BAR[1] + BAR[3] + 14.0;
                text_rect[3] = first - 14.0 - text_rect[1];
            }
            Page::Welcome => text_rect = ABOVE_THE_OTHERS,
            Page::Look => {
                text_rect[1] = LOOKS_TOP + LOOK_SIZE[1] + 14.0;
                text_rect[3] = BOTTOM - text_rect[1];
            }
            _ => {}
        }
        let goes_back = self.back().is_some();
        let has_logo = self.page == Page::Welcome && !self.is_there;
        View { heading, has_logo, text, text_rect, bar, goes_back, selected: self.selected.min(buttons.len().saturating_sub(1)), buttons }
    }

    fn heading_and_text(&self, w: &'static Words) -> (&'static str, String) {
        let place = self.place.as_deref().map(shown).unwrap_or_default();
        match &self.page {
            Page::Welcome => {
                let has_others = OFFERED.iter().any(|l| !is_spoken(*l));
                (if self.is_there { w.there } else { w.welcome }, if has_others { w.speech_in_english } else { "" }.into())
            }
            Page::Disc if self.drives.is_none() => (w.disc, format!("{}\n\n{}", w.disc_text, w.searching)),
            // Linux shows only discs that somebody has opened.
            Page::Disc if cfg!(target_os = "linux") && self.drives.as_ref().is_some_and(Vec::is_empty) => (w.disc, format!("{}\n\n{}", w.disc_text, w.mount_hint)),
            Page::Disc => (w.disc, w.disc_text.into()),
            Page::Looking => (w.looking, w.looking_text.into()),
            Page::Found => {
                let about = self.good.as_ref().map(|g| &g.about);
                let (edition, files, bytes) = about.map_or(("", 0, 0), |a| (a.edition.as_str(), a.files, a.bytes));
                let (files, folder) = (files.to_string(), shown(&self.game));
                (w.found, fill(w.found_text, &[("edition", edition), ("files", &files), ("size", &size(bytes)), ("folder", &folder)]))
            }
            Page::Copying | Page::Reading => {
                let now = self.worker.progress();
                let heading = if self.page == Page::Copying { w.copying } else { w.reading };
                if now.all == 0 {
                    // Nobody knows yet how much it is.
                    return (heading, String::new());
                }
                (heading, fill(w.copying_text, &[("done", &size(now.done)), ("all", &size(now.all)), ("file", &clean(&now.file))]))
            }
            Page::Stopping => (w.stopping, String::new()),
            Page::List => match &self.list {
                Some(file) => (w.list, fill(w.list_text, &[("file", &shown(file))])),
                None => (w.write_failed, w.list_failed_text.into()),
            },
            Page::Look => (w.look, if HAS_SETUP_FILE { w.look_later_windows } else { w.look_later }.into()),
            Page::Done => {
                let places = fill(w.places_text, &[("game", &shown(&self.game)), ("saves", &shown(&self.saves))]);
                (w.done, format!("{}\n\n{places}\n{}", w.done_text, if HAS_SETUP_FILE { w.again_windows } else { w.again }))
            }
            Page::Trouble(trouble) => match trouble {
                Trouble::NotThere => (w.not_there, fill(w.not_there_text, &[("place", &place)])),
                Trouble::NotReadable { why } => (w.not_readable, fill(w.not_readable_text, &[("why", &clean(why))])),
                Trouble::ImageNotReadable { why } => (w.bad_image, fill(w.image_not_readable_text, &[("place", &place), ("why", &clean(why))])),
                Trouble::BadImage { .. } => (w.bad_image, fill(w.bad_image_text, &[("place", &place)])),
                Trouble::CueAlone => (w.bad_image, fill(w.cue_alone_text, &[("place", &place)])),
                Trouble::NotTheGame => (w.not_the_game, fill(w.not_the_game_text, &[("place", &place)])),
                Trouble::Incomplete { edition, wrong } => {
                    let files = first_few(wrong, w);
                    (w.incomplete, fill(w.incomplete_text, &[("edition", edition), ("files", &files)]))
                }
                Trouble::Unknown { .. } => (w.unknown, w.unknown_text.into()),
                // Nobody sees this one: it leads back to what was found.
                Trouble::Stopped => (w.stopping, String::new()),
                Trouble::DiskFull { needed, free: None } => (w.disk_full, fill(w.disk_full_text_unsaid, &[("needed", &size(*needed))])),
                Trouble::DiskFull { needed, free: Some(free) } => {
                    // Rounded down, so that the two are never the same.
                    let free = format!("{} MB", free / 1_000_000);
                    (w.disk_full, fill(w.disk_full_text, &[("needed", &size(*needed)), ("free", &free)]))
                }
                Trouble::Read { file, why } => (w.read_failed, fill(w.read_failed_text, &[("file", &clean(file)), ("why", &clean(why))])),
                Trouble::Write { file, fault } => {
                    let file = clean(file);
                    match fault {
                        Fault::Protected => (w.write_failed, fill(w.protected_text, &[("file", &file)])),
                        Fault::Busy => (w.busy, w.busy_text.into()),
                        Fault::InTheWay => (w.in_the_way, fill(w.in_the_way_text, &[("file", &file)])),
                        Fault::Unfaithful => (w.write_failed, fill(w.unfaithful_text, &[("file", &file)])),
                        Fault::Other(why) => (w.write_failed, fill(w.write_failed_text, &[("file", &file), ("why", &clean(why))])),
                        Fault::Unsaid(_) => (w.write_failed, fill(w.write_failed_text_unsaid, &[("file", &file)])),
                    }
                }
                Trouble::Damaged { file } => (w.damaged, fill(w.damaged_text, &[("file", &clean(file))])),
                Trouble::NoDialog => (w.no_dialog, w.no_dialog_text.into()),
                Trouble::Mistake { .. } => (w.mistake, w.mistake_text.into()),
            },
        }
    }

    pub fn buttons(&self) -> Vec<Button> {
        let w = self.words();
        let one = |act, label: &str| (act, label.to_string());
        match &self.page {
            Page::Welcome => {
                let mut all = languages(self.language);
                all.extend(stack(match (self.is_given, self.is_there) {
                    (true, _) => vec![one(Act::Keep, w.next), one(Act::Quit, w.quit)],
                    (_, true) => vec![one(Act::Keep, w.keep), one(Act::CopyAnew, w.copy_anew), one(Act::Quit, w.quit)],
                    _ => vec![one(Act::Next, w.next), one(Act::Quit, w.quit)],
                }));
                all
            }
            Page::Disc => {
                // More than two drives with the game in them nobody has.
                let drives = self.drives.iter().flatten().take(2).enumerate();
                let mut all: Vec<_> = drives.map(|(i, d)| (Act::Drive(i), fill(w.drive, &[("place", &shortened(&shown(d.path())))]))).collect();
                // All of these have their places from the start: a button that comes later would push another one under the mouse.
                all.extend([one(Act::PickImage, w.choose_image), one(Act::PickFolder, w.choose_folder), one(Act::Search, w.search_again), one(Act::Back, w.back)]);
                stack(all)
            }
            Page::Looking => stack(vec![one(Act::Back, w.back)]),
            Page::Found => stack(vec![one(Act::Copy, w.copy), one(Act::AnotherDisc, w.another_disc)]),
            Page::Copying | Page::Reading => stack(vec![one(Act::Stop, w.stop)]),
            // A drive that hangs may never let go. Not at once: the button lies where the one for stopping was.
            Page::Stopping if self.since.elapsed() > HANGS => stack(vec![one(Act::Quit, w.quit)]),
            Page::Stopping => vec![],
            Page::List => {
                let mut all = vec![];
                if self.list.is_some() {
                    all.push(one(Act::ShowList, w.open_folder));
                }
                all.push(one(Act::AnotherDisc, w.another_disc));
                stack(all)
            }
            Page::Look => {
                let looks = [(Preset::Modern, w.modern, w.modern_text), (Preset::Original, w.original, w.original_text)];
                let left = |i: usize| SIZE[0] / 2.0 + if i == 0 { -LOOK_SIZE[0] - 8.0 } else { 8.0 };
                let button = |(i, (preset, label, about)): (usize, (Preset, &str, &'static str))| Button {
                    act: Act::Look(preset),
                    label: label.into(),
                    rect: [left(i), LOOKS_TOP, LOOK_SIZE[0], LOOK_SIZE[1]],
                    is_marked: false,
                    about: Some(about),
                };
                looks.into_iter().enumerate().map(button).collect()
            }
            Page::Done => stack(vec![one(Act::Play, w.play), one(Act::Back, w.back)]),
            Page::Trouble(Trouble::NoDialog) => stack(vec![one(Act::Back, w.back)]),
            Page::Trouble(trouble) => {
                let (again, another) = (one(Act::TryAgain, w.try_again), one(Act::AnotherDisc, w.another_disc));
                let list = one(Act::MakeList, w.make_list);
                stack(match trouble {
                    // Another look says the same.
                    Trouble::Unknown { .. } => vec![list, another],
                    // It may also be another edition, with files as large as those we know.
                    Trouble::Incomplete { .. } | Trouble::Damaged { .. } => vec![again, another, list],
                    _ => vec![again, another],
                })
            }
        }
    }
}

impl<D: Discs> Drop for Setup<D> {
    fn drop(&mut self) {
        self.end();
    }
}

fn no_thread() -> Trouble {
    Trouble::Mistake { why: "no thread".into() }
}

/// A path that fits on a button. The ends say most: which drive or folder it begins with, and the disc's own name.
fn shortened(path: &str) -> String {
    const MOST: usize = 44;
    let letters: Vec<char> = path.chars().collect();
    if letters.len() <= MOST {
        return path.into();
    }
    let (first, last) = (MOST / 3, MOST - MOST / 3 - 1);
    letters[..first].iter().chain(&['…']).chain(&letters[letters.len() - last..]).collect()
}

/// The names of files that are wrong, as many as one can take in.
fn first_few(names: &[String], words: &Words) -> String {
    const MOST: usize = 5;
    let mut out = names.iter().take(MOST).map(|n| clean(n)).collect::<Vec<_>>().join("\n");
    if names.len() > MOST {
        out += "\n";
        out += &fill(words.and_more, &[("count", &(names.len() - MOST).to_string())]);
    }
    out
}

/// Beside the game's folder, where the player's other files of ours are.
fn write_list(game: &Path, list: &str) -> Option<PathBuf> {
    let folder = game.parent()?;
    std::fs::create_dir_all(folder).ok()?;
    let file = folder.join("unknown-disc.txt");
    std::fs::write(&file, list).ok()?;
    Some(file)
}

/// The package for Windows has a file `Setup.cmd` beside the program: hardly anybody there starts a program with a word behind its name.
pub const HAS_SETUP_FILE: bool = cfg!(windows);
pub const BAR: Rect = [90.0, 170.0, 460.0, 22.0];
const LOOKS_TOP: f32 = 92.0;
const LOOK_SIZE: [f32; 2] = [250.0, 262.0];

/// One below the other, down to the bottom.
fn stack(all: Vec<(Act, String)>) -> Vec<Button> {
    // The menu has no boxes, and its letters are wide.
    const WIDTH: f32 = 560.0;
    const HEIGHT: f32 = 34.0;
    const APART: f32 = 8.0;
    let top = BOTTOM - all.len() as f32 * (HEIGHT + APART) + APART;
    let rect = |i: usize| [(SIZE[0] - WIDTH) / 2.0, top + i as f32 * (HEIGHT + APART), WIDTH, HEIGHT];
    all.into_iter().enumerate().map(|(i, (act, label))| Button { act, label, rect: rect(i), is_marked: false, about: None }).collect()
}

const LANGUAGE_SIZE: [f32; 2] = [190.0, 34.0];
const LANGUAGES_TOP: f32 = 100.0;
/// Room for one line, above the languages that the disc has no speech for.
const ABOVE_THE_OTHERS: Rect = [SIZE[0] / 2.0 + 5.0, LANGUAGES_TOP - 24.0, LANGUAGE_SIZE[0], 22.0];

/// Each in its own language: on the left those with speech, on the right the others. With no others the column stands in the middle.
fn languages(chosen: u8) -> Vec<Button> {
    let [width, height] = LANGUAGE_SIZE;
    let column = |speaks: bool, left: f32| {
        let button = move |(row, language): (usize, &u8)| Button {
            act: Act::Language(*language),
            label: words::of(*language).name.into(),
            rect: [left, LANGUAGES_TOP + row as f32 * (height + 8.0), width, height],
            is_marked: *language == chosen,
            about: None,
        };
        OFFERED.iter().filter(move |l| is_spoken(**l) == speaks).enumerate().map(button)
    };
    let first = if OFFERED.iter().all(|l| is_spoken(*l)) { (SIZE[0] - width) / 2.0 } else { SIZE[0] / 2.0 - 5.0 - width };
    column(true, first).chain(column(false, SIZE[0] / 2.0 + 5.0)).collect()
}
