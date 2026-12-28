//! A setting that nothing reads promises what is not there.

use duck_settings::{Preset, Settings};
use std::path::Path;

fn sources(folder: &Path, all: &mut String) {
    for entry in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap()) {
        let (path, name) = (entry.path(), entry.file_name());
        if path.is_dir() {
            // What only tests read does nothing for a player.
            if name != "tests" && name != "examples" {
                sources(&path, all);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            // Neither do the tests at the end of a file, nor what is said about it.
            let text = std::fs::read_to_string(&path).unwrap();
            let text = text.split("#[cfg(test)]").next().unwrap();
            text.lines().filter(|l| !l.trim_start().starts_with("//")).for_each(|l| all.extend([l, "\n"]));
        }
    }
}

#[test]
fn every_setting_is_read_by_the_program() {
    let mut all = String::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), &mut all);
    let is_read = |name: &str| {
        let what = format!(".{name}");
        all.match_indices(&what).any(|(at, _)| {
            let rest = &all[at + what.len()..];
            let is_whole = !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
            // Writing it is not reading it; `==` compares, and `=>` ends a condition.
            let rest = rest.trim_start();
            is_whole && (!rest.starts_with('=') || rest.starts_with("==") || rest.starts_with("=>"))
        })
    };
    let text = Settings::new(Preset::Modern).write();
    let names: Vec<&str> = text.lines().filter_map(|l| Some(l.split_once('=')?.0.trim())).collect();
    assert!(names.len() > 20, "{names:?}");
    let unread: Vec<&str> = names.into_iter().filter(|n| !is_read(n)).collect();
    assert!(unread.is_empty(), "{unread:?}");
}
