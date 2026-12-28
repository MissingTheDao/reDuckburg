//! Draws a page with the game's own renderer, in the manner of the game's menu: words without boxes, blue ones, and yellow where the player is.
//! As long as there is no disc all of it is ours. With one, the menu's own room stands behind it, and its letters write the words.

use crate::letters::Letters;
use crate::pages::{Button, Rect, View, BAR, SIZE};
use crate::room::Room;
use crate::words::Words;
use duck_host::buttons::{self, Font};
use duck_host::controls::Part;
use duck_host::glyph::Family;
use duck_seam::Texture;
use duck_settings::Preset;
use osp_engine::draw::{self, Anchor, Blend, Camera, DrawList, Material, Rgba8, Space, TextureId, Vertex, Wrap};
use osp_engine::effects::{Color, OwnLine};
use std::collections::HashMap;

const NIGHT: [u8; 3] = [14, 13, 8];
const PLATE: [u8; 3] = [34, 32, 20];
const BRIGHT: [u8; 3] = [255, 255, 255];
const SOFT: [u8; 3] = [232, 234, 222];
/// The middle of a heading, how large its letters are, and how much room it has.
const HEADING: [f32; 2] = [SIZE[0] / 2.0, 52.0];
const HEADING_LETTERS: f32 = 26.0;
const HEADING_SIZE: [f32; 2] = [SIZE[0] - 60.0, HEADING_LETTERS * 1.15];
/// How much a dark plate behind a text takes away of what is behind it, of 255.
const VEIL: u8 = 150;
/// The numbers of our pictures begin here, above those of the room.
const FIRST_PICTURE: u32 = 1_000_000;

/// Yellow is where the player stands.
fn ink(is_selected: bool) -> Color {
    if is_selected { Color::Yellow } else { Color::Blue }
}

/// How large a picture of 640 by 480 is drawn in a window, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Pixels for one unit.
    pub scale: f32,
    /// Where the unit 0 is, in pixels.
    left: f32,
    top: f32,
    /// The same without what lies beside the drawn picture.
    side: f32,
}

impl Fit {
    /// `picture`: what is drawn, in the middle of the window.
    pub fn new(window: (u32, u32), picture: (u32, u32)) -> Self {
        let [w, h, across, down] = [window.0, window.1, picture.0, picture.1].map(|v| v.max(1) as f32);
        // The renderer fits a picture of another shape into the window.
        let shrink = (w / across).min(h / down);
        let scale = down * shrink / SIZE[1];
        let side = (across * shrink - SIZE[0] * scale) / 2.0;
        Self { scale, left: (w - across * shrink) / 2.0 + side, top: (h - down * shrink) / 2.0, side }
    }

    /// From a pixel of the window to a place on the page.
    pub fn on_page(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [(x - self.left) / self.scale, (y - self.top) / self.scale]
    }

    /// Where a letter's texels lie on whole pixels.
    fn on_a_pixel(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [((x * self.scale + self.side).round() - self.side) / self.scale, (y * self.scale).round() / self.scale]
    }
}

/// Sizes in pixels, as a whole number of quarters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Picture {
    Text(u32, String),
    /// In the manner of the menu.
    Word(u32, String),
    Wall,
    Logo,
    Button(String),
    Look(bool),
}

pub struct Painter {
    letters: Letters,
    of_buttons: Option<Font>,
    /// With their size in pixels.
    loaded: HashMap<Picture, (TextureId, [f32; 2])>,
}

/// What the renderer has to do before it draws a list.
#[derive(Default)]
pub struct Loads {
    pub textures: Vec<(TextureId, Texture)>,
}

/// One picture while it is made.
struct Sheet<'a> {
    painter: &'a mut Painter,
    fit: Fit,
    list: DrawList,
    loads: Loads,
    room: Option<&'a mut Room>,
    /// For the room to write, over everything.
    words: Vec<OwnLine>,
}

/// So many are kept: while something is copied there is a new text every moment. Then the numbers begin anew, and each new picture takes the place of
/// an old one.
const MOST_PICTURES: usize = 300;
/// Letters are never larger than this, nor smaller if that can be helped.
const TEXT: f32 = 16.0;
pub const SMALLEST: f32 = 11.0;
const LEAST: f32 = 6.0;

impl Painter {
    pub fn new() -> Result<Self, String> {
        let letters = Letters::new()?;
        let of_buttons = Font::new(letters.for_buttons().iter().map(Some));
        Ok(Self { letters, of_buttons, loaded: HashMap::new() })
    }

    /// `hand`: the pad in the player's hands, `None` for the keyboard.
    pub fn paint(&mut self, view: &View, words: &Words, fit: Fit, hand: Option<Family>, room: Option<&mut Room>, list: DrawList) -> (DrawList, Loads) {
        if self.loaded.len() > MOST_PICTURES {
            self.loaded.clear();
        }
        let mut sheet = Sheet { painter: self, fit, list, loads: Loads::default(), room, words: vec![] };
        sheet.begin();
        sheet.veils(view);
        sheet.page(view);
        sheet.hints(words, hand, view);
        if let Some(room) = &mut sheet.room {
            room.draw_words(&sheet.words, &mut sheet.list);
        }
        (sheet.list, sheet.loads)
    }

    /// The largest letters with which a text fits, with its lines.
    pub fn fitting(&self, text: &str, [_, _, width, height]: Rect) -> (f32, Vec<String>) {
        if text.is_empty() {
            return (TEXT, vec![]);
        }
        let mut size = TEXT;
        loop {
            let lines = self.letters.wrapped(size, text, width);
            if lines.len() as f32 * self.letters.line(size) <= height || size <= LEAST {
                return (size, lines);
            }
            size -= 0.5;
        }
    }

    /// The largest letters with which a label fits into one line.
    pub fn fitting_line(&self, text: &str, size: f32, width: f32) -> f32 {
        let full = self.letters.width(size, text).max(1.0);
        (size * (width / full).min(1.0)).max(LEAST)
    }

    /// The same for a word in the manner of the menu.
    pub fn fitting_word(&self, text: &str, size: f32, width: f32) -> f32 {
        let full = self.letters.width_of_word(size, text).max(1.0);
        (size * (width / full).min(1.0)).max(LEAST)
    }
}

/// Names of files have small letters and signs that the menu does not write.
fn is_path(button: &Button) -> bool {
    matches!(button.act, crate::pages::Act::Drive(_))
}

/// What stands on a button. The one that is set has brackets, as on the game's own pages.
pub fn label(button: &Button) -> String {
    if button.is_marked { format!("( {} )", button.label) } else { button.label.clone() }
}

fn colour([r, g, b]: [u8; 3]) -> Rgba8 {
    Rgba8([r, g, b, 255])
}

impl Sheet<'_> {
    /// What is behind the page: the room of the menu, or a wall of ours.
    fn begin(&mut self) {
        self.list.clear();
        self.list.screen = SIZE;
        if let Some(room) = &mut self.room {
            room.draw(&mut self.list);
            (self.list.edge, self.list.takes_shadows) = (0.0, false);
        }
        if self.list.views.is_empty() {
            self.room = None;
            self.view(Some(colour(NIGHT)));
            if let Some((id, _)) = self.picture(Picture::Wall, |_| Some(wall())) {
                self.quad_with([0.0, 0.0, SIZE[0], SIZE[1]], [colour(BRIGHT); 2], Anchor::Stretch, Some(id), Blend::Opaque);
            }
        }
    }

    /// Lies over all views before it.
    fn view(&mut self, clear: Option<Rgba8>) {
        let camera = Camera { world_to_view: draw::IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 0.25 };
        self.list.views.push(draw::View { rect: [0.0, 0.0, SIZE[0], SIZE[1]], camera, clear, items: vec![] });
    }

    /// Dark plates that let the room through, behind what has to be read. After them comes the view for the page itself.
    fn veils(&mut self, view: &View) {
        const ROOM: f32 = 8.0;
        self.view(None);
        // What the keys do stands down there.
        self.veil([110.0, 444.0, 420.0, 28.0]);
        // In the room a lamp hangs where the heading stands.
        let heading = self.room.as_ref().filter(|_| !view.has_logo).and_then(|room| Some(room.width(&room.line(view.heading, HEADING, HEADING_SIZE, Color::Blue)?)));
        if let Some(width) = heading {
            self.veil([HEADING[0] - width / 2.0 - 2.0 * ROOM, HEADING[1] - 20.0, width + 4.0 * ROOM, 40.0]);
        }
        let (size, lines) = self.painter.fitting(&view.text, view.text_rect);
        let widest = lines.iter().map(|l| self.painter.letters.width(size, l)).fold(0.0, f32::max);
        if widest > 0.0 {
            let [left, top, width, _] = view.text_rect;
            let count = lines.iter().rposition(|l| !l.is_empty()).map_or(0, |last| last + 1);
            let rect = [left + (width - widest) / 2.0 - ROOM, top - ROOM / 2.0, widest + 2.0 * ROOM, count as f32 * self.painter.letters.line(size) + ROOM];
            self.veil(rect);
        }
        view.buttons.iter().filter(|b| is_path(b)).for_each(|b| self.veil(b.rect));
        self.view(None);
    }

    fn veil(&mut self, rect: Rect) {
        let [r, g, b] = NIGHT;
        self.quad_with(rect, [Rgba8([r, g, b, VEIL]); 2], Anchor::Center, None, Blend::Alpha);
    }

    /// `colours`: above and below. What has no texture is drawn at once, in this order; what has one lies over all of it.
    fn quad(&mut self, rect: Rect, colours: [Rgba8; 2], anchor: Anchor, texture: Option<TextureId>) {
        let blend = if texture.is_some() { Blend::Alpha } else { Blend::Opaque };
        self.quad_with(rect, colours, anchor, texture, blend);
    }

    fn quad_with(&mut self, [left, top, width, height]: Rect, [above, below]: [Rgba8; 2], anchor: Anchor, texture: Option<TextureId>, blend: Blend) {
        let material = Material { texture, blend, wrap: [Wrap::Clamp; 2], depth_test: false, depth_write: false, ..Material::default() };
        let corner = |u: f32, v: f32| Vertex {
            pos: [left + width * u, top + height * v, 0.0],
            uv: [u, v],
            color: if v == 0.0 { above } else { below },
        };
        let corners = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
        self.list.push(Space::Screen { anchor, depth: 0.25 }, material, &corners, &[[0, 1, 2], [0, 2, 3]]);
    }

    fn fill(&mut self, rect: Rect, colour_of_it: [u8; 3]) {
        self.quad(rect, [colour(colour_of_it); 2], Anchor::Center, None);
    }

    /// A box with an edge around it.
    fn plate(&mut self, [left, top, width, height]: Rect, edge: [u8; 3], thick: f32, inside: [u8; 3]) {
        self.fill([left, top, width, height], edge);
        self.fill([left + thick, top + thick, width - 2.0 * thick, height - 2.0 * thick], inside);
    }

    /// Makes a picture if the renderer does not have it.
    fn picture(&mut self, wanted: Picture, make: impl FnOnce(&Painter) -> Option<Texture>) -> Option<(TextureId, [f32; 2])> {
        if let Some(there) = self.painter.loaded.get(&wanted) {
            return Some(*there);
        }
        let texture = make(self.painter)?;
        let new = (TextureId(FIRST_PICTURE + self.painter.loaded.len() as u32), [texture.width as f32, texture.height as f32]);
        self.painter.loaded.insert(wanted, new);
        self.loads.textures.push((new.0, texture));
        Some(new)
    }

    /// One line. `along`: 0 if it begins at `x`, 0.5 if that is its middle. Gives its width.
    fn line(&mut self, text: &str, size: f32, [x, y]: [f32; 2], along: f32, colour_of_it: [u8; 3]) -> f32 {
        if text.trim().is_empty() {
            return 0.0;
        }
        let quarters = (size * self.fit.scale * 4.0).round().max(4.0) as u32;
        let made = self.picture(Picture::Text(quarters, text.into()), |p| Some(p.letters.draw(quarters as f32 / 4.0, text)));
        let Some((id, pixels)) = made else { return 0.0 };
        let [width, height] = pixels.map(|p| p / self.fit.scale);
        let [left, top] = self.fit.on_a_pixel([x - width * along, y]);
        self.quad([left, top, width, height], [colour(colour_of_it); 2], Anchor::Center, Some(id));
        width
    }

    /// A word of the menu around a point, in the game's letters if they are there and can write it.
    fn word(&mut self, text: &str, size: f32, at: [f32; 2], width: f32, ink: Color) {
        if let Some(line) = self.room.as_ref().and_then(|room| room.line(text, at, [width, size * 1.15], ink)) {
            self.words.push(line);
            return;
        }
        if text.trim().is_empty() {
            return;
        }
        let size = self.painter.fitting_word(text, size, width);
        let quarters = (size * self.fit.scale * 4.0).round().max(4.0) as u32;
        let made = self.picture(Picture::Word(quarters, text.into()), |p| Some(p.letters.draw_word(quarters as f32 / 4.0, text)));
        let Some((id, pixels)) = made else { return };
        let [width, height] = pixels.map(|p| p / self.fit.scale);
        let [left, top] = self.fit.on_a_pixel([at[0] - width / 2.0, at[1] - height / 2.0]);
        self.quad([left, top, width, height], [colour(ink.rgb()); 2], Anchor::Center, Some(id));
    }

    fn page(&mut self, view: &View) {
        let middle = SIZE[0] / 2.0;
        let logo = if view.has_logo { self.picture(Picture::Logo, |_| logo()) } else { None };
        match logo {
            Some((id, [width, height])) => {
                let high = LOGO_WIDTH * height / width;
                self.quad([middle - LOGO_WIDTH / 2.0, 50.0 - high / 2.0, LOGO_WIDTH, high], [colour(BRIGHT); 2], Anchor::Center, Some(id));
            }
            None => self.word(view.heading, HEADING_LETTERS, HEADING, HEADING_SIZE[0], Color::Blue),
        }
        self.text(&view.text, view.text_rect, SOFT);
        if let Some(share) = view.bar {
            let [left, top, width, height] = BAR;
            self.plate(BAR, ink(false).rgb(), 1.5, NIGHT);
            self.fill([left + 3.0, top + 3.0, (width - 6.0) * share, height - 6.0], ink(true).rgb());
        }
        for (i, button) in view.buttons.iter().enumerate() {
            self.button(button, i == view.selected);
        }
    }

    fn text(&mut self, text: &str, rect: Rect, colour_of_it: [u8; 3]) {
        let (size, lines) = self.painter.fitting(text, rect);
        let high = self.painter.letters.line(size);
        for (i, line) in lines.iter().enumerate() {
            self.line(line, size, [rect[0] + rect[2] / 2.0, rect[1] + i as f32 * high], 0.5, colour_of_it);
        }
    }

    fn button(&mut self, button: &Button, is_selected: bool) {
        let [left, top, width, height] = button.rect;
        if let Some(about) = button.about {
            return self.look(button, about, is_selected);
        }
        if is_path(button) {
            let size = self.painter.fitting_line(&button.label, 16.0, width - 20.0);
            let high = self.painter.letters.line(size);
            self.line(&button.label, size, [left + width / 2.0, top + (height - high) / 2.0], 0.5, ink(is_selected).rgb());
            return;
        }
        // White is what is set, wherever the player stands.
        let ink = if button.is_marked && !is_selected { Color::White } else { ink(is_selected) };
        self.word(&label(button), 19.0, [left + width / 2.0, top + height / 2.0], width, ink);
    }

    /// A card with a picture, a word and a sentence.
    fn look(&mut self, button: &Button, about: &str, is_selected: bool) {
        const ROOM: f32 = 8.0;
        let [left, top, width, _] = button.rect;
        self.plate(button.rect, ink(is_selected).rgb(), if is_selected { 3.0 } else { 1.0 }, PLATE);
        let is_modern = button.act == crate::pages::Act::Look(Preset::Modern);
        let inside = width - 2.0 * ROOM;
        let picture = inside * SKETCH[1] as f32 / SKETCH[0] as f32;
        if let Some((id, _)) = self.picture(Picture::Look(is_modern), |_| Some(sketch(is_modern))) {
            self.quad([left + ROOM, top + ROOM, inside, picture], [colour(BRIGHT); 2], Anchor::Center, Some(id));
        }
        let below = top + ROOM + picture + 4.0;
        self.word(&button.label, 18.0, [left + width / 2.0, below + 13.0], width - 20.0, ink(is_selected));
        self.text(about, look_text(button.rect), SOFT);
    }

    /// What the keys or the buttons of the pad do.
    fn hints(&mut self, words: &Words, hand: Option<Family>, view: &View) {
        const HIGH: f32 = 20.0;
        const TOP: f32 = 448.0;
        const TEXT: f32 = 13.0;
        let name = |part: Part, key: &str| match hand {
            None => format!("keyboard/{key}"),
            Some(family) => format!("{}/{}", family.folder(), family.glyph(part).name),
        };
        let all = [
            (view.buttons.len() > 1, name(Part::LeftStick, "arrows"), words.choose_hint),
            (!view.buttons.is_empty(), name(Part::South, "enter"), words.confirm_hint),
            (view.goes_back, name(Part::East, "esc"), words.back_hint),
        ];
        let pixels = (HIGH * self.fit.scale).round().max(8.0) as u32;
        let mut placed = vec![];
        let mut x = 0.0;
        for (_, name, text) in all.into_iter().filter(|a| a.0) {
            let made = self.picture(Picture::Button(format!("{name} {pixels}")), |p| buttons::draw(&name, p.of_buttons.as_ref()?, pixels));
            let wide = made.map_or(0.0, |(_, size)| size[0] / self.fit.scale);
            placed.push((made, x, wide, text));
            x += wide + 6.0 + self.painter.letters.width(TEXT, text) + 22.0;
        }
        let left = (SIZE[0] - (x - 22.0)) / 2.0;
        let lower = (HIGH - self.painter.letters.line(TEXT)) / 2.0;
        for (made, x, wide, text) in placed {
            if let Some((id, _)) = made {
                let [x, y] = self.fit.on_a_pixel([left + x, TOP]);
                self.quad([x, y, wide, pixels as f32 / self.fit.scale], [colour(SOFT); 2], Anchor::Center, Some(id));
            }
            self.line(text, TEXT, [left + x + wide + 6.0, TOP + lower], 0.0, SOFT);
        }
    }
}

const LOGO_WIDTH: f32 = 440.0;

/// See `tools/logo.py` for how it is written. `None` if it is not.
fn logo() -> Option<Texture> {
    let (size, runs) = include_bytes!("../assets/logo.runs").split_at_checked(4)?;
    let [width, height] = [[size[0], size[1]], [size[2], size[3]]].map(|b| u32::from(u16::from_le_bytes(b)));
    let rgba: Vec<u8> = runs.chunks_exact(5).flat_map(|run| run[1..].repeat(run[0].into())).collect();
    (rgba.len() == (width * height * 4) as usize).then_some(Texture { width, height, rgba, key: None })
}

/// A green wall with a pattern, a ledge and a wooden floor. A sketch in the colours of the game's menu, and no picture of it.
fn wall() -> Texture {
    const WIDTH: u32 = 1280;
    const HEIGHT: u32 = 720;
    let mixed = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    let of = |x: f32, y: f32| {
        // Darker to the sides and to the corners, as if a lamp hung in the middle.
        let light = 1.0 - 0.55 * ((x - 0.5) * 1.5).hypot((y - 0.4) * 1.2).min(1.0);
        let plain = match y {
            _ if y < 0.07 => mixed([44.0, 26.0, 20.0], [92.0, 78.0, 42.0], y / 0.07),
            _ if y < 0.10 => mixed([140.0, 122.0, 70.0], [84.0, 72.0, 38.0], (y - 0.07) / 0.03),
            _ if y < 0.74 => {
                let across = [x * 14.0 + y * 8.0, x * 14.0 - y * 8.0].map(|v| (v.rem_euclid(1.0) - 0.5).abs());
                let is_line = across.iter().any(|v| *v > 0.485);
                mixed([128.0, 134.0, 50.0], [86.0, 94.0, 36.0], y).map(|c| if is_line { c * 0.93 } else { c })
            }
            _ if y < 0.79 => mixed([150.0, 98.0, 50.0], [78.0, 46.0, 24.0], (y - 0.74) / 0.05),
            _ => {
                let board = (y - 0.79) / 0.21 * 5.0;
                let is_gap = board.fract() < 0.05;
                let grain = 1.0 + 0.05 * (x * 90.0 + board.floor() * 7.0).sin();
                mixed([124.0, 84.0, 44.0], [92.0, 60.0, 32.0], board / 5.0).map(|c| c * grain * if is_gap { 0.55 } else { 1.0 })
            }
        };
        plain.map(|c| (c * light).clamp(0.0, 255.0) as u8)
    };
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for (y, x) in (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| (y, x))) {
        let [r, g, b] = of((x as f32 + 0.5) / WIDTH as f32, (y as f32 + 0.5) / HEIGHT as f32);
        rgba.extend([r, g, b, 255]);
    }
    Texture { width: WIDTH, height: HEIGHT, rgba, key: None }
}

/// Where the sentence stands on the card of a look.
pub fn look_text([left, top, width, height]: Rect) -> Rect {
    const ABOVE: f32 = 176.0;
    [left + 10.0, top + ABOVE, width - 20.0, height - ABOVE - 8.0]
}

const SKETCH: [u32; 2] = [468, 263];

/// A hill, a house and the sun, as the two looks show things: in 4:3 with large pixels, or wide and smooth. A sketch and no picture of the
/// game: none of those is in the program.
fn sketch(is_modern: bool) -> Texture {
    /// Lines of the coarse one, and how often each pixel of the smooth one is looked at along each side.
    const COARSE: f32 = 60.0;
    const LOOKS: u32 = 4;
    let [width, height] = SKETCH;
    let shape = width as f32 / height as f32;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        // From the middle, in heights of the picture; y from the top.
        let at = |dx: f32, dy: f32| [((x as f32 + dx) / width as f32 - 0.5) * shape, (y as f32 + dy) / height as f32];
        let [r, g, b] = if is_modern {
            let part = |i: u32| (i as f32 + 0.5) / LOOKS as f32;
            let all = (0..LOOKS * LOOKS).map(|i| scene(at(part(i % LOOKS), part(i / LOOKS))));
            all.fold([0.0; 3], |sum, c| [0, 1, 2].map(|i| sum[i] + c[i])).map(|c| c / (LOOKS * LOOKS) as f32)
        } else {
            let [across, down] = at(0.5, 0.5).map(|v| ((v * COARSE).floor() + 0.5) / COARSE);
            if across.abs() < 2.0 / 3.0 { scene([across, down]) } else { [0.0; 3] }
        };
        rgba.extend([r, g, b, 255.0].map(|c| c.round() as u8));
    }
    Texture { width, height, rgba, key: None }
}

fn scene([x, y]: [f32; 2]) -> [f32; 3] {
    let mixed = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    let sky = mixed([72.0, 150.0, 232.0], [206.0, 232.0, 250.0], y * 1.4);
    let is_sun = (x - 0.42).hypot(y - 0.22) < 0.1;
    let far_hill = 0.62 + 0.07 * (x * 5.0 + 1.0).sin();
    let near_hill = 0.76 + 0.05 * (x * 3.4 - 0.6).sin();
    // A house with a steep roof and one window, on the near hill.
    let from_house = (x + 0.2).abs();
    let is_wall = from_house < 0.13 && (0.5..0.8).contains(&y);
    let is_roof = (0.3..0.5).contains(&y) && from_house < (y - 0.3) * 0.85;
    let is_window = from_house < 0.04 && (0.56..0.65).contains(&y);
    match () {
        _ if y > near_hill => mixed([98.0, 186.0, 74.0], [44.0, 118.0, 48.0], (y - near_hill) * 4.0),
        _ if is_window => [70.0, 96.0, 140.0],
        _ if is_wall => [246.0, 226.0, 178.0],
        _ if is_roof => [208.0, 74.0, 52.0],
        _ if y > far_hill => [120.0, 178.0, 150.0],
        _ if is_sun => [255.0, 226.0, 96.0],
        _ => sky,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_can_be_read_and_fits_above_the_first_page() {
        let logo = logo().expect("as tools/logo.py writes it");
        assert!(logo.rgba.chunks_exact(4).any(|t| t[3] == 0) && logo.rgba.chunks_exact(4).any(|t| t[3] == 255));
        assert!(LOGO_WIDTH * logo.height as f32 / logo.width as f32 <= 96.0, "the first button begins at 100");
    }
}
