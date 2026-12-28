//! Reads every file of the disc with the reader that belongs to it, or says why it has none.

use crate::disc::{Disc, DiscError};
use crate::iso::Listing;
use crate::read_file;
use duck_formats::archive::Archive;
use duck_formats::description::{Description, Value, section};
use duck_formats::level::{Level, Moves, Source};
use duck_formats::level_files::{Globals, TextureList, sound_slots};
use duck_formats::level_tables::{Kind, LevelTables};
use duck_formats::pointers::PointerTable;
use duck_formats::snapshot::Snapshot;
use duck_formats::sound::bank::{Action, Bank, Content, Reference, SampleData};
use duck_formats::sound::stream::{Apm, wav};
use duck_formats::texture::Picture;
use duck_formats::video::{self, avi::Avi, indeo};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Seek};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Read to its last byte; with a word on what is in it.
    Read(String),
    /// Not needed by the port, for this reason.
    NotNeeded(&'static str),
    /// Needed, but there is no reader yet.
    Later(&'static str),
    /// The reader refused the file.
    Damaged(String),
    /// Nobody has said what this file is.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub path: String,
    pub verdict: Verdict,
}

impl Report {
    pub fn is_problem(&self) -> bool {
        matches!(self.verdict, Verdict::Damaged(_) | Verdict::Unknown)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = &self.path;
        match &self.verdict {
            Verdict::Read(what) => write!(f, "read        {path}: {what}"),
            Verdict::NotNeeded(why) => write!(f, "not needed  {path}: {why}"),
            Verdict::Later(why) => write!(f, "later       {path}: {why}"),
            Verdict::Damaged(why) => write!(f, "DAMAGED     {path}: {why}"),
            Verdict::Unknown => write!(f, "UNKNOWN     {path}"),
        }
    }
}

type Outcome = Result<String, String>;

/// Looks at all files. Only a disc that cannot be read is an error; bad files are in the reports.
pub fn census<F: Read + Seek>(
    disc: &mut Disc<F>,
    listing: &Listing,
) -> Result<Vec<Report>, DiscError> {
    let mut files = BTreeMap::new();
    let mut verdicts = Vec::new();
    for entry in &listing.files {
        let known = without_reader(&entry.path);
        if known.is_none() {
            files.insert(entry.path.to_lowercase(), read_file(disc, entry)?);
        }
        verdicts.push(known);
    }
    let mut read = read_all(&files);
    let reports = listing.files.iter().zip(verdicts).map(|(entry, known)| {
        let verdict = known.unwrap_or_else(|| match read.remove(&entry.path.to_lowercase()) {
            Some(Ok(what)) => Verdict::Read(what),
            Some(Err(why)) => Verdict::Damaged(why),
            None => Verdict::Unknown,
        });
        Report { path: entry.path.clone(), verdict }
    });
    Ok(reports.collect())
}

/// The files that are not game data, and why.
fn without_reader(path: &str) -> Option<Verdict> {
    let path = path.to_lowercase();
    let (folder, name) = path.split_once('/').unwrap_or(("", &path));
    let extension = name.rsplit('.').next().unwrap_or_default();
    Some(match (folder, extension) {
        ("" | "setup", _) => Verdict::NotNeeded("start menu of the disc, installer and help"),
        ("donald", "exe" | "dll") => Verdict::NotNeeded("part of the original program"),
        ("donald", "hlp" | "gid") => Verdict::NotNeeded("Windows help"),
        ("donald", "ini") => Verdict::NotNeeded("settings of the original program or uninstaller"),
        ("donald", "log") | ("data", "txt") => Verdict::NotNeeded("left over from development"),
        ("data", "csb" | "lcb") => {
            Verdict::NotNeeded("text form of the sound banks, which the game never opens")
        }
        _ => return None,
    })
}

fn text(e: impl fmt::Display) -> String {
    e.to_string()
}

/// Files by their path in lower case.
type Files = BTreeMap<String, Vec<u8>>;

const LEVELS: &str = "data/world/levels/";
const SOUND: &str = "data/world/sound/";

fn read_all(files: &Files) -> BTreeMap<String, Outcome> {
    let mut outcomes = BTreeMap::new();
    let mut banks = BTreeMap::new();
    for (path, data) in files {
        let outcome = match path.rsplit('.').next().unwrap_or_default() {
            "cnt" => archive(data),
            "dsb" => Description::parse(data)
                .map(|d| format!("{} commands", d.commands.len()))
                .map_err(text),
            "apm" => Apm::parse(data).map_err(text).map(|apm| {
                let pcm = apm.decode();
                format!("ADPCM, {} frames of {} Hz", pcm.samples.len() / 2, pcm.rate)
            }),
            "avi" => video(files, path, data),
            "wav" => wav(data).map_err(text).map(|pcm| {
                let frames = pcm.samples.len() / usize::from(pcm.channels);
                format!("PCM, {frames} frames of {} Hz", pcm.rate)
            }),
            "bnm" => match bank_number(path).zip(Some(Bank::parse(data))) {
                Some((number, Ok(bank))) => {
                    banks.insert(number, (path.clone(), bank));
                    continue;
                }
                Some((_, Err(e))) => Err(text(e)),
                None => Err("the name has no number".into()),
            },
            _ => continue,
        };
        outcomes.insert(path.clone(), outcome);
    }
    for (path, bank) in banks.values() {
        outcomes.insert(path.clone(), check_bank(files, &banks, bank));
    }
    if let Err(why) = levels(files, &mut outcomes) {
        outcomes.insert(format!("{LEVELS}levels0.dat"), Err(why));
    }
    outcomes
}

fn archive(data: &[u8]) -> Outcome {
    let archive = Archive::parse(data).map_err(text)?;
    for entry in archive.entries() {
        let failed = |e| format!("{}: {e}", entry.path);
        Picture::parse(&archive.read(entry).map_err(failed)?).map_err(failed)?;
    }
    Ok(format!("{} pictures", archive.entries().len()))
}

type Banks = BTreeMap<u16, (String, Bank)>;

fn bank_number(path: &str) -> Option<u16> {
    path.strip_suffix(".bnm")?.rsplit_once("bnk_")?.1.parse().ok()
}

/// Follows all references of a bank. A stream without a file is only mentioned.
fn check_bank(files: &Files, banks: &Banks, bank: &Bank) -> Outcome {
    let event = |r: Reference| Some(banks.get(&r.bank)?.1.events.get(usize::from(r.index)));
    let sound = |r: Reference| Some(banks.get(&r.bank)?.1.sounds.get(usize::from(r.index)));
    let mut sounds = Vec::new();
    for e in &bank.events {
        match e.action {
            Action::Play(r) => sounds.push(r),
            Action::Stop(r) if event(r).flatten().is_none() => {
                return Err(format!("event {r} does not exist"));
            }
            Action::Stop(_) | Action::StopAll => {}
        }
    }
    let mut missing = Vec::new();
    for s in &bank.sounds {
        match &s.content {
            Content::Sample(sample) => {
                let name = format!("/{}", sample.name.to_lowercase());
                let in_file = !matches!(sample.data, SampleData::Bank(_) | SampleData::BankApm(_));
                if in_file && !files.keys().any(|f| f.starts_with(SOUND) && f.ends_with(&name)) {
                    missing.push(&sample.name[..]);
                }
            }
            Content::Series(series) => sounds.extend(&series.sounds),
            Content::Switch { cases, .. } => sounds.extend(cases.iter().map(|c| c.1)),
            Content::Random { choices, .. } => sounds.extend(choices.iter().map(|c| c.sound)),
            Content::Sequence { steps, .. } => sounds.extend(steps.iter().map(|s| s.sound)),
        }
    }
    if let Some(r) = sounds.into_iter().find(|&r| sound(r).flatten().is_none()) {
        return Err(format!("sound {r} does not exist"));
    }
    let mut what = format!("{} events, {} sounds", bank.events.len(), bank.sounds.len());
    if !missing.is_empty() {
        what += &format!("; not on the disc: {}", missing.join(", "));
    }
    Ok(what)
}

/// Decodes every picture, and finds the sound that belongs to them in every language.
fn video(files: &Files, path: &str, data: &[u8]) -> Outcome {
    let avi = Avi::parse(data).map_err(text)?;
    if !avi.codec.eq_ignore_ascii_case(b"IV50") {
        return Err(format!("unknown pictures: {:?}", String::from_utf8_lossy(&avi.codec)));
    }
    let mut decoder = indeo::Decoder::new(avi.width, avi.height).map_err(text)?;
    for (i, frame) in avi.frames.iter().enumerate() {
        decoder.next(&data[frame.clone()]).map_err(|e| format!("picture {i}: {e}"))?;
    }
    let seconds = avi.frames.len() as f32 * avi.rate.1 as f32 / avi.rate.0 as f32;
    let name = path.rsplit('/').next().unwrap_or_default();
    for language in 0..video::LANGUAGES.len() as u16 {
        let number = video::sound_bank(name, language).ok_or("no sound is known for this video")?;
        let stored = files.get(&format!("{SOUND}bnk_{number}.bnm")).ok_or("its sound is missing")?;
        let bank = Bank::parse(stored).map_err(text)?;
        let Some(Content::Sample(sample)) = bank.sounds.first().map(|s| &s.content) else {
            return Err(format!("sound bank {number} does not begin with a sample"));
        };
        let frames = match &sample.data {
            SampleData::Bank(place) => place.len() / 2 / usize::from(sample.channels),
            SampleData::BankApm(place) => Apm::parse(&stored[place.clone()]).map_err(text)?.frames as usize,
            _ => return Err(format!("the sound in bank {number} is in another file")),
        };
        // Some of the US edition are two seconds shorter than their film.
        if (frames as f32 / sample.rate as f32 - seconds).abs() > 2.5 {
            return Err(format!("sound bank {number} is not as long as the pictures"));
        }
    }
    let (w, h) = (avi.width, avi.height);
    Ok(format!("{} pictures of {w} x {h}, {seconds:.1} seconds", avi.frames.len()))
}

/// The shared data, the pointer tables and all levels.
fn levels(files: &Files, outcomes: &mut BTreeMap<String, Outcome>) -> Result<(), String> {
    let get = |path: &str| files.get(path).ok_or_else(|| format!("{path} is missing"));
    let shared_path = format!("{LEVELS}fix");
    let table = |extension: &str| {
        let path = format!("{shared_path}.{extension}");
        PointerTable::parse(get(&path)?).map_err(|e| format!("{path}: {e}"))
    };
    let shared = Snapshot::parse(get(&format!("{shared_path}.sna"))?).map_err(text)?;
    let pointers = table("rtb")?;
    let shared = Source { snapshot: &shared, pointers: &pointers };
    let level = Level::build(shared, None).map_err(text)?;
    outcomes.insert(format!("{shared_path}.sna"), Ok(describe(&level)));
    let tables = [table("rtp")?, table("rts")?, table("rtt")?];
    for (name, t) in ["rtb", "rtp", "rts", "rtt"].iter().zip([&pointers].into_iter().chain(&tables))
    {
        let slots: usize = t.parts.iter().map(|p| p.slots.len()).sum();
        outcomes.insert(format!("{shared_path}.{name}"), Ok(format!("{slots} pointers")));
    }
    small_files(files, &shared_path, &tables, &level.shared_moves, outcomes);

    let tables = LevelTables::parse(get(&format!("{LEVELS}levels0.dat"))?).map_err(text)?;
    tables.check_all().map_err(text)?;
    let game = Description::parse(get("data/game.dsb")?).map_err(text)?;
    let names: Vec<String> = game
        .find(section::LEVELS, 0x1F)
        .filter_map(|values| match values {
            [Value::Text(name)] => Some(name.to_lowercase()),
            _ => None,
        })
        .collect();
    if names.len() != usize::from(tables.levels()) {
        return Err(format!("tables of {} levels, but {} names", tables.levels(), names.len()));
    }
    outcomes.insert(
        format!("{LEVELS}levels0.dat"),
        Ok(format!("pointer tables of {} levels", names.len())),
    );
    for (number, name) in (0..).zip(&names) {
        let path = format!("{LEVELS}{name}/{name}");
        let outcome = (|| {
            let snapshot = Snapshot::parse(get(&format!("{path}.sna"))?).map_err(text)?;
            let table = |kind| tables.table(number, kind).map_err(text);
            let pointers = table(Kind::Image)?;
            let own = Source { snapshot: &snapshot, pointers: &pointers };
            let level = Level::build(shared, Some(own)).map_err(text)?;
            let tables = [table(Kind::Globals)?, table(Kind::Sounds)?, table(Kind::Textures)?];
            small_files(files, &path, &tables, &level.level_moves, outcomes);
            Ok(describe(&level))
        })();
        outcomes.insert(format!("{path}.sna"), outcome);
    }
    Ok(())
}

fn describe(level: &Level) -> String {
    let pointers = level.image.relocs().map_or(0, <[u32]>::len);
    format!("{} blocks, {pointers} pointers", level.image.regions().len())
}

/// The variables, sound events and textures beside a level image.
fn small_files(
    files: &Files,
    path: &str,
    [globals, sounds, textures]: &[PointerTable; 3],
    moves: &Moves,
    outcomes: &mut BTreeMap<String, Outcome>,
) {
    let mut check = |extension: &str, read: &dyn Fn(&[u8]) -> duck_formats::Result<String>| {
        let path = format!("{path}.{extension}");
        if let Some(data) = files.get(&path) {
            outcomes.insert(path, read(data).map_err(text));
        }
    };
    check("gpt", &|data| {
        let mut variables = Globals::new(data, globals, moves)?;
        let values = variables.structure(data.len())?;
        variables.finish()?;
        let pointers = values.iter().filter(|v| v.target.is_some()).count();
        Ok(format!("{pointers} pointers in {} numbers", values.len()))
    });
    check("snd", &|data| Ok(format!("{} events", sound_slots(data, sounds, moves)?.len())));
    check("ptx", &|data| {
        let list = TextureList::parse(data, textures, moves)?;
        let used = list.textures.iter().filter(|t| t.target.is_some()).count();
        Ok(format!("{used} textures"))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_are_not_game_data() {
        assert!(matches!(without_reader("Setup.exe"), Some(Verdict::NotNeeded(_))));
        assert_eq!(without_reader("Data/World/Sound/a.apm"), None);
        assert_eq!(without_reader("Data/World/new.xyz"), None);
    }

    #[test]
    fn missing_and_bad_files_are_reported() {
        let files = [("data/a.cnt", &b"bad"[..]), ("data/world/sound/bnk_1.bnm", b"bad")];
        let files = files.map(|(path, data)| (path.to_string(), data.to_vec())).into();
        let outcomes = read_all(&files);
        assert_eq!(outcomes.len(), 3);
        assert!(outcomes.values().all(Result::is_err));
        assert_eq!(bank_number("data/world/sound/bnk_804.bnm"), Some(804));
    }
}
