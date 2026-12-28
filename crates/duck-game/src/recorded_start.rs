//! What the program started with, as lines of a recorded play: without the kept games and the settings a play cannot be repeated.
//!
//! Kept games are in it as they are, with their names of three letters. Such a recording stays with the player.

use crate::disk::Found;
use crate::journey::Start;
use crate::saves::GAMES;
use osp_engine::session::{Moment, Screen};
use std::fmt::Write as _;

/// Name of the lines for files and folders; there is one for each.
pub const FOUND: &str = "found";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

fn size([w, h]: [u32; 2]) -> String {
    format!("{w}x{h}")
}

pub fn lines(start: &Start) -> Vec<(&'static str, String)> {
    let Start { found, now, screen, language, exact_brightness, escape_ends, more_keys_end_films, forgets_stick } = start;
    let offered = screen.offered.map(|o| o.map_or("-".into(), |o| o.to_string())).join(",");
    let mut lines = vec![
        ("now", now.to_string()),
        ("sizes", screen.sizes.iter().copied().map(size).collect::<Vec<_>>().join(",")),
        ("offered", offered),
        ("size", screen.current.to_string()),
        ("own_screen_page", screen.ours.to_string()),
        ("language_number", language.to_string()),
        ("exact_brightness", exact_brightness.to_string()),
        ("escape_ends", escape_ends.to_string()),
        // Not by the name of the setting that it comes from: the settings are lines of the same head.
        ("films_end_with_more_keys", more_keys_end_films.to_string()),
        ("stick_goes_along", (!forgets_stick).to_string()),
        ("has_kept_games", found.iter().any(|f| f.path.starts_with(GAMES)).to_string()),
    ];
    for Found { path, bytes, when } in found {
        let content = bytes.as_ref().map_or("folder".into(), |bytes| hex(bytes));
        // An empty file has nothing in its place. The path is last, it may have blanks.
        lines.push((FOUND, format!("{when} [{content}] {path}")));
    }
    lines
}

/// From the lines of a play. An older one has none of them: it began in a level, with nothing kept.
pub fn read(head: &[(String, String)]) -> Option<Start> {
    let value = |name: &str| head.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    let Some(now) = value("now") else { return Some(Start { escape_ends: true, more_keys_end_films: true, forgets_stick: true, ..Start::default() }) };
    let sizes = value("sizes")?.split(',').filter(|s| !s.is_empty()).map(|s| {
        let (w, h) = s.split_once('x')?;
        Some([w.parse().ok()?, h.parse().ok()?])
    });
    let offered: Vec<Option<usize>> =
        value("offered")?.split(',').map(|o| if o == "-" { Some(None) } else { o.parse().ok().map(Some) }).collect::<Option<_>>()?;
    let screen =
        Screen { sizes: sizes.collect::<Option<_>>()?, offered: offered.try_into().ok()?, current: value("size")?.parse().ok()?, wanted: None, ours: value("own_screen_page") == Some("true") };
    let found = head.iter().filter(|(n, _)| n == FOUND).map(|(_, line)| {
        let (when, rest) = line.split_once(" [")?;
        let (content, path) = rest.split_once("] ")?;
        let bytes = if content == "folder" { None } else { Some(from_hex(content)?) };
        Some(Found { path: path.into(), bytes, when: Moment::read(when)? })
    });
    Some(Start {
        found: found.collect::<Option<_>>()?,
        now: Moment::read(now)?,
        screen,
        language: value("language_number")?.parse().ok()?,
        exact_brightness: value("exact_brightness")?.parse().ok()?,
        escape_ends: value("escape_ends")?.parse().ok()?,
        // Before there was a choice, all of them did.
        more_keys_end_films: value("films_end_with_more_keys").map_or(Some(true), |v| v.parse().ok())?,
        // In older plays no level knew how the stick had been held in the one before.
        forgets_stick: value("stick_goes_along") != Some("true"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Start {
        let now = Moment { year: 2026, month: 2, day: 3, hour: 4, minute: 5, second: 6 };
        let found = |path: &str, bytes: Option<Vec<u8>>| Found { path: path.into(), bytes, when: now };
        Start {
            found: vec![
                found("Data/Options/Current.cfg", Some(b"DAISY".to_vec())),
                found("Data/SaveGame/Slot1", None),
                found("Data/SaveGame/Slot2/General.sav", Some(vec![0, 255, 16])),
                found("Data/SaveGame/Slot2/an empty one.lev", Some(vec![])),
            ],
            now,
            screen: Screen { sizes: vec![[640, 480], [3440, 1440]], offered: [Some(0), None, None], current: 1, wanted: None, ours: false },
            language: 4,
            exact_brightness: true,
            escape_ends: false,
            more_keys_end_films: false,
            forgets_stick: false,
        }
    }

    #[test]
    fn a_start_reads_back() {
        let start = start();
        let head: Vec<_> = lines(&start).into_iter().map(|(n, v)| (n.to_string(), v)).collect();
        assert_eq!(read(&head), Some(start));
        assert!(head.contains(&("has_kept_games".into(), "true".into())));
        let old: Vec<_> = head.into_iter().filter(|(name, _)| name != "stick_goes_along").collect();
        assert_eq!(read(&old), Some(Start { forgets_stick: true, ..self::start() }), "a play from before");
    }

    #[test]
    fn an_older_play_began_in_a_level() {
        assert_eq!(read(&[("level".into(), "trail".into())]), Some(Start { escape_ends: true, more_keys_end_films: true, forgets_stick: true, ..Start::default() }));
        assert_eq!(read(&[("now".into(), "yesterday".into())]), None);
    }
}
