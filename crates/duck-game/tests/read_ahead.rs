//! What is read before the game asks for it: `DUCK_DATA=<the disc's Data folder> cargo test -p duck-game --test read_ahead -- --ignored`

use duck_formats::description::Description;
use duck_game::journey::first_passage;
use duck_game::level_start::{files_of, find_in, level_names, open, read_from};
use duck_game::sounds::load;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Smaller ones take no time worth a thread.
const LARGE: u64 = 1 << 20;

#[test]
#[ignore = "needs the disc"]
fn every_large_file_that_a_level_reads_is_read_ahead() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let (mut late, mut in_vain) = (BTreeSet::new(), BTreeSet::new());
    for level in &names {
        let asked = RefCell::new(BTreeSet::new());
        let read = |path: &str| {
            let content = read_from(&data, path)?;
            asked.borrow_mut().insert(find_in(&data, path)?);
            Ok(content)
        };
        let start = open(level, first_passage(1).random, read).unwrap();
        load(&start.events, "english", read).unwrap();
        let ahead: BTreeSet<_> = files_of(&data, level, false).into_iter().collect();
        assert!(ahead.iter().any(|path| path.ends_with("LEVELS0.DAT")));
        let asked = asked.into_inner();
        let is_large = |path: &PathBuf| std::fs::metadata(path).unwrap().len() >= LARGE;
        late.extend(asked.difference(&ahead).filter(|p| is_large(p)).map(|path| (level.clone(), path.clone())));
        in_vain.extend(ahead.difference(&asked).map(|path| (level.clone(), path.clone())));
    }
    // The single streams: only the events of the level know them.
    late.retain(|(_, path)| path.extension().is_none_or(|end| end != "apm"));
    assert_eq!(late, BTreeSet::new());
    assert_eq!(in_vain, BTreeSet::new(), "waiting for these would be for nothing");
    assert!(names.len() > 25);
}
