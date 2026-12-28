//! The program around the game: what it is asked for, where its files are, and the start of the game from them.

pub mod gaps;
pub mod order;
pub mod places;
pub mod start;

/// A package may have a longer version than the crate: 0.1.0-test.
pub const VERSION: &str = match option_env!("REDUCKBURG_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
