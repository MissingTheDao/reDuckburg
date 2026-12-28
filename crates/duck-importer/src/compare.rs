//! Which disc a source is, by the names and sizes of its files. Their sums are looked at while they are copied: a CD is read
//! only once.

use crate::known::{is_game_file, key, KnownDisc};
use crate::source::Opened;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Missing,
    /// It has this size instead.
    Size(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaultyFile {
    pub path: String,
    pub fault: Fault,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Looked<'a> {
    /// All files are there, with the right sizes.
    Known(&'a KnownDisc),
    /// All that is there belongs to this disc, but something is gone or cut off.
    Faulty(&'a KnownDisc, Vec<FaultyFile>),
    /// The game, but not a disc that is known. So many files have the name and size of the known disc that is nearest.
    Unknown { nearest: &'a KnownDisc, same: usize },
    /// Nothing of the game is there.
    OtherDisc,
}

/// The files that the game needs and that are not there in their right size.
pub fn faults(source: &Opened, disc: &KnownDisc) -> Vec<FaultyFile> {
    let sizes: HashMap<String, u64> = source.files.iter().map(|f| (key(&f.path), f.size)).collect();
    let fault = |path: &str, size| match sizes.get(&key(path)) {
        None => Some(Fault::Missing),
        Some(&other) => (other != size).then_some(Fault::Size(other)),
    };
    let faulty = disc.files.iter().filter_map(|f| Some(FaultyFile { path: f.path.clone(), fault: fault(&f.path, f.size)? }));
    faulty.collect()
}

pub fn look<'a>(source: &Opened, discs: &'a [KnownDisc]) -> Looked<'a> {
    let there: HashSet<String> = source.files.iter().map(|f| key(&f.path)).filter(|p| is_game_file(p)).collect();
    let is_of_the_game = |disc: &KnownDisc| disc.files.iter().any(|f| there.contains(&key(&f.path)));
    let compared = discs.iter().filter(|d| is_of_the_game(d)).map(|d| (d, faults(source, d)));
    let same = |(disc, faults): &(&KnownDisc, Vec<FaultyFile>)| disc.files.len() - faults.len();
    let Some(nearest) = compared.max_by_key(|c| (c.1.is_empty(), same(c))) else { return Looked::OtherDisc };
    let same = same(&nearest);
    let (disc, faults) = nearest;
    if faults.is_empty() {
        return Looked::Known(disc);
    }
    // A damaged copy has less than the disc. What has something else in it is another edition, however much is the same.
    let size = |path: &str| disc.files.iter().find(|f| f.path == path).map_or(0, |f| f.size);
    let is_lost = |f: &FaultyFile| match f.fault {
        Fault::Missing => true,
        Fault::Size(other) => other < size(&f.path),
    };
    let known: HashSet<String> = disc.files.iter().map(|f| key(&f.path)).collect();
    if faults.iter().all(is_lost) && there.is_subset(&known) && same * 2 >= disc.files.len() {
        Looked::Faulty(disc, faults)
    } else {
        Looked::Unknown { nearest: disc, same }
    }
}
