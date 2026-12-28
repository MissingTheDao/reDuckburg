//! What is seen before a level: its picture with a bar that grows, and which film comes before that.
//!
//! Only values and conditions are here. The host draws and plays.

use duck_formats::description::{section, Description, Value};
use duck_formats::video::sound_bank;
use osp_engine::session::Session;

/// Places of two levels in the list of the game (see [`level_names`](crate::level_start::level_names)): the credits, and
/// the map, from where the player goes to all others and where a lost game leads.
pub const CREDITS: usize = 1;
pub const MAP: usize = 2;

/// The picture and its archive are measured in this size. On another screen both are stretched.
pub const SIZE: [u32; 2] = [640, 480];

#[derive(Clone, Debug, PartialEq)]
pub struct LoadingPicture {
    /// Its name in the archive of these pictures.
    pub name: String,
    /// The one that is shown when the program starts has none.
    pub bar: Option<Bar>,
}

/// A colour that is laid over the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// Red, green, blue; 1 is full.
    pub color: [f32; 3],
    /// How much of what is below is still seen: 1 is all of it. This is not the opacity but the rest of it.
    pub seen_through: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// Left, top, right, bottom in a picture of [`SIZE`]. The last column and row belong to it.
    pub rect: [u32; 4],
    /// Lines around it, one pixel wide on every screen. They lie over the ground.
    pub frame: Tint,
    pub ground: Tint,
    /// The part that grows changes its colour between these: top left, top right, bottom left, bottom right.
    pub corners: [Tint; 4],
    /// How much there is to load: the original counts blocks, files and banks. For us any count will do, as a share of 1.
    pub steps: u32,
}

mod code {
    pub const FIRST_PICTURE: u32 = 0x47;
    pub const PICTURE: u32 = 0x48;
    pub const FRAME: u32 = 0x4C;
    pub const GROUND: u32 = 0x4D;
    pub const CORNERS: u32 = 0x4E;
    pub const PLACE: u32 = 0x4F;
    pub const STEPS: u32 = 0x51;
}

fn tint(value: &Value) -> Option<Tint> {
    let Value::Bytes(bytes) = value else { return None };
    let (parts, []) = bytes.as_chunks() else { return None };
    let [red, green, blue, seen_through] = *parts else { return None };
    let [red, green, blue, seen_through] = [red, green, blue, seen_through].map(f32::from_le_bytes);
    Some(Tint { color: [red, green, blue], seen_through })
}

fn number(value: &Value) -> Option<u32> {
    match value {
        Value::Number(n) => Some(*n),
        _ => None,
    }
}

impl LoadingPicture {
    /// From the settings of a level, or those of the game for the picture at the start. `None` if they name no picture.
    pub fn read(settings: &Description) -> Option<Self> {
        let find = |code| settings.find(section::LOADING_SCREEN, code).next();
        let [Value::Text(name)] = find(code::PICTURE).or_else(|| find(code::FIRST_PICTURE))? else { return None };
        // The settings still have the names of the authors' own files.
        let name = name.rsplit_once('.').map_or(name.as_str(), |(name, _)| name);
        Some(Self { name: format!("{name}.gf"), bar: Bar::read(settings) })
    }
}

impl Bar {
    fn read(settings: &Description) -> Option<Self> {
        let find = |code| settings.find(section::LOADING_SCREEN, code).next();
        let one = |code| tint(find(code)?.first()?);
        let numbers: Vec<u32> = find(code::PLACE)?.iter().filter_map(number).collect();
        let corners: Vec<Tint> = find(code::CORNERS)?.iter().filter_map(tint).collect();
        Some(Self {
            rect: numbers.try_into().ok()?,
            frame: one(code::FRAME)?,
            ground: one(code::GROUND)?,
            corners: corners.try_into().ok()?,
            steps: find(code::STEPS).and_then(|v| number(v.first()?)).filter(|n| *n != 0).unwrap_or(100),
        })
    }

    /// Where it is on a screen, in whole pixels.
    pub fn on_screen(&self, screen: [u32; 2]) -> [u32; 4] {
        std::array::from_fn(|i| (u64::from(self.rect[i]) * u64::from(screen[i % 2]) / u64::from(SIZE[i % 2])) as u32)
    }

    /// The part that has grown, of the bar on the screen: from the frame it keeps one pixel away on every side. `None` as
    /// long as there is nothing of it. `done` is a share of 1.
    pub fn grown([left, top, right, bottom]: [u32; 4], done: f32) -> Option<[u32; 4]> {
        let whole = (right - left).checked_sub(3)?;
        // The original counts in whole numbers. A share that is a little too small must not take a pixel.
        const A_LITTLE: f32 = 0.001;
        let length = ((whole as f32 * done.clamp(0.0, 1.0) + A_LITTLE) as u32).min(whole);
        (length > 0).then(|| [left + 2, top + 2, left + 1 + length, bottom - 2])
    }

    /// The colour of the growing part at a pixel of the bar on the screen.
    pub fn color([left, top, right, bottom]: [u32; 4], corners: &[Tint; 4], [x, y]: [u32; 2]) -> Tint {
        let share = |at: u32, low: u32, high: u32| (at - low) as f32 / (high - low) as f32;
        let (across, down) = (share(x, left, right), share(y, top, bottom));
        let weights =
            [(1.0 - across) * (1.0 - down), across * (1.0 - down), (1.0 - across) * down, across * down];
        let sum = |of: &dyn Fn(&Tint) -> f32| corners.iter().zip(weights).map(|(c, w)| of(c) * w).sum();
        Tint { color: std::array::from_fn(|i| sum(&|c| c.color[i])), seen_through: sum(&|c| c.seen_through) }
    }
}

impl Tint {
    /// Over a colour of the picture.
    pub fn over(&self, below: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| below[i] * self.seen_through + self.color[i] * (1.0 - self.seen_through))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Film {
    /// When the program starts, after its first picture.
    Logo,
    /// Before the map, for a player who has just begun.
    Intro,
    /// The game is lost; the map comes after it. Whoever leaves the level knows this, see
    /// [`Destination::TheEnd`](osp_engine::session::Destination::TheEnd).
    Lost,
    /// Before the credits.
    Ending,
}

impl Film {
    /// Which one comes before the picture of a level, by its place in the list of the game. `session` is as the level before
    /// left it. The intro is for the map if no level left its notes yet and no game was loaded.
    pub fn before_level(level: usize, session: &Session) -> Option<Self> {
        match level {
            MAP if session.notes == [0, 0] && !session.was_loaded => Some(Self::Intro),
            CREDITS => Some(Self::Ending),
            _ => None,
        }
    }

    pub fn file(self) -> &'static str {
        match self {
            Self::Logo => "ubi400x300.avi",
            Self::Intro => "introgame.avi",
            Self::Lost => "gameover.avi",
            Self::Ending => "endgame.avi",
        }
    }

    /// The bank with its sound.
    pub fn bank(self, language: u8) -> u16 {
        sound_bank(self.file(), language.into()).expect("every film has a sound")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_formats::description::Command;

    fn command(code: u32, values: Vec<Value>) -> Command {
        Command { section: section::LOADING_SCREEN, code: Some(code), values }
    }

    fn color(values: [f32; 4]) -> Value {
        Value::Bytes(values.into_iter().flat_map(f32::to_le_bytes).collect())
    }

    fn settings() -> Description {
        let corners = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0]];
        Description {
            commands: vec![
                command(code::PICTURE, vec![Value::Text("beach.bmp".into())]),
                command(code::FRAME, vec![color([1.0, 1.0, 1.0, 0.5])]),
                command(code::GROUND, vec![color([0.0, 0.0, 0.5, 0.75])]),
                command(code::CORNERS, corners.map(color).to_vec()),
                command(code::PLACE, [20, 450, 620, 470].map(Value::Number).to_vec()),
                command(code::STEPS, vec![Value::Number(300)]),
            ],
        }
    }

    #[test]
    fn a_picture_with_its_bar_is_read() {
        let picture = LoadingPicture::read(&settings()).unwrap();
        let bar = picture.bar.unwrap();
        assert_eq!((picture.name.as_str(), bar.steps, bar.ground.seen_through), ("beach.gf", 300, 0.75));
        assert_eq!(bar.on_screen([1280, 960]), [40, 900, 1240, 940]);
        assert_eq!(bar.on_screen(SIZE), bar.rect);
        // Without its place there is no bar, but the picture stays.
        let mut without = settings();
        without.commands.retain(|c| c.code != Some(code::PLACE));
        assert_eq!(LoadingPicture::read(&without), Some(LoadingPicture { name: "beach.gf".into(), bar: None }));
        assert_eq!(LoadingPicture::read(&Description { commands: vec![] }), None);
    }

    #[test]
    fn the_bar_grows_inside_of_its_frame() {
        let rect = [20, 450, 620, 470];
        assert_eq!(Bar::grown(rect, 0.0), None);
        assert_eq!(Bar::grown(rect, 0.5), Some([22, 452, 319, 468]));
        assert_eq!(Bar::grown(rect, 1.0), Some([22, 452, 618, 468]));
        assert_eq!(Bar::grown([5, 5, 6, 9], 1.0), None);
    }

    #[test]
    fn every_corner_has_its_color() {
        let rect = [20, 450, 620, 470];
        let corners = LoadingPicture::read(&settings()).unwrap().bar.unwrap().corners;
        let at = |x, y| Bar::color(rect, &corners, [x, y]);
        assert_eq!([at(20, 450), at(620, 450), at(20, 470), at(620, 470)], corners);
        assert_eq!(at(320, 460).color, [0.5, 0.5, 0.5]);
        assert_eq!(Tint { color: [1.0, 0.0, 0.0], seen_through: 0.25 }.over([0.0, 1.0, 0.0]), [0.75, 0.25, 0.0]);
    }

    #[test]
    fn films_have_their_moments() {
        let new = Session::default();
        let [back, loaded] = [Session { notes: [0, 2], ..new.clone() }, Session { was_loaded: true, ..new.clone() }];
        assert_eq!([&new, &back, &loaded].map(|s| Film::before_level(MAP, s)), [Some(Film::Intro), None, None]);
        assert_eq!(Film::before_level(CREDITS, &back), Some(Film::Ending));
        assert_eq!(Film::before_level(3, &new), None);
        assert_eq!([Film::Logo, Film::Intro, Film::Lost, Film::Ending].map(|f| f.bank(4)), [200, 404, 600, 804]);
    }
}
