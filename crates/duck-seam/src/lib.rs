//! Where the game and the machine meet. The game implements [`Game`] and needs nothing else of the host: no window, no
//! graphics card, no sound device. The host calls it and carries out what it answers.

mod input;

pub use input::{GamePad, StepInput};
use osp_engine::draw::{DrawList, TextureId};
use osp_engine::session::Moment;
use osp_engine::voice::{SoundId, VoiceCommand, VoiceId, VoiceReport};

/// Everything a step may depend on. A recording is a row of these with the recorded settings.
#[derive(Clone, Debug, PartialEq)]
pub struct StepCause {
    pub input: StepInput,
    /// Time since the step before, by the game's clock: whole milliseconds, so it runs a little behind real time. What has to keep
    /// up with sound goes by [`StepCause::seconds`].
    pub step_ms: u32,
    /// How long a picture of the screen lasts as far as the game may know, in seconds. It moves things by whole pictures, so
    /// this and `step_ms` have to be of the same screen.
    pub picture: f32,
    /// Real milliseconds before this step for which none was made, because the machine could not keep up. The game itself goes on
    /// without them; what keeps up with sound does not.
    pub lost_ms: u32,
    pub voices: VoiceReport,
    /// The player's date and time, in whole seconds: kept games have it. The game knows no other clock.
    pub now: Moment,
    /// Whether kept games can be written: not if the last try failed, or if the folder for them is not to be written to. The menu
    /// says then that it could not keep the game.
    pub can_write: bool,
    pub own: Own,
}

/// What the port does with a game and the original does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The player has just taken CONTINUE. The game stands in its menu and knows nothing of that line.
    pub continues: bool,
    /// The player has just taken TO THE MENU on our page on the map.
    pub leaves_map: bool,
    /// A game is kept by itself after a level: see the setting of this name.
    pub saves_after_level: bool,
}

impl StepCause {
    /// Real time since the step before: as many whole pictures of the screen as the game's clock went on, but at least one, and what
    /// was lost.
    pub fn seconds(&self) -> f64 {
        let picture = f64::from(self.picture);
        if picture <= 0.0 {
            return f64::from(self.step_ms + self.lost_ms) / 1000.0;
        }
        (f64::from(self.step_ms) / 1000.0 / picture).round().max(1.0) * picture + f64::from(self.lost_ms) / 1000.0
    }
}

/// What a step gives back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stepped {
    pub voices: Vec<VoiceCommand>,
    /// Set by the step that loaded a level, the first step included.
    pub assets: Option<Assets>,
    /// New contents for single textures, the others stay: the pictures of a film.
    pub pictures: Vec<(TextureId, Texture)>,
    /// To be done on the disk, in this order.
    pub files: Vec<FileChange>,
    /// Set by the first step and whenever one of them changes.
    pub settings: Option<MenuSettings>,
    /// The language that the player has just chosen, also if it is the one that was set. What a page of the game sets by itself is no choice.
    pub chosen_language: Option<u8>,
    pub screen_wish: Option<ScreenWish>,
    /// New contents for single sounds, the others stay: the speech after another language was chosen. Voices that sound go on.
    pub sounds: Vec<(SoundId, Sound)>,
    /// For the log: what went wrong and does not end the game.
    pub notes: Vec<String>,
    /// The player has left the game.
    pub end: bool,
    /// The game cannot go on, and why. The player did not want that and has to be told.
    pub broken: Option<String>,
}

/// Paths begin at the folder for what the player keeps, and have `/` between names. None leads out of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// With all folders that lead to it.
    Folder { path: String },
    /// With all folders that lead to it. Whole or not at all: whatever happens meanwhile, the old content or the new one is there.
    Write { path: String, bytes: Vec<u8> },
    /// A file, or a folder that is empty by then.
    Remove { path: String },
}

/// What the player chose in the game's own menu and the host carries out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuSettings {
    /// From 0 to 1, 0.5 is as the pictures are.
    pub brightness: f32,
    /// The one that is set, as the game counts them. Whether the player chose it says [`Stepped::chosen_language`].
    pub language: u8,
    /// One of the sizes that the host offered at the start: its number among all of them. `None` until the player chooses.
    pub screen: Option<usize>,
}

/// What the player asks for on the page of the graphics, where its lines are ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenWish {
    /// The next size; behind the largest comes the automatic one again.
    Larger,
    Smaller,
    /// On, or off again.
    Fullscreen,
    Widescreen,
}

/// All textures and sounds from now on, also those the level before had: nothing is kept across a change. Voices that still
/// sound are stopped. The commands of the same step already use the new ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assets {
    pub textures: Vec<(TextureId, Texture)>,
    pub sounds: Vec<(SoundId, Sound)>,
    /// Which texture is which letter of the game's own alphabet: the space first, then as in ASCII. Empty without a level.
    pub letters: Vec<Option<TextureId>>,
    /// Letters of all kinds, numbers and the clock: signs that are shown flat, and larger than their pictures are.
    pub signs: Vec<TextureId>,
}

/// A decoded picture: red, green, blue, alpha per texel, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Texels of this colour are holes: their alpha becomes 0 and that of all others full.
    pub key: Option<[u8; 3]>,
}

/// A decoded sound with what its bank says about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// 1 or 2.
    pub channels: u8,
    pub rate: u32,
    /// Channels interleaved.
    pub samples: Vec<i16>,
    /// First and end frame of the part that repeats.
    pub repeat: Option<std::ops::Range<usize>>,
    /// Volume stored with the sound, 0 to 127.
    pub volume: u8,
    /// Read from the disc while it plays. Only such a sound can be followed by another without a gap.
    pub streamed: bool,
    /// It is another one in another language.
    pub spoken: bool,
}

/// Something that the player can choose a button or a key for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Jump,
    /// Also talks and takes.
    Hit,
    WalkSlowly,
    WalkSideways,
    CameraLeft,
    CameraRight,
    Pause,
    Up,
    Down,
    Left,
    Right,
}

/// The name of a button or key, in letters that the game has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Name {
    text: [u8; Self::MOST],
    length: u8,
}

impl Name {
    pub const MOST: usize = 10;

    /// What is too long is cut off. One byte for each letter, as in the game's texts; others become a question mark.
    pub fn new(text: &str) -> Self {
        let mut name = Self::default();
        for (place, letter) in name.text.iter_mut().zip(text.chars()) {
            *place = u8::try_from(u32::from(letter)).unwrap_or(b'?');
            name.length += 1;
        }
        name
    }

    pub fn text(&self) -> String {
        self.text[..usize::from(self.length)].iter().map(|b| char::from(*b)).collect()
    }
}

/// A line of the port's own page in the menu of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuRow {
    Speech,
    SofterMusic,
    StickCamera,
    ButtonPictures,
    ButtonHints,
    PauseWithoutPad,
    Vibration,
    /// These two lead to a page of their own: see [`OwnMenu::inner`].
    PadButtons,
    Keys,
    /// On such a page: what the button or key is for.
    Does(Deed),
    /// On such a page: everything as it was at first.
    UsualOnes,
    SaveAfterLevel,
    LoadingPicture,
    FigureShadows,
    PauseOnPlates,
}

/// What stands behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuValue {
    Is(bool),
    Percent(u8),
    /// 0 is off.
    Seconds(u8),
    /// There is more behind it.
    Leads,
    Named(Name),
    /// The player is to press what it shall be. The game hears nothing meanwhile.
    Asks,
}

/// What the port has in the menu besides the game's own lines.
#[derive(Clone, Copy, Debug, Default)]
pub struct OwnMenu<'a> {
    /// `None`: there is no page.
    pub rows: Option<&'a [(MenuRow, MenuValue)]>,
    /// The rows are those of the page behind this row. Going back wishes for [`MenuWish::Outer`].
    pub inner: Option<MenuRow>,
    /// CONTINUE above NEW GAME. `None`: there is no such line.
    pub continues: Option<MenuLine>,
    /// On the plates of a world, where the game has no menu, Escape opens a page of ours.
    pub on_plates: bool,
}

/// A line of the port's own on a page of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuLine {
    /// Faint, and the cursor does not go there: the game shows LOAD like this without a kept game.
    Faint,
    /// The cursor can go there. `begins`: it stands there as the page opens.
    Ready { begins: bool },
}

/// The voice for the sound of the port's own lines: a number that the game never comes to. The game must not hear of its end.
pub const OWN_VOICE: VoiceId = VoiceId(u32::MAX);

/// What the player asks for there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuWish {
    /// The next value, or the one before.
    Change { row: MenuRow, more: bool },
    /// Back from a page behind a row.
    Outer,
    /// CONTINUE was taken. The game hears nothing until its menu is gone or the player goes to another line.
    Continue,
    /// TO THE MENU was taken on our page on the map.
    LeaveMap,
}

/// The picture that is shown before a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loading {
    /// There is none, or it is the one at the start of the program.
    No,
    Reads,
    /// The next step begins the level.
    Ready,
}

/// See [`Game::next_level`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextLevel<'a> {
    pub name: &'a str,
    /// The picture before it was not read yet, either.
    pub with_picture: bool,
    /// The next step reads: the picture, if it was not read yet, else the files of the level.
    pub is_due: bool,
}

/// See [`Game::felt`].
#[derive(Clone, Debug, PartialEq)]
pub struct Felt {
    pub name: String,
    pub motors: [f32; 2],
    pub steps: u32,
}

pub trait Game {
    fn step(&mut self, cause: &StepCause) -> Stepped;
    /// The picture of a moment between the last two steps (0) and the last one (1).
    fn draw(&mut self, blend: f32, list: &mut DrawList);
    /// What happened in the last steps, so many of them: for the log, when the picture after them came late.
    fn about(&self, _steps: u32) -> String {
        String::new()
    }
    /// Whether there is a game that CONTINUE can go on with.
    fn can_continue(&self) -> bool {
        false
    }
    /// The player closes the window: what the game still has to do so that nothing is lost, and what has to be kept for that. `cause` is
    /// like that of a step in which the player does nothing.
    fn finish(&mut self, _cause: &StepCause) -> Vec<FileChange> {
        vec![]
    }
    /// Whether the game can be halted. Until it can, a pad's Start does nothing: it would only press Escape.
    fn can_pause(&self) -> bool {
        true
    }
    /// Before a step, and before it is recorded: what the player does goes to the port's own lines in the menu while one of them is
    /// chosen, and is taken out of `input`. Gives the sound of the cursor, too.
    fn hear_menu(&mut self, _input: &mut StepInput, _menu: &OwnMenu) -> (Option<MenuWish>, Vec<VoiceCommand>) {
        (None, vec![])
    }
    /// A page of the port's own halts the game: no step is to be made, and the picture shows the last one. Asked after [`Self::hear_menu`].
    fn is_held(&self) -> bool {
        false
    }
    /// Before a step, and before it is recorded, if early jumps count: a jump that is pressed a moment before Donald lands is taken out of
    /// `input`, and put in when he has landed.
    fn hear_jump(&mut self, _input: &mut StepInput) {}
    /// Before a step, and before it is recorded, for a player who has chosen a language already: passes over the page on which the game asks
    /// for it when the program starts. Return is put into `input` for them, once, and the picture stays black until the menu is there.
    fn hear_language_page(&mut self, _input: &mut StepInput) {}
    /// Whether the picture before a level is shown, and what is still to do.
    fn loading(&self) -> Loading {
        Loading::No
    }

    /// Whether a level is read right now, also the first one after the program has started.
    fn is_loading(&self) -> bool {
        false
    }

    /// The player moves somebody: no menu, no film, no cut, nothing is loaded.
    fn is_in_hand(&self) -> bool;

    /// How strongly the heavy and the light motor of the pad in hand are to run now, from 0 to 1.
    fn vibration(&self) -> [f32; 2];

    /// What made it vibrate in the last step, for the log: names, with the strength of both motors and for how many steps.
    fn felt(&self) -> Vec<Felt>;

    /// The level whose files the game reads next. Not before the last film is in memory: two who read from one disk are slower than one.
    fn next_level(&self) -> Option<NextLevel<'_>> {
        None
    }
    /// Whether a level goes on in which Escape opens a menu. Not on the map, in a menu or in a film: there it leads elsewhere.
    fn is_played(&self) -> bool {
        false
    }
}
