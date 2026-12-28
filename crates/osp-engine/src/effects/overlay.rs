//! What lies over the picture: bars, pictures and lines of text. Places are in hundredths of the screen.

use super::*;
use crate::draw::{ButtonPicture, Buttons, TextureId};

/// A bar that is filled to a part: with one picture up to there, with another one behind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    /// Left, top, right, bottom.
    pub rect: [f32; 4],
    pub back: Option<Id<Picture>>,
    pub front: Option<Id<Picture>>,
    pub percent: f32,
    /// Up to 255. Nothing is shown with 0.
    pub opacity: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Panel {
    pub rect: [f32; 4],
    pub picture: Option<Id<Picture>>,
    pub opacity: i32,
}

/// A text of the level or of the language. Scripts can change its letters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text(pub Vec<u8>);

impl OrigLayout for Text {
    const SIZE: u32 = 1;
    const FIELDS: &'static [Field] = &[];

    fn from_image(image: &Image, at: u32, _: &mut Link) -> Result<Self, LayoutError> {
        let mut text = vec![];
        loop {
            match image.read(at + text.len() as u32)? {
                [0] => return Ok(Self(text)),
                [byte] => text.push(byte),
            }
        }
    }

    fn to_image(&self, image: &mut Image, at: u32, _: &Link) -> Result<(), LayoutError> {
        image.bytes_mut(at, self.0.len() as u32)?.copy_from_slice(&self.0);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    #[default]
    Blue,
    Red,
    Yellow,
    /// Only for lines of ours: no script has a number for it.
    White,
}

impl Color {
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Blue => [110, 190, 255],
            Self::Red => [250, 70, 70],
            Self::Yellow => [255, 255, 120],
            Self::White => [255, 255, 255],
        }
    }
}

/// A line of text on the screen; it can have several rows. Here places are in thousandths.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    pub text: Option<Id<Text>>,
    pub place: [f32; 2],
    pub height: f32,
    pub opacity: u8,
    /// The letters grow and shrink in height.
    pub sways: bool,
    pub appears: bool,
    pub vanishes: bool,
    /// The letter that sways alone and lets through more, counted from 1.
    pub marked: Option<i32>,
    /// A dark rectangle lies behind it.
    pub has_back: bool,
    pub color: Color,
}

/// Other letters for a line, only for the picture: scripts never see them.
#[derive(Clone, Debug, PartialEq)]
pub struct Exchanged {
    pub text: Vec<u8>,
    /// How wide its letters are, as a part of the line's own.
    pub part: f32,
    /// So many of them stand before the place where the line begins.
    pub letters_before: usize,
}

impl Line {
    /// In thousandths of the screen.
    pub fn letter_width(&self) -> f32 {
        Letters::new(self.height).width as f32
    }

    /// In thousandths of the screen, too.
    pub fn letter_height(&self) -> f32 {
        Letters::new(self.height).height as f32
    }

    /// The line with letters of another width; its middle stays at the same height.
    fn exchanged(&self, new: &Exchanged) -> Self {
        // The width is twice the height and a little more, see `Letters::new`.
        let height = (self.letter_width() * new.part - 2.0) * 0.5;
        let [old, now] = [self.height, height].map(Letters::new);
        let [x, y] = self.place;
        // The first letter behind a space is the one that stands where the line began.
        let before = if new.letters_before == 0 { 0 } else { (new.letters_before as i32 - 1) * now.width + now.space() };
        Self { height, place: [x - before as f32, y + (old.height - now.height) as f32 * 0.5], ..*self }
    }
}

/// What a script changes in a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineChange {
    Opacity(f32),
    Sways(bool),
    Appears,
    Vanishes,
    Height(f32),
    Marked(i32),
    HasBack(bool),
    Color(Color),
}

impl LineChange {
    /// By the number that scripts have for it. `None` changes nothing.
    pub fn new(number: u32, value: f32) -> Option<Self> {
        Some(match number {
            0 => Self::Opacity(value),
            1 => Self::Sways(value as i32 as u8 != 0),
            2 => Self::Appears,
            3 => Self::Vanishes,
            4 => Self::Height(value),
            5 => Self::Marked(value as i32),
            6 => Self::HasBack(value == 1.0),
            7 => Self::Color([Color::Blue, Color::Blue, Color::Red, Color::Yellow].get(value as i32 as usize).copied()?),
            _ => return None,
        })
    }
}

/// A line that the game does not know, drawn like its own. The line itself has no text.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnLine {
    pub line: Line,
    pub text: Vec<u8>,
    /// Where pictures of buttons stand in it.
    pub places: Vec<Place>,
}

/// Something flat on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// Left, top, right, bottom.
    pub rect: [f32; 4],
    /// Black without one.
    pub picture: Option<Id<Picture>>,
    /// Up to 255.
    pub opacity: f32,
    pub color: Option<Color>,
    /// The reciprocal of four times its depth: 1 is in front of what has less.
    pub nearness: f32,
    /// Shown instead of a picture of the game.
    pub button: Option<TextureId>,
}

const FRONT: f32 = 1.0;
const BEHIND: f32 = 0.998;
/// While the game is paused only these are shown.
const LINES_OF_PAUSE: usize = 15;
const PANELS_OF_PAUSE: std::ops::Range<usize> = 15..25;

/// By how much letters sway, in thousandths of the screen.
const SWING: f32 = 7.0;
/// Of the lines in the game's menus.
const HEIGHT_OF_THE_GAME: f32 = 20.0;

/// Letters of a line in thousandths of the screen.
struct Letters {
    /// From one to the next, and how wide each is drawn.
    width: i32,
    height: i32,
    /// From one row to the next.
    row: i32,
}

impl Letters {
    fn new(height: f32) -> Self {
        let more = Wide::from(height) - 15.0;
        Self {
            width: (more + more + 32.0) as i32,
            height: (38.0 + more * 2.5) as i32,
            row: (46.0 + (more + more) * 2.0) as i32,
        }
    }

    fn space(&self) -> i32 {
        (Wide::from(self.width) * Wide::from(0.6f32)) as i32
    }

    /// Width and height of a picture of a button: a little higher than a letter.
    fn button(&self, button: Button) -> (f32, f32) {
        let height = self.height as f32 * 1.2 * button.size;
        (height * button.picture.width * button.shape, height)
    }

    /// From a button to what comes after it: as far as from a letter, unless it is wider.
    fn step_of_button(&self, button: Button) -> i32 {
        const APART: f32 = 3.0;
        let least = (self.width as f32 * button.size) as i32;
        least.max((self.button(button).0 + APART * button.size) as i32)
    }

    /// Where a row begins so that it is in the middle.
    fn centered(&self, text: &[u8]) -> f32 {
        let mut width = 0;
        let mut rest = text.iter();
        while let Some(byte) = rest.next() {
            match byte {
                b'/' => {
                    let Some(tag) = rest.next() else { break };
                    if tag.eq_ignore_ascii_case(&b'l') {
                        break;
                    }
                    if *tag != b':' {
                        rest.by_ref().find(|b| **b == b':');
                    }
                }
                b' ' => width += self.space(),
                _ => width += self.width,
            }
        }
        ((1000 - width) >> 1) as f32
    }
}

/// What a text consists of. Tags stand between a slash and a colon.
enum Piece {
    Space,
    Letter(u8),
    NewRow,
    /// Which of the alphabets, by its first picture.
    Alphabet(u32),
    /// Rows are in the middle from here on, or no longer.
    Center,
    Unknown,
    Button(Button),
}

/// A picture of a button in a row.
#[derive(Clone, Copy)]
struct Button {
    picture: ButtonPicture,
    /// The height of the screen as a part of its width.
    shape: f32,
    /// 1, or less in a row that would be wider than the screen.
    size: f32,
}

/// What is left of a text, with what is shown in the place of some of it.
#[derive(Clone, Copy)]
struct Pieces<'a> {
    text: &'a [u8],
    at: usize,
    places: &'a [Place],
    buttons: Option<(&'a Buttons, f32)>,
    /// Of the pictures in this row.
    size: f32,
}

impl Pieces<'_> {
    fn next(&mut self) -> Option<Piece> {
        while let (Some((place, rest)), Some((buttons, shape))) = (self.places.split_first(), self.buttons) {
            if place.from != self.at {
                break;
            }
            self.places = rest;
            self.at += place.length;
            match place.shows {
                Instead::Button(wish) => return Some(Piece::Button(Button { picture: wish.picture(buttons), shape, size: self.size })),
                Instead::Space => return Some(Piece::Space),
                Instead::Nothing => {}
            }
        }
        let (next, rest) = piece(self.text.get(self.at..)?)?;
        self.at = self.text.len() - rest.len();
        Some(next)
    }

    fn is_empty(&self) -> bool {
        self.at >= self.text.len()
    }

    /// How wide the row that comes is, and how much of that are pictures of buttons.
    fn width(mut self, letters: &Letters) -> (i32, i32) {
        let (mut width, mut of_buttons) = (0, 0);
        while let Some(next) = self.next() {
            match next {
                Piece::NewRow => break,
                Piece::Space => width += letters.space(),
                Piece::Letter(_) => width += letters.width,
                Piece::Button(button) => {
                    let step = letters.step_of_button(button);
                    width += step;
                    of_buttons += step;
                }
                Piece::Alphabet(_) | Piece::Center | Piece::Unknown => {}
            }
        }
        (width, of_buttons)
    }

    /// Where the row that comes begins so that it is in the middle.
    fn center(&mut self, letters: &Letters) -> f32 {
        if self.places.is_empty() {
            return letters.centered(&self.text[self.at..]);
        }
        const SCREEN: i32 = 1000;
        const SMALLEST: f32 = 0.5;
        self.size = 1.0;
        let (width, of_buttons) = self.width(letters);
        if width > SCREEN && of_buttons > 0 {
            self.size = ((of_buttons - (width - SCREEN)) as f32 / of_buttons as f32).max(SMALLEST);
        }
        ((SCREEN - self.width(letters).0) >> 1) as f32
    }
}


/// Takes one piece from the front. `None` at the end, or where the original gives up.
fn piece(text: &[u8]) -> Option<(Piece, &[u8])> {
    let (first, rest) = text.split_first()?;
    match first {
        b'/' => {
            let (tag, rest) = rest.split_first()?;
            match tag.to_ascii_uppercase() {
                b'L' => Some((Piece::NewRow, rest.strip_prefix(b":")?)),
                b'C' => Some((Piece::Center, rest.strip_prefix(b":")?)),
                b'O' => {
                    let end = rest.iter().position(|b| *b == b':')?;
                    let digit = |n: u32, b: &u8| n.wrapping_mul(10).wrapping_add(u32::from(*b).wrapping_sub(48));
                    Some((Piece::Alphabet(rest[..end].iter().fold(0, digit)), &rest[end + 1..]))
                }
                _ => Some((Piece::Unknown, rest)),
            }
        }
        b' ' => Some((Piece::Space, rest)),
        letter => Some((Piece::Letter(letter.to_ascii_uppercase()), rest)),
    }
}

impl World {
    /// Puts a text on the screen, 0 to 49. It takes the place of the one with the same number.
    pub fn start_line(&mut self, number: i32, place: Vec3, text: Option<Id<Text>>, opacity: f32) {
        if let Some(line) = self.effects.line(number) {
            let [x, y, height] = place;
            // The marked letter and the colour stay noted, but do not count.
            *line = Line { text, place: [x, y], height, opacity: opacity as i32 as u8, ..Line::default() };
        }
    }

    pub fn change_line(&mut self, number: i32, change: LineChange) {
        let Some(line) = self.effects.line(number) else { return };
        match change {
            LineChange::Opacity(x) => line.opacity = x as i32 as u8,
            LineChange::Sways(on) => line.sways = on,
            LineChange::Appears | LineChange::Vanishes => {
                let appears = change == LineChange::Appears;
                // This also takes away everything else that was set.
                *line = Line { marked: None, has_back: false, color: Color::Blue, ..*line };
                (line.appears, line.vanishes) = (appears, !appears);
                if appears && line.opacity == 0 {
                    line.opacity = 1;
                }
            }
            LineChange::Height(x) => line.height = x,
            LineChange::Marked(n) => line.marked = (n != 0).then_some(n),
            LineChange::HasBack(on) => line.has_back = on,
            LineChange::Color(color) => line.color = color,
        }
    }

    /// Changes a letter of the text that a line shows, for every line that shows it.
    pub fn change_letter(&mut self, number: i32, place: i32, letter: u8) {
        let Some(text) = self.effects.line(number).and_then(|l| l.text) else { return };
        let text = &mut self.effects.texts[text.index()].0;
        match (usize::try_from(place).ok().filter(|p| *p < text.len()), letter) {
            (Some(place), 0) => text.truncate(place),
            (Some(place), _) => text[place] = letter,
            (None, _) => {}
        }
    }
}

impl Effects {
    fn line(&mut self, number: i32) -> Option<&mut Line> {
        self.lines.get_mut(usize::try_from(number).ok()?)
    }

    pub(super) fn set_bar(&mut self, number: i32, from: Vec3, to: Vec3, front: Option<Id<Picture>>) {
        let back = self.bar_back;
        if let Some(bar) = usize::try_from(number).ok().and_then(|n| self.bars.get_mut(n)) {
            let rect = [from[0], from[1], to[0], to[1]];
            *bar = Bar { rect, back, front, percent: from[2], opacity: to[2] as i32 };
        }
    }

    pub(super) fn set_panel(&mut self, number: i32, from: Vec3, to: Vec3, picture: Option<Id<Picture>>) {
        if let Some(panel) = usize::try_from(number).ok().and_then(|n| self.panels.get_mut(n)) {
            *panel = Panel { rect: [from[0], from[1], to[0], to[1]], picture, opacity: to[2] as i32 };
        }
    }

    fn shown_lines(&self, is_paused: bool) -> impl Iterator<Item = usize> + use<'_> {
        let is_shown = move |i: &usize| {
            let line = &self.lines[*i];
            line.opacity != 0 && line.text.is_some() && (*i < LINES_OF_PAUSE || !is_paused)
        };
        (0..self.lines.len()).filter(is_shown)
    }

    /// Lines that come and go.
    pub(super) fn step_lines(&mut self, is_paused: bool) {
        let shown: Vec<usize> = self.shown_lines(is_paused).collect();
        let change = mul(self.step, 200.0);
        for i in shown {
            let line = &mut self.lines[i];
            if line.appears {
                let opacity = (Wide::from(line.opacity) + change) as i32;
                line.appears = opacity < 255;
                line.opacity = opacity.min(255) as u8;
            } else if line.vanishes {
                let opacity = (Wide::from(line.opacity) - change) as i32;
                line.vanishes = opacity > 0;
                line.opacity = opacity.max(0) as u8;
            }
        }
    }

    /// Whether the first alphabet has a picture for each letter. A space needs none.
    pub fn has_letters(&self, text: &[u8]) -> bool {
        let picture = |letter: u8| {
            let shape = if letter > 0xa0 { letter - 0x20 } else { letter };
            self.alphabets.get(usize::from(shape.checked_sub(0x20)?)).copied().flatten()
        };
        text.iter().all(|letter| *letter == b' ' || picture(*letter).is_some())
    }

    /// Lines that the game does not know, over everything else.
    pub(super) fn own_lines(&self, lines: &[OwnLine], instead: Option<(&Buttons, f32)>) -> Vec<Quad> {
        let mut all = vec![];
        for OwnLine { line, text, places } in lines {
            let pieces = Pieces { text, at: 0, places, buttons: instead, size: 1.0 };
            // Small letters sway as much for their size as the game's large ones.
            let part = Letters::new(line.height).height as f32 / Letters::new(HEIGHT_OF_THE_GAME).height as f32;
            line.letters(pieces, &self.alphabets, self.last_step, SWING * part.min(1.0), &mut all);
        }
        all
    }

    /// Everything that lies over the picture, in the order in which the original draws it.
    pub fn overlay(&self, is_paused: bool, exchanged: &[(usize, Exchanged)]) -> Vec<Quad> {
        self.overlay_with(is_paused, exchanged, None)
    }

    /// The same with pictures of buttons in the texts. Last comes the height of the screen as a part of its width.
    pub fn overlay_with(
        &self,
        is_paused: bool,
        exchanged: &[(usize, Exchanged)],
        instead: Option<(&Prompts, &Buttons, f32)>,
    ) -> Vec<Quad> {
        let mut all = vec![];
        self.bars.iter().filter(|b| b.opacity > 0).for_each(|b| b.quads(&mut all));
        for (i, panel) in self.panels.iter().enumerate() {
            if panel.opacity > 0 && (!is_paused || PANELS_OF_PAUSE.contains(&i)) {
                let Panel { rect, picture, opacity } = *panel;
                all.push(Quad { rect, picture, opacity: opacity as f32, color: None, nearness: BEHIND, button: None });
            }
        }
        for i in self.shown_lines(is_paused) {
            let mut line = &self.lines[i];
            let mut text = &self.texts[line.text.expect("a shown line has one").index()].0;
            let new = exchanged.iter().find(|(at, _)| *at == i).map(|(_, new)| (line.exchanged(new), new));
            if let Some((other, new)) = &new {
                (line, text) = (other, &new.text);
            }
            // Exchanged letters are the port's own and name no keys.
            let own = line.text.filter(|_| new.is_none());
            let places = instead.and_then(|(prompts, ..)| prompts.get(&own?)).map_or(&[][..], Vec::as_slice);
            let pieces = Pieces { text, at: 0, places, buttons: instead.map(|(_, buttons, shape)| (buttons, shape)), size: 1.0 };
            if line.has_back {
                let opacity = (Wide::from(line.opacity) * Wide::from(0.7f32)) as i32 as f32;
                all.push(Quad { rect: line.back(pieces), picture: None, opacity, color: None, nearness: FRONT, button: None });
            }
            line.letters(pieces, &self.alphabets, self.last_step, SWING, &mut all);
        }
        all
    }
}

impl Bar {
    fn quads(&self, all: &mut Vec<Quad>) {
        let [x0, y0, x1, y1] = self.rect;
        let mut push = |rect, picture| {
            all.push(Quad { rect, picture, opacity: self.opacity as f32, color: None, nearness: FRONT, button: None });
        };
        let hundredth = Wide::from(0.01f32);
        let (width, height) = (Wide::from(x1) - Wide::from(x0), y1 - y0);
        // It grows along its longer side: to the right, or up.
        let (front, back) = if width <= Wide::from(height) {
            let to = (Wide::from(y1) - mul(height, self.percent) * hundredth) as f32;
            ([x0, to, x1, y1], [x0, y0, x1, to])
        } else {
            let to = (width * Wide::from(self.percent) * hundredth + Wide::from(x0)) as f32;
            ([x0, y0, to, y1], [to, y0, x1, y1])
        };
        push(front, self.front);
        if self.percent < 100.0 {
            push(back, self.back);
        }
    }
}

const TENTH: f32 = 0.1;

fn tenth(x: Wide) -> f32 {
    (x * Wide::from(TENTH)) as f32
}

impl Line {
    /// `swing`: by how much letters that sway grow and shrink.
    fn letters(&self, mut pieces: Pieces, alphabets: &[Option<Id<Picture>>], now: f32, swing: f32, all: &mut Vec<Quad>) {
        let letters = Letters::new(self.height);
        let swing = (sin(mul(now, 5.0)) * Wide::from(swing)) as f32;
        let mut sway = if self.sways { swing } else { 0.0 };
        let mut color = self.color;
        let (mut alphabet, mut is_centered) = (0u32, false);
        let mut opacity = self.opacity;
        let [mut x, mut y] = self.place;
        let mut number = 1;
        while let Some(next) = pieces.next() {
            match next {
                Piece::Space => {
                    x += letters.space() as f32;
                    number += 1;
                }
                Piece::Button(button) => {
                    let (width, height) = letters.button(button);
                    let step = letters.step_of_button(button);
                    let left = Wide::from(x) + (Wide::from(step) - Wide::from(width)) / 2.0;
                    let top = Wide::from(y) - (Wide::from(height) - Wide::from(letters.height)) / 2.0;
                    all.push(Quad {
                        rect: [
                            tenth(left),
                            tenth(top - Wide::from(sway)),
                            tenth(left + Wide::from(width)),
                            tenth(top + Wide::from(height) + Wide::from(sway)),
                        ],
                        picture: None,
                        opacity: opacity.into(),
                        color: None,
                        nearness: FRONT,
                        button: Some(button.picture.texture),
                    });
                    number += 1;
                    x += step as f32;
                }
                Piece::NewRow => {
                    y += letters.row as f32;
                    x = if is_centered { pieces.center(&letters) } else { self.place[0] };
                }
                Piece::Center => {
                    is_centered = !is_centered;
                    if is_centered {
                        x = pieces.center(&letters);
                    }
                }
                Piece::Alphabet(first) => {
                    alphabet = first;
                    color = match first {
                        0 | 600 => Color::Blue,
                        200 => Color::Red,
                        400 => Color::Yellow,
                        _ => color,
                    };
                }
                Piece::Unknown => {}
                Piece::Letter(letter) => {
                    // Accented small letters look like the large ones.
                    let shape = if letter > 0xa0 { letter - 0x20 } else { letter };
                    let place = u32::from(shape).wrapping_sub(0x20).wrapping_add(alphabet) as i32;
                    let picture = usize::try_from(place).ok().and_then(|p| alphabets.get(p).copied().flatten());
                    if let Some(picture) = picture.filter(|_| letter != b'\t') {
                        if let Some(marked) = self.marked {
                            (opacity, sway) =
                                if number == marked { (self.opacity >> 1, swing) } else { (self.opacity, 0.0) };
                        }
                        let down = match letter {
                            b'.' => letters.height >> 2,
                            b',' => letters.height >> 1,
                            b'\'' => -(letters.height >> 2),
                            _ => 0,
                        };
                        let top = Wide::from(down) + Wide::from(y);
                        all.push(Quad {
                            rect: [
                                tenth(x.into()),
                                tenth(top - Wide::from(sway)),
                                tenth(Wide::from(letters.width) + Wide::from(x)),
                                tenth(Wide::from(letters.height) + top + Wide::from(sway)),
                            ],
                            picture: Some(picture),
                            opacity: opacity.into(),
                            // The last alphabet has its own colours.
                            color: (alphabet < 800).then_some(color),
                            nearness: FRONT,
                            button: None,
                        });
                    }
                    number += 1;
                    x += letters.width as f32;
                }
            }
        }
    }

    /// The rectangle behind the text.
    fn back(&self, mut pieces: Pieces) -> [f32; 4] {
        let letters = Letters::new(self.height);
        let [mut x, mut y] = self.place;
        let (mut left, mut right, mut bottom) = (x, x, y);
        let top = y;
        let mut is_centered = false;
        while let Some(next) = pieces.next() {
            match next {
                Piece::Space => x += letters.space() as f32,
                Piece::Button(button) => x += letters.step_of_button(button) as f32,
                Piece::Letter(_) => x += letters.width as f32,
                Piece::NewRow => {
                    x = if is_centered { pieces.center(&letters) } else { self.place[0] };
                    left = left.min(x);
                    y += letters.row as f32;
                    bottom = bottom.max(y);
                }
                Piece::Center => {
                    is_centered = !is_centered;
                    if is_centered {
                        x = pieces.center(&letters);
                        left = left.min(x);
                    }
                }
                Piece::Alphabet(_) | Piece::Unknown => {}
            }
            right = right.max(x);
        }
        if !pieces.is_empty() {
            // The original gives up in the middle of a wrong tag.
            return [left, top, right, bottom];
        }
        [
            tenth(Wide::from(left) - 10.0),
            tenth(Wide::from(top) - 10.0),
            tenth(Wide::from(right) + 10.0),
            tenth(Wide::from(letters.row) + Wide::from(bottom) + 10.0),
        ]
    }
}

/// Reads the pictures of the letters: each lies on the only part of an object, and the objects are in the order of the letters.
pub fn read_alphabets(image: &Image, at: u32, link: &mut Link) -> Result<Vec<Option<Id<Picture>>>, LayoutError> {
    const ENTRY: u32 = 0x14;
    const TRIANGLES: u16 = 1;
    let word = |at: u32| -> Result<u32, LayoutError> { Ok(u32::from_le_bytes(image.read(at)?)) };
    let half = |at: u32| -> Result<u16, LayoutError> { Ok(u16::from_le_bytes(image.read(at)?)) };
    let list = word(word(at)? + 0x10)?;
    let entries = word(list + 4)?;
    let mut all = vec![];
    for i in 0..u32::from(half(list + 0xc)?) {
        let object = word(entries + ENTRY * i + 4)?;
        let mesh = if object == 0 { 0 } else { word(word(word(object)? + 0xc)?)? };
        let is_letter = mesh != 0 && half(mesh + 0x2e)? == 1 && half(word(mesh + 0x10)?)? == TRIANGLES;
        let picture = if is_letter { word(word(word(word(mesh + 0x14)?)?)?)? } else { 0 };
        all.push(link.id(picture));
    }
    Ok(all)
}
