//! The list that a player can send when their disc is not known: what differs from the nearest known disc, and names, sizes
//! and, if there is time for them, sums of all files of the game. With the sums the disc can become a known one.
//!
//! Nothing else may get into it: no path or name of the player's computer or drive, no date, and nothing that the system
//! says about an error.

use crate::compare::{faults, Fault};
use crate::copying::{GoOn, Progress};
use crate::known::{is_game_file, key, KnownDisc};
use crate::sha1::{hex, Digest, Sha1};
use crate::source::{Opened, ReadError};
use crate::system::Quiet;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// The original program tells editions apart like nothing else.
fn is_program(path: &str) -> bool {
    matches!(key(path).split_once('/'), Some(("donald", name)) if name.ends_with(".exe") && !name.contains('/'))
}

fn belongs(path: &str) -> bool {
    is_game_file(path) || is_program(path)
}

/// The sums of the files of the game by the key of their path; none for a file that cannot be read.
pub type Sums = HashMap<String, Option<Digest>>;

/// Reads all files of the game. `None` if `go_on` ended it.
pub fn sums(source: &mut Opened, go_on: &mut GoOn) -> Option<Sums> {
    let _quiet = Quiet::new();
    let files: Vec<(usize, String, u64)> =
        source.files.iter().enumerate().filter(|(_, f)| belongs(&f.path)).map(|(i, f)| (i, f.path.clone(), f.size)).collect();
    let all: u64 = files.iter().map(|f| f.2).sum();
    let mut before = 0;
    let mut sums = Sums::new();
    for (number, path, size) in &files {
        let mut sum = Sha1::default();
        let mut done = before;
        let read = source.read(*number, |piece| {
            sum.update(piece);
            done += piece.len() as u64;
            if go_on(Progress { done, all, file: path }) { Ok(()) } else { Err(()) }
        });
        let sum = match read {
            Ok(()) => Some(sum.finish()),
            Err(ReadError::Source(_)) => None,
            Err(ReadError::Sink(())) => return None,
        };
        sums.insert(key(path), sum);
        before += size;
    }
    Some(sums)
}

/// Without `sums`, from names and sizes alone.
pub fn describe(source: &Opened, discs: &[KnownDisc], sums: Option<&Sums>) -> String {
    let mut lines = vec!["reDuckburg: files of a disc of the game".to_string()];
    let sum_of = |path: &str| sums.and_then(|s| s.get(&key(path)));
    let nearest = discs
        .iter()
        .map(|d| (d, faults(source, d)))
        .min_by_key(|(disc, faults)| (faults.len() == disc.files.len(), faults.len()));
    if let Some((disc, faults)) = nearest {
        lines.push(format!("\ncompared with: {}", disc.name));
        let faults: HashMap<&str, &Fault> = faults.iter().map(|f| (f.path.as_str(), &f.fault)).collect();
        let mut same = 0;
        for file in &disc.files {
            let path = &file.path;
            match (faults.get(path.as_str()), sum_of(path)) {
                (Some(Fault::Missing), _) => lines.push(format!("missing: {path}")),
                (Some(Fault::Size(size)), _) => lines.push(format!("other size: {path} ({size} instead of {})", file.size)),
                (None, Some(None)) => lines.push(format!("not readable: {path}")),
                (None, Some(Some(sum))) if *sum != file.sum => lines.push(format!("other content: {path}")),
                (None, _) => same += 1,
            }
        }
        let known: HashSet<String> = disc.files.iter().map(|f| key(&f.path)).collect();
        for file in source.files.iter().filter(|f| is_game_file(&f.path) && !known.contains(&key(&f.path))) {
            lines.push(format!("not on that disc: {}", file.path));
        }
        let by = if sums.is_some() { "" } else { ", by names and sizes" };
        lines.push(format!("the same: {same} of {}{by}", disc.files.len()));
    }
    lines.push("\nall files:".into());
    for file in source.files.iter().filter(|f| belongs(&f.path)) {
        // A dash where there is no sum.
        let sum = sum_of(&file.path).and_then(|s| s.as_ref()).map_or("-".into(), hex);
        lines.push(format!("{sum} {} {}", file.size, file.path));
    }
    let mut text = String::new();
    lines.iter().for_each(|line| writeln!(text, "{line}").expect("a string takes everything"));
    text
}
