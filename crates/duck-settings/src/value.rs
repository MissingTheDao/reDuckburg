//! The types of settings and how each is written in a file.

/// Something a setting can hold. `read(write(v))` is `v`.
pub trait Value: Sized {
    fn write(&self) -> String;
    fn read(text: &str) -> Option<Self>;
}

impl Value for bool {
    fn write(&self) -> String {
        if *self { "on" } else { "off" }.into()
    }

    fn read(text: &str) -> Option<Self> {
        match text {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }
}

impl Value for u32 {
    fn write(&self) -> String {
        self.to_string()
    }

    fn read(text: &str) -> Option<Self> {
        text.parse().ok()
    }
}

/// A short time, up to [`Self::MOST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Seconds(pub u8);

impl Seconds {
    pub const MOST: u8 = 10;
}

impl Value for Seconds {
    fn write(&self) -> String {
        self.0.to_string()
    }

    fn read(text: &str) -> Option<Self> {
        text.parse().ok().filter(|s| *s <= Self::MOST).map(Self)
    }
}

impl<T: Value> Value for Option<T> {
    fn write(&self) -> String {
        self.as_ref().map_or("none".into(), T::write)
    }

    fn read(text: &str) -> Option<Self> {
        if text == "none" { Some(None) } else { T::read(text).map(Some) }
    }
}

/// An enum of plain names, all of them listed for menus.
macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $( $(#[$vmeta:meta])* $variant:ident = $text:literal, )+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $( $(#[$vmeta])* $variant, )+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
        }

        impl Value for $name {
            fn write(&self) -> String {
                match self { $( Self::$variant => $text, )+ }.into()
            }

            fn read(text: &str) -> Option<Self> {
                match text { $( $text => Some(Self::$variant), )+ _ => None }
            }
        }
    };
}

choice! {
    Aspect {
        /// 4:3 with bars.
        Original = "4:3",
        /// As wide as the window.
        Window = "window",
    }
}

choice! {
    Filter {
        /// Smooth between texels, hard steps between sizes.
        Original = "original",
        /// Smooth between sizes too, and sharp at flat angles.
        Best = "best",
    }
}

choice! {
    PadLayout {
        /// Buttons by number, as the game asks for them.
        Original = "original",
        Modern = "modern",
    }
}

choice! {
    StepLength {
        /// Measured like the game does: 1 to 8 pictures of the screen, in whole milliseconds.
        Measured = "measured",
        /// Always a sixtieth of a second.
        Fixed60 = "60",
    }
}

choice! {
    Language {
        English = "english",
        French = "french",
        German = "german",
        Spanish = "spanish",
        Italian = "italian",
        Swedish = "swedish",
        Danish = "danish",
        Norwegian = "norwegian",
        Finnish = "finnish",
        Dutch = "dutch",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resolution {
    /// 640x480 lines, widened when the picture is.
    Original,
    Window,
    /// So many lines, whatever the window has.
    Lines(u32),
}

impl Resolution {
    /// Lines of the greatest size in the game's menu, HIGH: 1024x768.
    pub const HIGH: u32 = 768;
}

impl Value for Resolution {
    fn write(&self) -> String {
        match self {
            Self::Original => "original".into(),
            Self::Window => "window".into(),
            Self::Lines(n) => n.to_string(),
        }
    }

    fn read(text: &str) -> Option<Self> {
        match text {
            "original" => Some(Self::Original),
            "window" => Some(Self::Window),
            _ => text.parse().ok().filter(|n| (240..=8640).contains(n)).map(Self::Lines),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameRate {
    /// One picture per step of the game.
    Steps,
    /// As many as the screen shows.
    Display,
    At(u32),
}

impl Value for FrameRate {
    fn write(&self) -> String {
        match self {
            Self::Steps => "steps".into(),
            Self::Display => "display".into(),
            Self::At(n) => n.to_string(),
        }
    }

    fn read(text: &str) -> Option<Self> {
        match text {
            "steps" => Some(Self::Steps),
            "display" => Some(Self::Display),
            _ => text.parse().ok().filter(|n| (30..=1000).contains(n)).map(Self::At),
        }
    }
}

/// A limit the game has and the port can lift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    None,
    At(u32),
}

impl Limit {
    pub fn count(self) -> usize {
        match self {
            Self::None => usize::MAX,
            Self::At(n) => n as usize,
        }
    }
}

impl Value for Limit {
    fn write(&self) -> String {
        match self {
            Self::None => "none".into(),
            Self::At(n) => n.to_string(),
        }
    }

    fn read(text: &str) -> Option<Self> {
        if text == "none" { Some(Self::None) } else { text.parse().ok().map(Self::At) }
    }
}

/// Percent, never above 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Volume(u8);

impl Volume {
    pub const NONE: Self = Self(0);
    pub const FULL: Self = Self(100);

    pub fn percent(percent: u8) -> Option<Self> {
        (percent <= 100).then_some(Self(percent))
    }

    pub fn of_100(self) -> u8 {
        self.0
    }

    pub fn gain(self) -> f32 {
        f32::from(self.0) / 100.0
    }
}

/// Words that the port reads later: the buttons that the player has assigned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written(pub String);

impl Written {
    pub fn usual() -> Self {
        Self("usual".into())
    }
}

impl Value for Written {
    fn write(&self) -> String {
        self.0.clone()
    }

    fn read(text: &str) -> Option<Self> {
        (!text.is_empty()).then(|| Self(text.into()))
    }
}

impl Value for Volume {
    fn write(&self) -> String {
        self.0.to_string()
    }

    fn read(text: &str) -> Option<Self> {
        text.parse().ok().and_then(Self::percent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_of_values() {
        assert_eq!(Volume::read("101"), None);
        assert_eq!(FrameRate::read("5"), None);
        assert_eq!(FrameRate::read("144"), Some(FrameRate::At(144)));
        assert_eq!(Resolution::read("1080"), Some(Resolution::Lines(1080)));
        assert_eq!(Limit::At(3).count(), 3);
        assert_eq!(Limit::None.count(), usize::MAX);
        assert_eq!(<Option<Language>>::read("none"), Some(None));
        assert_eq!(<Option<Language>>::read("latin"), None);
        for l in Language::ALL {
            assert_eq!(Language::read(&l.write()), Some(*l));
        }
    }
}
