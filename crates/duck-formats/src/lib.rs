//! Readers for the data files on the player's disc.
//!
//! Every reader takes bytes and gives back plain values. A reader accepts a file only when every
//! byte of it is explained; cut or altered input is an error, never a guess.

pub mod archive;
pub mod bytes;
pub mod description;
pub mod level;
pub mod level_files;
pub mod level_tables;
pub mod options;
pub mod packed;
pub mod pointers;
pub mod scramble;
pub mod snapshot;
pub mod sound;
pub mod texture;
pub mod video;

pub use bytes::{Error, Result};
