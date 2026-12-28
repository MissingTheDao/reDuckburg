//! reDuckburg: without the game's files, or when asked for it, the setup; else the game.

// No black window of the console beside the game.
#![cfg_attr(windows, windows_subsystem = "windows")]

use duck_host::keep::Folder;
use duck_host::{log, tell, window};
use reduckburg::order::{is_for_setup, Order, HELP};
use reduckburg::places::{new_log, only_one, Places};
use reduckburg::start::{self, Asked, Fault};
use reduckburg::VERSION;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut order = match Order::read(std::env::args_os().skip(1)) {
        Ok(order) => order,
        Err(why) => {
            // Whoever started it from a desktop sees no output.
            tell!("{why}\n\n{HELP}");
            window::tell(&format!("{why}\n\n{HELP}"));
            return ExitCode::from(2);
        }
    };
    order.setup |= cfg!(windows) && std::env::current_exe().is_ok_and(|program| is_for_setup(&program));
    if order.help || order.version {
        let about = format!("reDuckburg {}{}", VERSION, if order.help { format!("\n\n{HELP}") } else { String::new() });
        if cfg!(windows) { window::tell(&about) } else { println!("{about}") }
        return ExitCode::SUCCESS;
    }
    log::note_panics();
    let done = Places::new(&order).and_then(|places| {
        new_log(&places.logs).into_iter().for_each(log::write_to);
        tell!("reDuckburg {} on {}, {}", VERSION, std::env::consts::OS, std::env::consts::ARCH);
        // What it leaves behind is not used any more: the program ends.
        let went = catch_unwind(AssertUnwindSafe(|| go(&order, &places)));
        went.unwrap_or_else(|_| {
            Err(format!("The program had a fault and had to end. Games that you have saved are not lost.\n\nWhat happened stands in the newest file in\n{}", places.logs.display()))
        })
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            tell!("{why}");
            window::tell(&why);
            ExitCode::FAILURE
        }
    }
}

/// The errors say what to do.
fn go(order: &Order, places: &Places) -> Result<(), String> {
    let _held = only_one(&places.saves)?;
    let folder = Folder::new(places.saves.clone());
    let kept = start::read_settings(&folder.read_settings().unwrap_or_default(), order.preset);
    let has_files = places.is_given || duck_importer::is_whole(&places.game);
    // Who closed the setup behind the copy has not chosen yet.
    let has_chosen = places.is_given || kept.preset.is_some() || order.preset.is_some();
    let mut asked = Asked { preset: order.preset, language: None };
    if order.setup || !has_files || !has_chosen {
        let wishes = duck_setup::Wishes {
            game: places.game.clone(),
            saves: places.saves.clone(),
            language: start::language_of(&kept.settings),
            fullscreen: kept.settings.fullscreen,
            preset: kept.preset,
            is_given: places.is_given,
        };
        let chosen = duck_setup::run(&wishes).map_err(|why| format!("The setup could not be shown.\n\n{}{why}", for_the_card(&why)))?;
        let Some(chosen) = chosen else {
            tell!("the setup was closed");
            return Ok(());
        };
        if let Err(why) = start::keep_choice(&folder, chosen.preset, chosen.language) {
            window::tell(&format!("Your choice could not be kept, so you will be asked again next time.\n\n{why}\n\n{}", places.saves.display()));
        }
        // Whoever has just chosen gets that, whatever the program was started with.
        asked = Asked { preset: Some(chosen.preset), language: chosen.language };
    }
    start::play(&places.data, folder, asked, order.record.as_deref()).map_err(|fault| explained(&fault, places))
}

fn for_the_card(why: &str) -> &'static str {
    if why.contains("Vulkan") {
        "A graphics card with a driver for Vulkan is needed. If yours should have one, a newer driver often helps.\n\n"
    } else {
        ""
    }
}

/// What to do about it comes first, then what the system says.
fn explained(Fault { why, is_of_files }: &Fault, places: &Places) -> String {
    const NOT_LOST: &str = "Games that you have saved are not lost.";
    if !is_of_files {
        return format!("The game cannot go on. {NOT_LOST}\n\n{}{why}", for_the_card(why));
    }
    let what = if places.is_given {
        "The folder named with --data has to hold the folder Data of the game's disc, and beside it the folder Donald with the films."
    } else if cfg!(windows) {
        "One of the game's files may be missing or damaged. If this comes again, open Setup beside the program and copy your disc anew."
    } else {
        "One of the game's files may be missing or damaged. If this comes again, start the program with --setup and copy your disc anew."
    };
    format!("The game cannot go on. {NOT_LOST}\n\n{what}\n\n{why}\n\nThe files of the game are in the folder\n{}", places.game.display())
}
