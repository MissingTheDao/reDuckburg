//! The room of the game's menu behind the pages, and its letters on them, as soon as there is a disc to read them from. Nothing is copied for
//! that, and none of it is in this program.

use crate::disc::{Discs, Place, Read};
use duck_game::language_page::Passing;
use duck_game::level_start::open;
use duck_game::journey::{first_passage, FIRST_LEVEL};
use duck_game::sounds::LevelSounds;
use duck_game::visit::Visit;
use duck_seam::{Game, StepCause, StepInput, Texture};
use osp_engine::draw::{DrawList, TextureId};
use osp_engine::effects::{Color, Line, OwnLine};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::Builder;
use std::time::{Duration, Instant};

const PICTURE: f32 = 1.0 / 60.0;
/// Behind the window of another program nothing is made up for.
const MOST_STEPS: u32 = 4;
/// From here on a text is too small to be read in the game's letters.
const LEAST_HEIGHT: f32 = 8.0;

pub struct Room {
    visit: Visit,
    /// For the renderer, once.
    textures: Vec<(TextureId, Texture)>,
    last: Instant,
    /// Seconds that no step was made for yet.
    open: f32,
    /// The menu wants to go somewhere else. It stays as it is.
    is_still: bool,
    /// A mistake in the game's part. The pages go on without the room.
    is_broken: bool,
    /// For the log: pictures, seconds, and the longest time from one to the next.
    seen: (u32, f32, f32),
}

/// So nobody loses the setup by a mistake in something that is only for the look. What `work` leaves half done is thrown away afterwards.
fn without_harm<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

fn cause(input: StepInput) -> StepCause {
    StepCause { input, step_ms: 16, picture: PICTURE, lost_ms: 0, voices: Default::default(), now: Default::default(), can_write: false, own: Default::default() }
}

/// When the picture after this one is due, which was due at `due` and is drawn `now`. A little sooner than the screen shows the next, and counted from
/// when it was due: so a screen that sets the pace itself is always the later of the two, and the clock does not work against it.
pub fn next_picture(due: Instant, now: Instant, screen: f32) -> Instant {
    let between = between_pictures(screen);
    // What was missed is not made up for.
    (due + between).max(now)
}

fn between_pictures(screen: f32) -> Duration {
    const ABOVE_SCREEN: f32 = 1.02;
    // The system does not always know.
    let rate = if (20.0..1000.0).contains(&screen) { screen } else { 60.0 };
    Duration::from_secs_f32(1.0 / (rate * ABOVE_SCREEN))
}

impl Room {
    /// Reads about a hundred megabytes, and brings the game past its page of languages.
    pub fn open(mut read: Read) -> Result<Self, String> {
        // Longer than the game takes for it; see `Passing`.
        const PATIENCE: u32 = 300;
        let random = first_passage(1).random;
        let start = open(FIRST_LEVEL, random, &mut read).map_err(|why| why.to_string())?;
        let archive = read("Textures.cnt")?;
        // Nothing is to be heard.
        let mut visit = Visit::new(start, &archive, LevelSounds::default(), PICTURE).map_err(|why| why.to_string())?;
        visit.follow_only();
        let textures = visit.take_assets().map(|a| a.textures).unwrap_or_default();
        let mut room = Self { visit, textures, last: Instant::now(), open: 0.0, is_still: false, is_broken: false, seen: (0, 0.0, 0.0) };
        let mut passing = Passing::default();
        passing.hear(None, 0, &mut StepInput::default());
        for _ in 0..PATIENCE {
            let mut input = StepInput::default();
            passing.hear(Some(room.visit.stage().world()), 0, &mut input);
            room.step(input);
            if !passing.hides(room.visit.stage().world()) {
                room.last = Instant::now();
                return Ok(room);
            }
        }
        Err("the menu does not come".into())
    }

    /// What the renderer has to load before the room can be drawn, one after the other.
    pub fn next_texture(&mut self) -> Option<(TextureId, Texture)> {
        self.textures.pop()
    }

    pub fn is_broken(&self) -> bool {
        self.is_broken
    }

    /// Its time begins now.
    pub fn enter(&mut self) {
        self.last = Instant::now();
    }

    fn step(&mut self, input: StepInput) {
        let session = &self.visit.stage().world().session;
        self.is_still |= session.departure.is_some() || session.ends_program;
        if !self.is_still {
            self.visit.step(&cause(input));
        }
    }

    /// For whoever has no clock.
    pub fn make_step(&mut self) {
        self.step(StepInput::default());
    }

    /// Lets it go on with the time.
    pub fn follow(&mut self, now: Instant) {
        let since = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        self.open = (self.open + since).min(MOST_STEPS as f32 * PICTURE);
        let (pictures, seconds, longest) = self.seen;
        self.seen = (pictures + 1, seconds + since, longest.max(since));
        while self.open >= PICTURE && !self.is_broken {
            self.open -= PICTURE;
            self.is_broken = without_harm(|| self.step(StepInput::default())).is_none();
        }
    }

    /// In views of its own.
    pub fn draw(&mut self, list: &mut DrawList) {
        list.whole_figures = true;
        let blend = (self.open / PICTURE).clamp(0.0, 1.0);
        if self.is_broken || without_harm(|| self.visit.draw_room(blend, list)).is_none() {
            self.is_broken = true;
            list.clear();
        }
    }

    /// `text` in the game's letters around a point of the page, at most so high and wide; `None` if they cannot write it or it would be too small.
    pub fn line(&self, text: &str, [x, y]: [f32; 2], [width, height]: [f32; 2], color: Color) -> Option<OwnLine> {
        let text = in_letters_of_the_game(text).filter(|text| self.visit.has_letters(text))?;
        // Places are in thousandths of the screen; a space is narrower than a letter.
        let letters: f32 = text.iter().map(|b| if *b == b' ' { 0.6 } else { 1.0 }).sum();
        let fits = |high: f32| {
            let line = Line { height: high, ..Line::default() };
            line.letter_width() * letters <= width / 0.64 && line.letter_height() <= height / 0.48
        };
        let high = (0..60).map(|n| 30.0 - n as f32 * 0.5).take_while(|h| *h >= LEAST_HEIGHT).find(|h| fits(*h))?;
        let line = Line { height: high, opacity: 255, sways: color == Color::Yellow, color, ..Line::default() };
        let place = [x / 0.64 - line.letter_width() * letters / 2.0, y / 0.48 - line.letter_height() / 2.0];
        Some(OwnLine { line: Line { place, ..line }, text, places: vec![] })
    }

    /// How wide a line of [`Self::line`] is on the page.
    pub fn width(&self, line: &OwnLine) -> f32 {
        line.line.letter_width() * 0.64 * line.text.iter().map(|b| if *b == b' ' { 0.6 } else { 1.0 }).sum::<f32>()
    }

    pub fn draw_words(&mut self, words: &[OwnLine], list: &mut DrawList) {
        // Without them for this one picture: the next one is drawn without the room.
        if without_harm(|| self.visit.draw_words(words, list)).is_none() {
            self.is_broken = true;
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let (pictures, seconds, longest) = self.seen;
        if pictures > 0 {
            let each = 1000.0 * seconds / pictures as f32;
            duck_host::tell!("the menu's room was seen for {seconds:.1} s: {pictures} pictures, {each:.1} ms each, the longest {:.1} ms", 1000.0 * longest);
        }
    }
}

/// One byte for each letter, large ones; those with accents only look large if they are small. `None`: the game has never written such a sign.
pub fn in_letters_of_the_game(text: &str) -> Option<Vec<u8>> {
    let mut all = vec![];
    for letter in text.chars() {
        match letter {
            '’' | '\'' => all.push(b'\''),
            'ß' => all.extend(b"SS"),
            'œ' | 'Œ' => all.extend(b"OE"),
            '…' => all.extend(b"..."),
            '\u{a0}' => all.push(b' '),
            'a'..='z' => all.push(letter as u8 - 0x20),
            'A'..='Z' | '0'..='9' | ' ' | '(' | ')' | '%' | ':' | '.' | ',' | '!' | '?' | '-' => all.push(letter as u8),
            'à'..='þ' if letter != '÷' => all.push(letter as u8),
            'À'..='Þ' if letter != '×' => all.push(letter as u8 + 0x20),
            _ => return None,
        }
    }
    Some(all)
}

/// A room that is being read, in a thread of its own.
pub struct Opening {
    pub place: Place,
    hear: Receiver<Result<Room, String>>,
    stop: Arc<AtomicBool>,
}

impl Opening {
    pub fn begin<D: Discs>(discs: Arc<D>, place: Place) -> Option<Self> {
        let (tell, hear) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (is_stopped, from) = (stop.clone(), place.clone());
        let work = move || {
            let room = discs.files(&from).ok_or("it has no menu".to_string()).and_then(|mut read| {
                Room::open(Box::new(move |path: &str| if is_stopped.load(Ordering::Relaxed) { Err("given up".into()) } else { read(path) }))
            });
            let _ = tell.send(room);
        };
        Builder::new().name("menu".into()).spawn(work).ok()?;
        Some(Self { place, hear, stop })
    }

    /// `None` while it is not over.
    pub fn answer(&self) -> Option<Result<Room, String>> {
        match self.hear.try_recv() {
            Ok(room) => Some(room),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("its thread ended by itself".into())),
        }
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_writes_large_letters_and_small_ones_with_accents() {
        assert_eq!(in_letters_of_the_game("Édition: ça?").unwrap(), b"\xe9DITION: \xe7A?");
        assert_eq!(in_letters_of_the_game("Größe").unwrap(), b"GR\xf6SSE");
        // A slash begins a tag in the game's texts.
        assert!(["C:\\Games", "a/b", "“Setup”"].iter().all(|t| in_letters_of_the_game(t).is_none()));
    }

    type Give = fn(&str) -> Result<Vec<u8>, String>;

    /// A disc with these files.
    struct Files(Give);

    impl Discs for Files {
        type Found = ();
        fn drives(&self) -> Vec<Place> {
            vec![]
        }
        fn look_at(&self, _: &Place) -> Result<(crate::disc::About, ()), crate::disc::Trouble> {
            unreachable!()
        }
        fn copy(&self, _: &Place, _: &(), _: &std::path::Path, _: crate::disc::GoOn) -> Result<(), crate::disc::Trouble> {
            unreachable!()
        }
        fn list(&self, _: &Place, _: crate::disc::GoOn) -> Result<Option<String>, crate::disc::Trouble> {
            unreachable!()
        }
        fn files(&self, _: &Place) -> Option<Read> {
            Some(Box::new(self.0))
        }
        fn is_whole(&self, _: &std::path::Path) -> bool {
            false
        }
    }

    #[test]
    fn whatever_is_wrong_with_the_files_only_the_room_is_lost() {
        let all: [(&str, Give); 5] = [
            ("nothing", |_| Ok(vec![])),
            ("zeros", |_| Ok(vec![0; 5000])),
            ("noise", |path| Ok((0..5000u32).map(|i| (i * 7919 + path.len() as u32) as u8).collect())),
            ("the disc is out", |path| Err(format!("{path}: No medium found"))),
            ("a mistake of ours", |_| panic!("made up")),
        ];
        for (what, give) in all {
            let opening = Opening::begin(Arc::new(Files(give)), Place::Folder("/x".into())).unwrap();
            let begin = Instant::now();
            let answer = loop {
                assert!(begin.elapsed().as_secs() < 20, "{what} takes for ever");
                match opening.answer() {
                    Some(answer) => break answer,
                    None => std::thread::sleep(Duration::from_millis(1)),
                }
            };
            assert!(answer.is_err(), "{what}");
        }
    }

    #[test]
    fn the_room_keeps_to_the_screen_also_where_nothing_waits_for_it() {
        for screen in [60.0, 59.94, 144.0, 320.0] {
            let rate = 1.0 / between_pictures(screen).as_secs_f32();
            assert!(rate > screen && rate < screen * 1.03, "{rate} on a screen of {screen}");
        }
        let start = Instant::now();
        let after = |ms: u64| start + Duration::from_millis(ms);
        let next = next_picture(start, start, 60.0);
        assert!(next > after(16) && next < after(17));
        assert_eq!(next_picture(start, after(10), 60.0), next, "the screen has let us wait for this one");
        assert_eq!(next_picture(start, after(900), 60.0), after(900), "a second without a picture is not made up for");
        for unknown in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!((60.0..62.0).contains(&(1.0 / between_pictures(unknown).as_secs_f32())));
        }
    }

    #[test]
    fn a_mistake_is_caught() {
        assert_eq!(without_harm(|| 1), Some(1));
        assert_eq!(without_harm(|| -> i32 { panic!("made up") }), None);
    }

    #[test]
    fn a_disc_without_a_menu_and_one_that_cannot_be_read_say_so() {
        assert!(Room::open(Box::new(|path| Err(format!("{path} is gone")))).is_err_and(|why| why.contains("Game.dsb")));
    }
}
