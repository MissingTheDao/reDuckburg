//! What is between two levels: films, then the picture of the next level with a bar, while that level is read.
//!
//! Every step does one part, so that the picture is seen and the bar grows. Nobody waits longer than the reading takes. In a film
//! the original goes by the place in its sound; here it is the time of the steps, which is real time as well.

use crate::extra_lines::CURSOR_SOUND;
use crate::level_start::{level_names, open, LevelStart, StartError};
use crate::loading::{Bar, Film, LoadingPicture, Tint, SIZE};
use crate::sounds::{load, LevelSounds};
use crate::visit::Visit;
use duck_formats::archive::Archive;
use duck_formats::description::Description;
use duck_formats::texture::Picture as Stored;
use duck_formats::video::avi::Avi;
use duck_formats::video::speech_folder;
use duck_formats::video::indeo::{Decoder, Picture};
use duck_seam::{Assets, Loading, NextLevel, StepCause, StepInput, Stepped, Texture};
use osp_engine::draw::{Anchor, Blend, Camera, DrawList, Material, Rgba8, Space, TextureId, Vertex, View, Wrap, IDENTITY};
use osp_engine::effects::backcloth::{Backcloth, COLUMNS, ROWS};
use osp_engine::progress::Passage;
use osp_engine::sound::EventId;
use osp_engine::voice::{Fixed, Place, VoiceCommand, VoiceId, VoiceParams};
use std::collections::VecDeque;

/// Gives a file by its path below a folder.
pub type Read = Box<dyn Fn(&str) -> Result<Vec<u8>, String>>;

pub struct Sources {
    /// The game's data folder.
    pub data: Read,
    /// The folder with the films.
    pub films: Read,
    /// Content of `Textures.cnt`: all levels take their pictures from it.
    pub textures: Vec<u8>,
    /// Folder of the spoken language, for those languages that have no speech.
    pub speech: String,
}

impl Sources {
    pub fn speech_in(&self, language: u8) -> &str {
        speech_folder(language).unwrap_or(&self.speech)
    }

    /// One that fills the screen, by the name of its file.
    pub fn whole_picture(&self, name: &str) -> Result<Texture, StartError> {
        const ARCHIVE: &str = "Vignette.cnt";
        let data = (self.data)(ARCHIVE).map_err(StartError::File)?;
        let archive = content(ARCHIVE, Archive::parse(&data))?;
        // Scripts and settings have the names of the authors' files, which end in `bmp`.
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let entry = archive.find(&format!("{stem}.gf")).ok_or_else(|| StartError::File(format!("{ARCHIVE} has no {name}")))?;
        let picture = content(ARCHIVE, archive.read(entry).and_then(|data| Stored::parse(&data)))?;
        Ok(Texture { width: picture.width, height: picture.height, rgba: picture.to_rgba(), key: None })
    }
}

/// The only texture there is between two levels.
const PICTURE: TextureId = TextureId(0);
const VOICE: VoiceId = VoiceId(0);

/// How much is done when a part begins.
#[derive(Default)]
enum Work {
    #[default]
    Done,
    Picture,
    Open,
    Sounds(Box<LevelStart>),
    Level(Box<LevelStart>, LevelSounds),
}

pub struct Between {
    level: String,
    language: u8,
    passage: Option<Passage>,
    films: VecDeque<Film>,
    playing: Option<Playing>,
    had_film: bool,
    /// Whether the jump and a pad end films, too.
    more_keys: bool,
    /// Whether a key that ends films was down in the last step: only a new press counts.
    was_pressed: bool,
    bar: Option<Bar>,
    has_picture: bool,
    work: Work,
    /// Seconds for which the publisher's picture is still seen, when the program starts.
    publisher: Option<f64>,
}

/// The original shows its first picture while it reads what all levels share, which took a while on machines of its time. Here it
/// takes no time, so this is chosen: long enough to be seen.
const PUBLISHER_IS_SEEN: f64 = 1.5;

/// What a step between two levels gives.
pub struct Passed {
    pub stepped: Stepped,
    /// The next level and its name. It has begun, but made no step.
    pub level: Option<(Visit, String)>,
}

fn content<T>(path: &str, parsed: Result<T, duck_formats::bytes::Error>) -> Result<T, StartError> {
    parsed.map_err(|why| StartError::Content(path.into(), why))
}

fn description(sources: &Sources, path: &str) -> Result<Description, StartError> {
    let data = (sources.data)(path).map_err(StartError::File)?;
    content(path, Description::parse(&data))
}

/// The original has three keys for it, whatever the player chose for the action. `more`: the jump and a pad, too.
fn is_end_pressed(input: &StepInput, more: bool) -> bool {
    const ESCAPE_RETURN_SPACE: [u8; 3] = [1, 28, 57];
    const JUMP: [u8; 3] = [30, 45, 47];
    const BUTTONS: u32 = 0b11;
    let is_down = |keys: [u8; 3]| keys.iter().any(|k| input.key(*k));
    is_down(ESCAPE_RETURN_SPACE) || more && (is_down(JUMP) || input.pad.is_some_and(|p| p.buttons & BUTTONS != 0))
}

impl Between {
    /// `films` come before the one that belongs to the level itself.
    pub fn new(level: &str, films: &[Film], passage: Passage, more_keys: bool, sources: &Sources) -> Result<Self, StartError> {
        let names = level_names(&description(sources, "Game.dsb")?);
        let number = names.iter().position(|n| n.eq_ignore_ascii_case(level));
        let number = number.ok_or_else(|| StartError::UnknownLevel(level.into()))?;
        let films_begin_with_logo = films.first() == Some(&Film::Logo);
        let films = films.iter().copied().chain(Film::before_level(number, &passage.session)).collect();
        Ok(Self {
            level: names[number].clone(),
            language: passage.session.language,
            passage: Some(passage),
            films,
            playing: None,
            had_film: false,
            more_keys,
            was_pressed: true,
            bar: None,
            has_picture: false,
            work: Work::Picture,
            publisher: films_begin_with_logo.then_some(PUBLISHER_IS_SEEN),
        })
    }

    pub fn step(&mut self, cause: &StepCause, sources: &Sources) -> Result<Passed, StartError> {
        let is_pressed = is_end_pressed(&cause.input, self.more_keys);
        let was_pressed = std::mem::replace(&mut self.was_pressed, is_pressed);
        let is_new_press = is_pressed && !was_pressed;
        let mut stepped = Stepped::default();
        if let Some(left) = self.publisher {
            if left == PUBLISHER_IS_SEEN {
                let name = LoadingPicture::read(&description(sources, "Game.dsb")?).map(|p| p.name);
                match name.ok_or_else(|| StartError::File("the settings name none".into())).and_then(|n| sources.whole_picture(&n)) {
                    Ok(texture) => {
                        self.has_picture = true;
                        stepped.assets = Some(Assets { textures: vec![(PICTURE, texture)], sounds: vec![], letters: vec![], signs: vec![] });
                    }
                    Err(why) => stepped.notes.push(format!("no first picture: {why}")),
                }
            }
            self.publisher = Some(left - cause.seconds()).filter(|left| *left > 0.0 && self.has_picture && !is_new_press);
            // It stays until the first film was read.
            return Ok(Passed { stepped, level: None });
        }
        if let Some(playing) = &mut self.playing {
            let is_over = is_new_press || cause.voices.ended.contains(&VOICE);
            match playing.go_on(cause.seconds()) {
                Ok(picture) if !is_over && !playing.is_over() => {
                    stepped.pictures.extend(picture.map(|p| (PICTURE, p)));
                    return Ok(Passed { stepped, level: None });
                }
                Ok(_) => {}
                Err(why) => stepped.notes.push(format!("a film ends early: {why}")),
            }
            self.playing = None;
            stepped.voices.push(VoiceCommand::StopAll);
            return Ok(Passed { stepped, level: None });
        }
        if let Some(film) = self.films.pop_front() {
            match Playing::begin(film, sources, self.language) {
                Ok((playing, assets, voice)) => {
                    (self.playing, self.has_picture, self.had_film) = (Some(playing), false, true);
                    stepped.assets = Some(assets);
                    stepped.voices.push(voice);
                }
                // The game goes on without it.
                Err(why) => stepped.notes.push(format!("no film: {why}")),
            }
            return Ok(Passed { stepped, level: None });
        }
        let mut level = None;
        self.work = match std::mem::take(&mut self.work) {
            Work::Picture => {
                match self.find_picture(sources) {
                    Ok(texture) => {
                        self.has_picture = true;
                        stepped.assets = Some(Assets { textures: vec![(PICTURE, texture)], sounds: vec![], letters: vec![], signs: vec![] });
                    }
                    Err(why) => stepped.notes.push(format!("no picture for {}: {why}", self.level)),
                }
                Work::Open
            }
            Work::Open => {
                let random = self.passage.as_ref().expect("not there yet").random.clone();
                Work::Sounds(Box::new(open(&self.level, random, &sources.data)?))
            }
            Work::Sounds(start) => {
                let mut sounds = load(&start.events, sources.speech_in(self.language), &sources.data)?;
                // The map has no menu of the game, and so not the sound of its cursor.
                sounds.add(CURSOR_SOUND, &sources.data);
                Work::Level(start, sounds)
            }
            Work::Level(start, sounds) => {
                let passage = self.passage.take().expect("not there yet");
                let mut visit = Visit::arrive(*start, &sources.textures, sounds, cause.picture, passage, &cause.input)?;
                visit.follow_only();
                stepped.assets = visit.take_assets();
                level = Some((visit, self.level.clone()));
                Work::Done
            }
            Work::Done => Work::Done,
        };
        Ok(Passed { stepped, level })
    }

    fn find_picture(&mut self, sources: &Sources) -> Result<Texture, StartError> {
        let settings = description(sources, &format!("World/Levels/{0}/{0}.dsb", self.level))?;
        let missing = || StartError::File("its settings name none".into());
        let LoadingPicture { name, bar } = LoadingPicture::read(&settings).ok_or_else(missing)?;
        self.bar = bar;
        sources.whole_picture(&name)
    }

    /// Where it leads.
    pub fn leads_to(&self) -> &str {
        &self.level
    }

    /// What the player brings along. `None` when the next level has it already.
    pub fn session(&self) -> Option<&osp_engine::session::Session> {
        self.passage.as_ref().map(|p| &p.session)
    }

    /// A level is read, and the picture that belongs to it is there, if it has one.
    pub fn is_loading(&self) -> bool {
        self.publisher.is_none() && self.playing.is_none() && self.films.is_empty()
    }

    pub fn loading(&self) -> Loading {
        match self.work {
            _ if !self.has_picture || self.playing.is_some() || !self.films.is_empty() => Loading::No,
            Work::Open | Work::Sounds(_) => Loading::Reads,
            Work::Level(..) => Loading::Ready,
            Work::Picture | Work::Done => Loading::No,
        }
    }

    pub fn reads_next(&self) -> Option<NextLevel<'_>> {
        let with_picture = matches!(self.work, Work::Picture);
        let is_reading = matches!(self.work, Work::Open | Work::Sounds(_));
        // Without a film the next step reads the picture, and nobody can be faster than that.
        let is_time = self.publisher.is_none() && self.films.is_empty() && (with_picture && self.had_film || is_reading);
        is_time.then(|| NextLevel { name: &self.level, with_picture, is_due: self.playing.is_none() })
    }

    fn done(&self) -> f32 {
        match self.work {
            Work::Picture | Work::Open => 0.0,
            Work::Sounds(_) => 0.4,
            Work::Level(..) => 0.7,
            Work::Done => 1.0,
        }
    }

    pub fn draw(&self, list: &mut DrawList) {
        let screen = SIZE.map(|s| s as f32);
        list.screen = screen;
        let rect = flat_view(list, Some(Rgba8([0, 0, 0, 255])));
        if let Some(playing) = &self.playing {
            // In its own shape, as large as it fits.
            let [w, h] = playing.size.map(|s| s as f32);
            let scale = (screen[0] / w).min(screen[1] / h);
            let (w, h) = (w * scale, h * scale);
            let [x, y] = [(screen[0] - w) / 2.0, (screen[1] - h) / 2.0];
            picture(list, PICTURE, [x, y, x + w, y + h]);
        } else if self.has_picture {
            picture(list, PICTURE, rect);
            if let Some(bar) = &self.bar {
                draw_bar(list, bar, list.loading.unwrap_or(self.done()));
            }
            let darkness = (list.loading_darkness.clamp(0.0, 1.0) * 255.0).round() as u8;
            if darkness > 0 && self.is_loading() {
                quad(list, Material { blend: Blend::Alpha, ..FLAT }, rect, [Rgba8([0, 0, 0, darkness]); 4]);
            }
        }
    }
}

/// Four corners, from the top left one on around.
fn quad(list: &mut DrawList, material: Material, [x0, y0, x1, y1]: [f32; 4], colors: [Rgba8; 4]) {
    let at = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let corners: [Vertex; 4] = std::array::from_fn(|i| Vertex { pos: [at[i][0], at[i][1], 0.0], uv: uv[i], color: colors[i] });
    list.push(Space::Screen { anchor: Anchor::Center, depth: 0.0 }, material, &corners, &[[0, 1, 2], [0, 2, 3]]);
}

/// Flat things lie over each other in the order in which they come.
const FLAT: Material = Material {
    texture: None,
    blend: Blend::Opaque,
    cull: osp_engine::draw::Cull::None,
    wrap: [Wrap::Clamp; 2],
    color_key: false,
    depth_test: false,
    depth_write: false,
    fog: None,
    decal: false,
};

/// A view of the whole screen, for flat things. Gives its rectangle.
fn flat_view(list: &mut DrawList, clear: Option<Rgba8>) -> [f32; 4] {
    let [width, height] = list.screen;
    let camera = Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [width / 2.0, height / 2.0], near: 0.25 };
    let rect = [0.0, 0.0, width, height];
    list.views.push(View { rect, camera, clear, items: vec![] });
    rect
}

/// Nothing but black.
pub fn dark(list: &mut DrawList) {
    list.screen = SIZE.map(|s| s as f32);
    flat_view(list, Some(Rgba8([0, 0, 0, 255])));
}

/// The colours behind the menu of a level, over all that is drawn already.
pub fn draw_backcloth(list: &mut DrawList, cloth: &Backcloth) {
    let [_, _, width, height] = flat_view(list, None);
    // The original counts in whole pixels of its screen.
    let at = |row: usize, column: usize| [column as f32 * (width / 5.0).floor(), row as f32 * (height / 4.0).floor()];
    let mut corners = vec![];
    for (row, colors) in cloth.colors().iter().enumerate() {
        for (column, [r, g, b]) in colors.iter().enumerate() {
            let [x, y] = at(row, column);
            corners.push(Vertex { pos: [x, y, 0.0], uv: [0.0; 2], color: Rgba8([*r, *g, *b, 0xff]) });
        }
    }
    let point = |row: usize, column: usize| (row * COLUMNS + column) as u16;
    let faces = (0..ROWS - 1).flat_map(|row| (0..COLUMNS - 1).map(move |column| (row, column))).flat_map(|(r, c)| {
        [[point(r, c), point(r, c + 1), point(r + 1, c + 1)], [point(r, c), point(r + 1, c), point(r + 1, c + 1)]]
    });
    list.push(Space::Screen { anchor: Anchor::Stretch, depth: 0.0 }, FLAT, &corners, &faces.collect::<Vec<_>>());
}

/// Darkens all that is drawn already, a wide picture up to its edges: for words of ours over a level that stands still.
pub fn shade(list: &mut DrawList) {
    /// Of 255. The words are easy to read, and one still sees where one was.
    const DARK: u8 = 150;
    let [_, _, width, height] = flat_view(list, None);
    let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]];
    let corners = corners.map(|[x, y]| Vertex { pos: [x, y, 0.0], uv: [0.0; 2], color: Rgba8([0, 0, 0, DARK]) });
    list.push(Space::Screen { anchor: Anchor::Stretch, depth: 0.0 }, Material { blend: Blend::Alpha, ..FLAT }, &corners, &[[0, 1, 2], [0, 2, 3]]);
    // For the words: glass in one view is sorted, and this would come over them.
    flat_view(list, None);
}

/// Over all that is drawn already. Beside it a wide picture is black, as beside a film.
pub fn cover(list: &mut DrawList, texture: TextureId) {
    let rect = flat_view(list, Some(Rgba8([0, 0, 0, 255])));
    picture(list, texture, rect);
}

fn picture(list: &mut DrawList, texture: TextureId, rect: [f32; 4]) {
    quad(list, Material { texture: Some(texture), ..FLAT }, rect, [Rgba8::WHITE; 4]);
}

fn color(tint: Tint) -> Rgba8 {
    let [r, g, b] = tint.color;
    Rgba8([r, g, b, 1.0 - tint.seen_through].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
}

/// In the pixels of the original's smallest screen, whatever ours is: its last column and row belong to each rectangle.
fn draw_bar(list: &mut DrawList, bar: &Bar, done: f32) {
    let glass = Material { blend: Blend::Alpha, ..FLAT };
    let rect = bar.on_screen(SIZE);
    let mut fill = |[x0, y0, x1, y1]: [u32; 4], colors| quad(list, glass, [x0, y0, x1 + 1, y1 + 1].map(|v| v as f32), colors);
    let [left, top, right, bottom] = rect;
    fill(rect, [color(bar.ground); 4]);
    for line in [[left, top, right, top], [left, bottom, right, bottom], [left, top + 1, left, bottom - 1], [right, top + 1, right, bottom - 1]] {
        fill(line, [color(bar.frame); 4]);
    }
    if let Some(grown @ [x0, y0, x1, y1]) = Bar::grown(rect, done) {
        let at = |x, y| color(Bar::color(rect, &bar.corners, [x, y]));
        fill(grown, [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)]);
    }
}

/// A film that is shown.
struct Playing {
    file: Vec<u8>,
    avi: Avi,
    decoder: Decoder,
    size: [u32; 2],
    /// The picture that is decoded next; all have to be, one after the other.
    next: usize,
    /// Seconds since it began, in real time like its sound.
    time: f64,
}

impl Playing {
    fn begin(film: Film, sources: &Sources, language: u8) -> Result<(Self, Assets, VoiceCommand), StartError> {
        let path = film.file();
        let file = (sources.films)(path).map_err(StartError::File)?;
        let avi = content(path, Avi::parse(&file))?;
        let decoder = content(path, Decoder::new(avi.width, avi.height))?;
        // The first event of its bank is its sound.
        let sounds = load(&[EventId(u32::from(film.bank(language)) << 16)], sources.speech_in(language), &sources.data)?;
        let sound = sounds.samples.first().ok_or_else(|| StartError::File(format!("{path} has no sound")))?.0;
        let mut playing = Self { size: [avi.width, avi.height], file, avi, decoder, next: 0, time: 0.0 };
        let first = playing.go_on(0.0).map_err(StartError::File)?;
        let first = first.ok_or_else(|| StartError::File(format!("{path} has no pictures")))?;
        const MIDDLE: u8 = 64;
        /// Neither of the player's two volumes counts for films, as in the original.
        const FULL: u8 = 127;
        let params = VoiceParams { pitch: Fixed::ONE, volume: FULL, place: Place::Flat { pan: MIDDLE }, range: None };
        let voice = VoiceCommand::Start { voice: VOICE, sound, params, priority: i32::MAX };
        Ok((playing, Assets { textures: vec![(PICTURE, first)], sounds: sounds.samples, letters: vec![], signs: vec![] }, voice))
    }

    /// The picture that belongs to the time so many seconds later, if it is a new one.
    fn go_on(&mut self, seconds: f64) -> Result<Option<Texture>, String> {
        self.time += seconds;
        let (count, per) = self.avi.rate;
        let wanted = (self.time * f64::from(count) / f64::from(per.max(1)) + 1e-6) as usize;
        let mut is_new = false;
        while self.next <= wanted && !self.is_over() {
            let frame = &self.file[self.avi.frames[self.next].clone()];
            self.next += 1;
            self.decoder.next(frame).map_err(|why| format!("picture {}: {why}", self.next))?;
            is_new = true;
        }
        Ok(self.decoder.picture().filter(|_| is_new).map(|p| in_color(&p)))
    }

    fn is_over(&self) -> bool {
        self.next >= self.avi.frames.len()
    }
}

/// From brightness and colour to red, green and blue, by the rule for television pictures of that time (BT.601). Colour has a
/// quarter of the size and is smoothed.
fn in_color(p: &Picture) -> Texture {
    let (cw, ch) = (p.width.div_ceil(4), p.height.div_ceil(4));
    // The middle of a colour texel lies between its second and third pixel.
    let place = |at: usize, count: usize| {
        let x = ((at as f32 - 1.5) / 4.0).clamp(0.0, (count - 1) as f32);
        let low = x as usize;
        (low, (low + 1).min(count - 1), x - low as f32)
    };
    let across: Vec<_> = (0..p.width).map(|x| place(x, cw)).collect();
    let mut rgba = Vec::with_capacity(p.width * p.height * 4);
    for y in 0..p.height {
        let (top, bottom, down) = place(y, ch);
        for (x, (left, right, aside)) in across.iter().enumerate() {
            let smooth = |plane: &[u8]| {
                let at = |x: usize, y: usize| f32::from(plane[y * cw + x]);
                let row = |y: usize| at(*left, y) + (at(*right, y) - at(*left, y)) * aside;
                row(top) + (row(bottom) - row(top)) * down - 128.0
            };
            let (light, blue, red) = ((f32::from(p.y[y * p.width + x]) - 16.0) * 1.164, smooth(&p.u), smooth(&p.v));
            let color = [light + 1.596 * red, light - 0.392 * blue - 0.813 * red, light + 2.017 * blue];
            rgba.extend(color.map(|c| c.round().clamp(0.0, 255.0) as u8));
            rgba.push(255);
        }
    }
    Texture { width: p.width as u32, height: p.height as u32, rgba, key: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_stays_grey_and_colour_comes_through() {
        let plain = |y: u8, u: u8, v: u8| {
            let p = Picture { width: 8, height: 4, y: vec![y; 32], u: vec![u; 2], v: vec![v; 2] };
            let texture = in_color(&p);
            assert_eq!(texture.rgba.len(), 8 * 4 * 4);
            <[u8; 4]>::try_from(&texture.rgba[..4]).unwrap()
        };
        assert_eq!(plain(16, 128, 128), [0, 0, 0, 255]);
        assert_eq!(plain(235, 128, 128), [255, 255, 255, 255]);
        let [red, green, blue, _] = plain(82, 90, 240);
        assert!(red > 250 && green < 5 && blue < 5, "{red} {green} {blue}");
    }

    #[test]
    fn a_film_ends_by_three_keys_or_by_more() {
        let mut input = StepInput::default();
        assert!(!is_end_pressed(&input, true));
        input.press_key(30);
        assert_eq!([false, true].map(|more| is_end_pressed(&input, more)), [false, true]);
        input.press_key(1);
        assert_eq!([false, true].map(|more| is_end_pressed(&input, more)), [true, true]);
    }
}
