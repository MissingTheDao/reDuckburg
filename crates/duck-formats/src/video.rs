//! The videos: AVI files with pictures in Indeo 5. Their sound is in a sound bank of its own, as the first event.
//!
//! The sound is the clock: the picture to show is the one that belongs to the position in the sound.

pub mod avi;
mod bits;
pub mod indeo;
mod tables;

/// The languages in the order in which the game counts them.
pub const LANGUAGES: [&str; 10] = [
    "English",
    "French",
    "Spanish",
    "Italian",
    "German",
    "Swedish",
    "Danish",
    "Norwegian",
    "Finnish",
    "Dutch",
];

/// The folder with the speech of a language, for those that the disc has it in. The game's setup copied one of them.
pub fn speech_folder(language: u8) -> Option<&'static str> {
    const FOLDERS: [&str; 5] = ["English", "Francais", "Espanol", "Italiano", "Deutsch"];
    FOLDERS.get(usize::from(language)).copied()
}

/// The number of the sound bank whose first event belongs to a video, by the name of its file.
pub fn sound_bank(video: &str, language: u16) -> Option<u16> {
    Some(match video.to_lowercase().as_str() {
        "ubi400x300.avi" => 200,
        "introgame.avi" => 400 + language,
        "gameover.avi" => 600,
        "endgame.avi" => 800 + language,
        _ => return None,
    })
}
