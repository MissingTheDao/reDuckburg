//! The log: every line goes to the error output, and to a file if there is one. On Windows a program with a window has no such output.

use std::fmt::Arguments;
use std::fs::File;
use std::io::Write;
use std::sync::{Mutex, PoisonError};

static FILE: Mutex<Option<File>> = Mutex::new(None);

/// From now on the lines are written into this file, too.
pub fn write_to(file: File) {
    *FILE.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
}

/// Unlike `eprintln!` it does not end the program when the line cannot be written: a disk can be full.
pub fn line(what: Arguments) {
    let _ = writeln!(std::io::stderr(), "{what}");
    if let Some(file) = &mut *FILE.lock().unwrap_or_else(PoisonError::into_inner) {
        // In one piece, so that no other program's reading sees half of it.
        let _ = file.write_all(format!("{what}\n").as_bytes());
    }
}

/// A fault of the program itself also stands in the log then, and where it was.
pub fn note_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |about| {
        // Not through `line`: the fault may have come while it had the file.
        if let Ok(mut file) = FILE.try_lock() {
            if let Some(file) = &mut *file {
                let _ = writeln!(file, "A FAULT OF THE PROGRAM: {about}");
            }
        }
        usual(about);
    }));
}
