//! Which edition of the game a test needs.

use duck_game::level_start::read_from;
use std::path::PathBuf;

/// Size of the shared table of pointers on the European disc. The US edition's is 16 bytes shorter.
const EUROPEAN: usize = 140_723;

/// Whether `DUCK_DATA` is of the European edition.
pub fn is_european() -> bool {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    read_from(&data, "World/Levels/FIX.rtb").unwrap().len() == EUROPEAN
}

/// Whether `DUCK_DATA` is of another edition than the European one, with which all our plays and dumps were recorded. Then it says that the test did not run:
/// some scripts and the map's camera are others there, so a play need not go the same way. `DUCK_OWN_PLAY=1`: the play was made with these very files.
pub fn is_not_that_of_the_plays() -> bool {
    let is_another = !is_european() && std::env::var_os("DUCK_OWN_PLAY").is_none();
    if is_another {
        eprintln!("NOT RUN: this test goes by what was recorded with the European edition, and needs its files.");
    }
    is_another
}
