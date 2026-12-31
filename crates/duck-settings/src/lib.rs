//! Every setting of the port in one table: its type, its value in each preset, and what it can change.
//!
//! [`Preset::Original`] is the shipped game with its faults. [`Preset::Modern`] has every improvement, but for those that say so below. Anything else is
//! "custom", which is not stored: it is what [`Settings::preset`] says when neither fits.
//!
//! A setting that can change what the game computes is marked [`Effect::State`]. A recording stores exactly those, and a
//! replay takes them from the recording. All others may differ between two runs that must compare equal.

mod value;

pub use value::{Aspect, Filter, FrameRate, Language, Limit, PadLayout, Resolution, Seconds, StepLength, Value, Volume, Written};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Original,
    Modern,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    /// Changes what the game computes: part of every recording.
    State,
    /// Changes only what is seen, heard or felt.
    Output,
    /// Belongs to the player or the machine. Presets neither set it nor look at it.
    Personal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Picture,
    Sound,
    Controls,
    Game,
}

/// One row of the table. Values are given as they are written in the settings file.
pub struct Entry {
    pub name: &'static str,
    pub group: Group,
    pub effect: Effect,
    pub about: &'static str,
    original: fn() -> String,
    modern: fn() -> String,
    get: fn(&Settings) -> String,
    set: fn(&mut Settings, &str) -> bool,
}

impl Entry {
    pub fn value(&self, preset: Preset) -> String {
        match preset {
            Preset::Original => (self.original)(),
            Preset::Modern => (self.modern)(),
        }
    }

    pub fn of(&self, settings: &Settings) -> String {
        (self.get)(settings)
    }
}

macro_rules! settings {
    ($( $(#[doc = $about:literal])+ $group:ident $effect:ident $name:ident : $ty:ty = $original:expr, $modern:expr; )+) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings {
            $( $(#[doc = $about])+ pub $name: $ty, )+
        }

        impl Settings {
            pub fn new(preset: Preset) -> Self {
                match preset {
                    Preset::Original => Self { $( $name: $original, )+ },
                    Preset::Modern => Self { $( $name: $modern, )+ },
                }
            }
        }

        /// All settings, in the order of the menus.
        pub static TABLE: &[Entry] = &[ $( Entry {
            name: stringify!($name),
            group: Group::$group,
            effect: Effect::$effect,
            about: concat!($($about),+),
            original: || { let v: $ty = $original; v.write() },
            modern: || { let v: $ty = $modern; v.write() },
            get: |s| s.$name.write(),
            set: |s, text| match <$ty as Value>::read(text) {
                Some(v) => { s.$name = v; true }
                None => false,
            },
        }, )+ ];
    };
}

settings! {
    // name, value in Original, value in Modern

    /// Shape of the picture. The game's own is 4:3.
    Picture Output aspect: Aspect = Aspect::Original, Aspect::Window;
    /// Stars, lives and what else stands at the sides of the picture goes to the edges of a wide one.
    Picture Output display_at_edges: bool = false, true;
    /// Size the picture is drawn at before it is shown.
    Picture Output resolution: Resolution = Resolution::Original, Resolution::Window;
    /// HIGH in the game's menu means the size of the window. In the game it is 1024x768, which was high in its time.
    Picture Output high_is_window: bool = false, true;
    /// The page of the graphics in the menu has the size in numbers, full screen and widescreen. The game has three sizes there, up to
    /// 1024x768. Plays say for themselves which of the two it was.
    Picture Output own_screen_page: bool = false, true;
    /// Pictures per second. The game draws one picture per step.
    Picture Output frame_rate: FrameRate = FrameRate::Steps, FrameRate::Display;
    /// How textures are smoothed.
    Picture Output texture_filter: Filter = Filter::Original, Filter::Best;
    /// Shows an actor as soon as any part of it is in the picture. The game goes by a ball around it that is often too small, so that
    /// things vanish at the edges a little early. Only counts in a 4:3 picture: a wide one always shows whole figures, because the game
    /// knows nothing of its sides.
    Picture Output whole_figures: bool = false, true;
    /// Draws rooms at the sides that the game leaves out, because its own picture hardly ever shows them. Without them whole parts of a level
    /// appear and vanish at the sides of a wide picture. Only counts there.
    Picture Output filled_sides: bool = false, true;
    /// Rain, smoke and the black that a level fades in from are there in its very first picture. The game shows them from the second on,
    /// so that the level flashes up for a moment before it fades in.
    Picture Output effects_from_the_first_picture: bool = false, true;
    /// No dark rims around leaves and other shapes cut out of a texture.
    Picture Output clean_edges: bool = false, true;
    /// Leaves, grass and other shapes cut out of a texture get smooth edges, keep their size in the distance, and have round
    /// outlines close to the eye instead of the steps of single texels.
    Picture Output smooth_cutouts: bool = false, true;
    /// Samples per pixel for smooth edges.
    Picture Output edge_samples: u32 = 1, 4;
    /// See-through triangles per view. The game drops what does not fit.
    Picture Output sorted_triangles: Limit = Limit::At(2048), Limit::None;
    /// Fog at every pixel instead of only at the corners of a triangle.
    Picture Output smooth_fog: bool = false, true;
    /// Where weak graphics show fewer than 50 pictures a second for a while, the picture is drawn a little smaller and shown as large as before, until there
    /// is room again. Only with `resolution` as large as the window.
    Picture Output smaller_when_slow: bool = false, true;
    /// Pixel centres on whole numbers, as the game's graphics system had them: flat pictures come out half a texel soft.
    Picture Output shifted_pixels: bool = true, false;
    /// Menus, letters and symbols with hard pixel edges at any size.
    Picture Output sharp_menus: bool = false, true;
    /// The title behind the main menu is drawn anew from the disc's picture, with sharp edges in the size of the window. The game stretches a picture of 640x480.
    Picture Output redrawn_title: bool = false, true;
    /// Letters, numbers and the clock of the races have clean edges at any size. Their pictures have 64 pixels, and the game shows them larger.
    Picture Output clean_signs: bool = false, true;
    /// Donald and the other figures throw shadows in their own shapes: Donald's falls straight down in place of the game's round spot, the others' away from
    /// the main light of the room. Nothing else costs weak graphics as much.
    Picture Output figure_shadows: bool = false, true;
    /// The round spot below a figure lies on what is seen there and is round. In the game it is a flat square that sinks into plates and whose edge is seen.
    Picture Output fitted_spots: bool = false, true;
    /// Texts show a picture of the key or button that the player has in hand, where the game writes the name of a key.
    Picture Output button_pictures: bool = false, true;
    /// Where Donald can talk to somebody or use something, such as a plate or a door, he thinks of the button for it, in a bubble of the game. Only with `button_pictures`.
    Picture Output button_hints: bool = false, true;
    /// Uses the whole screen.
    Picture Personal fullscreen: bool = false, false;
    /// Waits for the screen before showing a picture.
    Picture Personal wait_for_screen: bool = true, true;

    /// Voices heard at once. The game mixes only the ten most important.
    Sound Output voices: Limit = Limit::At(10), Limit::None;
    /// Mixes as the game does: at 22050 Hz, taking the nearest sample. Without it at the device's rate, smoothly.
    Sound Output coarse_mixing: bool = true, false;
    /// The music steps back while somebody speaks. In the game it goes on as loud as ever, and can drown the speech.
    Sound Output duck_music: bool = false, true;
    /// Effects step back, too, while somebody speaks, and speech that was recorded quietly is raised. In the game, machines can be as loud as who stands beside them.
    Sound Output clear_speech: bool = false, true;
    /// Loudness of everything.
    Sound Personal volume: Volume = Volume::FULL, Volume::FULL;
    /// Loudness of speech, besides the game's own two volumes for effects and music.
    Sound Personal speech_volume: Volume = Volume::FULL, Volume::FULL;

    /// Which button of a pad does what.
    Controls Output pad_layout: PadLayout = PadLayout::Original, PadLayout::Modern;
    /// What the buttons of a pad do, if the player has chosen it: `button:deed` for each, best left to the page BUTTONS. Only with the modern layout.
    Controls Personal pad_buttons: Written = Written::usual(), Written::usual();
    /// The same for the keyboard, by the numbers of the keys.
    Controls Personal keys: Written = Written::usual(), Written::usual();
    /// The right stick and two buttons turn the camera to the side. Actors that only the turned picture shows wake up, too, so scripts that ask whether
    /// somebody is seen can hear yes a little earlier than in the game.
    Controls State stick_camera: bool = false, true;
    /// The menu of a level opens when the pad in use is gone: its cable was pulled out or its battery is empty.
    Controls Output pause_without_pad: bool = false, true;
    /// How strongly the pad in hand vibrates, in percent; 0 is off. It does so while Donald steams with rage, as on the Dreamcast, and at hits, blasts
    /// and heavy blows, as on the PlayStation; 100 is as strong as there. The PC has nothing for a pad.
    Controls Output vibration: Volume = Volume::NONE, Volume::FULL;
    /// A key that went down and up again between two steps counts for one. The game misses it.
    Controls State short_presses: bool = false, true;
    /// A jump that is pressed up to 8 steps before Donald lands counts as he lands. The game only knows a press in the very step in which he
    /// can jump: one that comes too early is lost, once he has had his second jump. As long as he still has that, it stays what it is.
    Controls State early_jump: bool = false, true;
    /// Part of a stick's way that counts as rest, in percent. Only with the modern layout: the game has its own rest behind it.
    Controls Personal stick_rest: u32 = 15, 15;

    /// Length of a step. The original measures it and rounds to whole pictures of the screen, so that how high Donald jumps
    /// depends a little on the screen. A named exception in Original: it keeps to what the original does in its own picture of
    /// 640x480 at 60 Hz.
    Game State step_length: StepLength = StepLength::Fixed60, StepLength::Fixed60;
    /// The brightness chosen in the menu comes back as it was. The game cuts it off when it saves it, so that most values lose a
    /// percent each time.
    Game Output exact_brightness: bool = false, true;
    /// Seconds, up to 10, that the picture before a level stays, loading included. Any key or button goes on as soon as the level is
    /// there. The game shows it only for as long as it loads, which was seconds in its time and is a moment now.
    Game Output loading_picture_seconds: Seconds = Seconds(0), Seconds(0);
    /// Black instead of the picture before a level where it would only flash. If loading takes longer the picture comes, slowly. Counts only while it is
    /// not kept for a time of its own.
    Game Output quick_loading_dark: bool = false, true;
    /// Under the options in the game's menu stands MORE, which leads to a page for settings that the game does not have.
    Game Output own_settings_page: bool = false, true;
    /// CONTINUE stands first in the main menu and goes on with the newest kept game, without the list of LOAD.
    Game Output continue_line: bool = false, true;
    /// Escape opens a page on the plates of a world, too: go on, settings, or to the menu. The game has a menu only in the house, and nothing on the
    /// plates.
    Game Output pause_on_plates: bool = false, true;
    /// After a level the game is kept by itself, in a folder of its own and never in the place of a game with a name.
    Game Output save_after_level: bool = false, true;
    /// The jump, and the two first buttons of a pad, end a film, too. In the game only Escape, Return and the action key do.
    Game State more_keys_end_films: bool = false, true;
    /// The game asks for the language whenever it starts. Whoever has chosen one, in the setup or in the game, is not asked again; it can be
    /// changed under the options.
    Game Output passes_language_page: bool = false, true;
    /// Language of the texts. Without one the game asks.
    Game Personal language: Option<Language> = None, None;
}

/// What a settings file or a recording said that the table does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    NoSuchSetting(String),
    BadValue { name: &'static str, value: String },
    /// Not a line of the form `name = value`.
    NotALine(String),
    /// A recording must give every setting that changes the game.
    Missing(&'static str),
}

pub fn find(name: &str) -> Option<&'static Entry> {
    TABLE.iter().find(|e| e.name == name)
}

impl Settings {
    /// Sets everything a preset decides and leaves the player's own settings alone.
    pub fn choose(&mut self, preset: Preset) {
        for entry in TABLE.iter().filter(|e| e.effect != Effect::Personal) {
            assert!((entry.set)(self, &entry.value(preset)), "{} does not read its own value", entry.name);
        }
    }

    /// The preset these settings are, or `None` for a mixture.
    pub fn preset(&self) -> Option<Preset> {
        [Preset::Original, Preset::Modern].into_iter().find(|&p| {
            TABLE.iter().filter(|e| e.effect != Effect::Personal).all(|e| e.of(self) == e.value(p))
        })
    }

    /// The size to draw at, after what HIGH means.
    pub fn drawn_resolution(&self) -> Resolution {
        match self.resolution {
            Resolution::Lines(Resolution::HIGH) if self.high_is_window => Resolution::Window,
            other => other,
        }
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<(), Problem> {
        let entry = find(name).ok_or_else(|| Problem::NoSuchSetting(name.into()))?;
        if (entry.set)(self, value) {
            Ok(())
        } else {
            Err(Problem::BadValue { name: entry.name, value: value.into() })
        }
    }

    /// The settings file: one `name = value` per line.
    pub fn write(&self) -> String {
        TABLE.iter().map(|e| format!("{} = {}\n", e.name, e.of(self))).collect()
    }

    /// Takes over every line it understands and reports the others. Settings that are not mentioned stay.
    pub fn read(&mut self, text: &str) -> Vec<Problem> {
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
        lines
            .filter_map(|line| match line.split_once('=') {
                Some((name, value)) => self.set(name.trim(), value.trim()).err(),
                None => Some(Problem::NotALine(line.into())),
            })
            .collect()
    }

    /// What a recording must store.
    pub fn recorded(&self) -> Vec<(&'static str, String)> {
        TABLE.iter().filter(|e| e.effect == Effect::State).map(|e| (e.name, e.of(self))).collect()
    }

    /// Takes the settings of a recording. All of them must be there; nothing is changed otherwise.
    pub fn replay(&mut self, recorded: &[(&str, &str)]) -> Result<(), Problem> {
        let mut new = self.clone();
        for entry in TABLE.iter().filter(|e| e.effect == Effect::State) {
            let (_, value) = recorded.iter().find(|(n, _)| *n == entry.name).ok_or(Problem::Missing(entry.name))?;
            new.set(entry.name, value)?;
        }
        if let Some((name, _)) = recorded.iter().find(|(n, _)| find(n).is_none_or(|e| e.effect != Effect::State)) {
            return Err(Problem::NoSuchSetting((*name).into()));
        }
        *self = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_told_apart_and_ignore_personal_settings() {
        let mut s = Settings::new(Preset::Original);
        assert_eq!(s.preset(), Some(Preset::Original));
        s.volume = Volume::percent(30).unwrap();
        s.language = Some(Language::German);
        assert_eq!(s.preset(), Some(Preset::Original));
        s.smooth_fog = true;
        assert_eq!(s.preset(), None);
        s.choose(Preset::Modern);
        assert_eq!(s.preset(), Some(Preset::Modern));
        assert_eq!((s.volume, s.language), (Volume::percent(30).unwrap(), Some(Language::German)));
    }

    #[test]
    fn every_value_reads_back() {
        assert!(TABLE.len() > 10);
        for preset in [Preset::Original, Preset::Modern] {
            let s = Settings::new(preset);
            let other = if preset == Preset::Original { Preset::Modern } else { Preset::Original };
            let mut back = Settings::new(other);
            assert_eq!(back.read(&s.write()), []);
            assert_eq!(back, s);
        }
    }

    #[test]
    fn the_presets_agree_on_what_is_personal() {
        // Both presets hold the first to the original's 60 Hz. The other is there for the player to turn on.
        const AGREED: [&str; 2] = ["step_length", "loading_picture_seconds"];
        for e in TABLE {
            let same = e.value(Preset::Original) == e.value(Preset::Modern);
            assert_eq!(same, e.effect == Effect::Personal || AGREED.contains(&e.name), "{}", e.name);
            assert!(!e.about.trim().is_empty());
        }
        let mut names: Vec<_> = TABLE.iter().map(|e| e.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TABLE.len());
    }

    #[test]
    fn mistakes_in_a_file_are_reported_and_the_rest_counts() {
        let mut s = Settings::new(Preset::Original);
        let problems = s.read("# mine\n\nsmooth_fog = on\nvoices = many\ncolour = blue\nnonsense\n");
        assert!(s.smooth_fog);
        assert_eq!(s.voices, Limit::At(10));
        assert_eq!(
            problems,
            [
                Problem::BadValue { name: "voices", value: "many".into() },
                Problem::NoSuchSetting("colour".into()),
                Problem::NotALine("nonsense".into())
            ]
        );
    }

    #[test]
    fn a_recording_carries_exactly_what_changes_the_game() {
        let mut modern = Settings::new(Preset::Modern);
        let recorded = Settings::new(Preset::Original).recorded();
        assert!(!recorded.is_empty());
        let rows: Vec<_> = recorded.iter().map(|(n, v)| (*n, v.as_str())).collect();
        modern.replay(&rows).unwrap();
        assert_eq!(modern.step_length, StepLength::Fixed60);
        assert!(!modern.stick_camera);
        assert!(modern.smooth_fog, "the picture stays the player's choice");

        let before = modern.clone();
        assert_eq!(modern.replay(&[]), Err(Problem::Missing(rows[0].0)));
        let mut extra = rows.clone();
        extra.push(("smooth_fog", "off"));
        assert_eq!(modern.replay(&extra), Err(Problem::NoSuchSetting("smooth_fog".into())));
        assert_eq!(modern, before);
    }
}
