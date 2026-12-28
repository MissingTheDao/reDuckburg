//! Every page and every way through them, with a made-up importer: no disc, no window, no graphics card.

mod made_up;

use duck_seam::Texture;
use duck_settings::Preset;
use duck_setup::disc::{Place, Trouble};
use duck_setup::letters::Letters;
use duck_setup::pages::{fill, size, Act, Heard, Page, Press, Setup, Wish, SIZE};
use duck_setup::paint::{label, look_text, Fit, Loads, Painter, SMALLEST};
use duck_setup::words::{is_spoken, LANGUAGES, OFFERED};
use duck_setup::Done;
use made_up::*;
use osp_engine::draw::{DrawList, TextureId};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

#[test]
fn from_the_drive_to_the_game_with_nothing_but_the_confirming_key() {
    let folder = Folder::new();
    let made_up = MadeUp { drives: vec![Place::Folder("/media/DONALD".into())], ..MadeUp::default() };
    let mut setup = Setup::new(made_up, folder.game(), folder.saves(), 4);
    assert_eq!(selected(&setup), Act::Next);
    assert_eq!(press(&mut setup, Press::Confirm), None);
    wait(&mut setup, "the drive", |s| acts(s).contains(&Act::Drive(0)));
    assert_eq!(selected(&setup), Act::Drive(0));
    press(&mut setup, Press::Confirm);
    wait_for(&mut setup, Page::Found);
    let text = setup.view().text;
    assert!(["1834", "513 MB", &*folder.game().to_string_lossy()].iter().all(|part| text.contains(part)), "{text}");
    press(&mut setup, Press::Confirm);
    wait_for(&mut setup, Page::Look);
    assert!(folder.game().is_dir() && !part(&folder.game()).exists());
    assert_eq!(selected(&setup), Act::Look(Preset::Modern));
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Done);
    assert_eq!(press(&mut setup, Press::Confirm), Some(Wish::End(Some(Done { preset: Preset::Modern, language: Some(4) }))));
}

#[test]
fn the_log_says_how_far_the_player_came() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 4);
    assert_eq!(setup.step(), "Welcome");
    setup.hear(Heard::Path("/home/somebody/new.iso".into()));
    wait(&mut setup, "the answer", |s| *s.page() != Page::Looking);
    assert_eq!(setup.step(), "Trouble(Unknown)");
    setup.hear(Heard::Path("/home/somebody/many_holes.iso".into()));
    wait(&mut setup, "the answer", |s| *s.page() != Page::Looking);
    assert_eq!(setup.step(), "Trouble(Incomplete), 214 files of Europe (English, French, German, Spanish, Italian), 2003 re-release");
    setup.hear(Heard::Path("/home/somebody/good.iso".into()));
    wait_for(&mut setup, Page::Found);
    assert_eq!(setup.step(), "Found, Europe (English, French, German, Spanish, Italian), 2003 re-release, 1834 files, 513 MB");
    setup.hear(Heard::Path("/home/somebody/locked.iso".into()));
    wait_for(&mut setup, Page::Found);
    press(&mut setup, Press::Confirm);
    wait(&mut setup, "the fault", |s| matches!(s.page(), Page::Trouble(_)));
    let step = setup.step();
    assert!(step.starts_with("Trouble(Write)") && step.ends_with(": Protected") && !step.contains("/media"), "{step}");
}

#[test]
fn a_closed_window_is_told_apart_from_a_crash() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    assert_eq!(setup.closed(), "closed on Welcome");
    setup.hear(Heard::Path("/home/somebody/good.iso".into()));
    wait_for(&mut setup, Page::Found);
    press(&mut setup, Press::Confirm);
    // The made-up copy needs a look after it to go on, so this is still the page.
    assert_eq!(setup.closed(), "closed on Copying");
}

#[test]
fn original_can_be_chosen_and_changed_again() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp { is_whole: true, ..MadeUp::default() }, folder.game(), folder.saves(), 0);
    press(&mut setup, Press::Confirm);
    press(&mut setup, Press::Right);
    assert_eq!(selected(&setup), Act::Look(Preset::Original));
    press(&mut setup, Press::Confirm);
    // Back shows what was chosen.
    press(&mut setup, Press::Back);
    assert_eq!((setup.page().clone(), selected(&setup)), (Page::Look, Act::Look(Preset::Original)));
    press(&mut setup, Press::Confirm);
    assert_eq!(press(&mut setup, Press::Confirm), Some(Wish::End(Some(Done { preset: Preset::Original, language: Some(0) }))));
}

#[test]
fn opened_again_it_leads_past_the_disc_and_back_to_the_language() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp { is_whole: true, ..MadeUp::default() }, folder.game(), folder.saves(), 0);
    assert_eq!((setup.view().heading, selected(&setup)), (LANGUAGES[0].there, Act::Keep));
    click(&mut setup, Act::Language(LAST));
    assert_eq!(selected(&setup), Act::Keep);
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Look);
    press(&mut setup, Press::Back);
    assert_eq!(*setup.page(), Page::Welcome);
    press(&mut setup, Press::Confirm);
    press(&mut setup, Press::Confirm);
    // The last page says where everything lies.
    let text = setup.view().text;
    assert!([folder.game(), folder.saves()].iter().all(|path| text.contains(&*path.to_string_lossy())) && text.contains(if cfg!(windows) { "Setup" } else { "--setup" }), "{text}");
    assert_eq!(press(&mut setup, Press::Confirm), Some(Wish::End(Some(Done { preset: Preset::Modern, language: Some(LAST) }))));
}

#[test]
fn whoever_only_wants_another_language_keeps_the_look() {
    let folder = Folder::new();
    for (kept, chosen) in [(None, Preset::Modern), (Some(Preset::Modern), Preset::Modern), (Some(Preset::Original), Preset::Original)] {
        let made_up = MadeUp { is_whole: true, ..MadeUp::default() };
        let mut setup = Setup::new(made_up, folder.game(), folder.saves(), 0).preferring(kept);
        click(&mut setup, Act::Language(LAST));
        press(&mut setup, Press::Confirm);
        assert_eq!(selected(&setup), Act::Look(chosen));
        press(&mut setup, Press::Confirm);
        assert_eq!(press(&mut setup, Press::Confirm), Some(Wish::End(Some(Done { preset: chosen, language: Some(LAST) }))));
    }
}

#[test]
fn files_that_are_there_can_be_copied_anew() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp { is_whole: true, ..MadeUp::default() }, folder.game(), folder.saves(), 0);
    click(&mut setup, Act::CopyAnew);
    assert_eq!(*setup.page(), Page::Disc);
    copy(&mut setup, "good.iso");
    wait_for(&mut setup, Page::Look);
}

#[test]
fn a_disc_that_is_not_right_says_why_and_lets_the_player_choose_another() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    press(&mut setup, Press::Confirm);
    let first = [Act::TryAgain, Act::AnotherDisc];
    let with_list = [Act::TryAgain, Act::AnotherDisc, Act::MakeList];
    for (path, acts_there, says) in [
        ("/x/gone.iso", &first[..], "/x/gone.iso"),
        ("/x/scratched.iso", &first[..], "os error 5"),
        ("/x/other.iso", &first[..], "/x/other.iso"),
        ("/x/holes.iso", &with_list[..], "Haunted_3_1.sna"),
        ("/x/many_holes.iso", &with_list[..], "209"),
        ("/x/unread.iso", &first[..], "os error 5"),
        ("/x/cut.iso", &first[..], "/x/cut.iso"),
        ("/x/cue.iso", &first[..], "/x/cue.iso"),
        ("/x/panics.iso", &first[..], LANGUAGES[0].mistake_text),
        ("/x/new.iso", &[Act::MakeList, Act::AnotherDisc][..], LANGUAGES[0].unknown_text),
    ] {
        look_at(&mut setup, path);
        assert!(matches!(setup.page(), Page::Trouble(_)), "{path}: {:?}", setup.page());
        assert_eq!(acts(&setup), acts_there, "{path}");
        let text = setup.view().text;
        assert!(text.contains(says) && !text.contains("in English"), "{path}: {text}");
        press(&mut setup, Press::Back);
        assert_eq!(*setup.page(), Page::Disc);
    }
}

#[test]
fn trying_again_looks_at_the_same_disc() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    look_at(&mut setup, "/x/gone.iso");
    click(&mut setup, Act::TryAgain);
    assert_eq!(*setup.page(), Page::Looking);
    wait_for(&mut setup, Page::Trouble(Trouble::NotThere));
    assert!(setup.view().text.contains("/x/gone.iso"));
}

#[test]
fn an_unknown_edition_leaves_a_list_that_can_be_sent() {
    let folder = Folder::new();
    // Nothing is there yet at a first start.
    let mut setup = Setup::new(MadeUp::default(), folder.0.join("deeper").join("game"), folder.saves(), 0);
    let file = folder.0.join("deeper").join("unknown-disc.txt");
    look_at(&mut setup, "new.iso");
    assert!(!file.exists(), "nobody has asked for it");
    click(&mut setup, Act::MakeList);
    assert_eq!(*setup.page(), Page::Reading);
    wait_for(&mut setup, Page::List);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Data/Game.dsb 100, not 98, 72199b61\n");
    assert!(setup.view().text.contains(&*file.to_string_lossy()));
    assert_eq!(click(&mut setup, Act::ShowList), Some(Wish::ShowFile(file)));
}

#[test]
fn whoever_does_not_wait_for_the_list_gets_the_short_one() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    look_at(&mut setup, "new_slow.iso");
    click(&mut setup, Act::MakeList);
    wait(&mut setup, "some progress", |s| s.view().bar.is_some_and(|b| b > 0.0));
    press(&mut setup, Press::Back);
    wait_for(&mut setup, Page::List);
    assert_eq!(std::fs::read_to_string(folder.0.join("unknown-disc.txt")).unwrap(), "Data/Game.dsb 100, not 98\n");
}

#[test]
fn a_damaged_file_may_also_mean_another_edition() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    copy(&mut setup, "damaged.iso");
    wait(&mut setup, "the trouble", |s| matches!(s.page(), Page::Trouble(_)));
    let trouble = setup.page().clone();
    click(&mut setup, Act::MakeList);
    // There is no short list for it, so the player is back where they were.
    press(&mut setup, Press::Back);
    wait_for(&mut setup, trouble);
    click(&mut setup, Act::MakeList);
    wait_for(&mut setup, Page::List);
}

#[test]
fn a_list_that_cannot_be_written_is_not_promised() {
    let folder = Folder::new();
    std::fs::write(folder.0.join("file"), "").unwrap();
    let mut setup = Setup::new(MadeUp::default(), folder.0.join("file/game"), folder.saves(), 0);
    look_at(&mut setup, "new.iso");
    click(&mut setup, Act::MakeList);
    wait_for(&mut setup, Page::List);
    assert_eq!(acts(&setup), [Act::AnotherDisc]);
    assert_eq!(setup.view().text, LANGUAGES[0].list_failed_text);
}

#[test]
fn what_goes_wrong_while_copying_can_be_tried_again() {
    let folder = Folder::new();
    for (path, says) in [("full.iso", "513 MB"), ("full.iso", "511 MB"), ("unsaid.iso", "513 MB"), ("locked.iso", LONG), ("odd.iso", "os error 26"), ("wordless.iso", LONG), ("damaged.iso", "Haunted_3_1.sna")] {
        let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
        copy(&mut setup, path);
        wait(&mut setup, "the trouble", |s| matches!(s.page(), Page::Trouble(_)));
        assert!(setup.view().text.contains(says), "{path}: {}", setup.view().text);
        assert!(!folder.game().exists() && !part(&folder.game()).exists());
        click(&mut setup, Act::TryAgain);
        assert_eq!(*setup.page(), Page::Copying, "{path}");
        setup.end();
    }
    // A disc that was cleaned.
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    copy(&mut setup, "worn.iso");
    wait(&mut setup, "the trouble", |s| matches!(s.page(), Page::Trouble(Trouble::Read { .. })));
    click(&mut setup, Act::TryAgain);
    wait_for(&mut setup, Page::Look);
}

#[test]
fn copying_can_be_stopped_and_leaves_nothing() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    copy(&mut setup, "slow.iso");
    wait(&mut setup, "some progress", |s| s.view().bar.is_some_and(|b| b > 0.0));
    // A disc that falls on the window meanwhile changes nothing.
    setup.hear(Heard::Path("good.iso".into()));
    assert_eq!(*setup.page(), Page::Copying);
    press(&mut setup, Press::Back);
    assert_eq!(*setup.page(), Page::Stopping);
    assert!(acts(&setup).is_empty(), "Quit must not lie where Stop was a moment ago");
    assert_eq!(press(&mut setup, Press::Confirm), None);
    wait_for(&mut setup, Page::Found);
    assert!(!folder.game().exists() && !part(&folder.game()).exists());
}

#[test]
fn closing_the_window_while_copying_leaves_nothing() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    copy(&mut setup, "slow.iso");
    wait(&mut setup, "some progress", |s| s.view().bar.is_some_and(|b| b > 0.0));
    setup.end();
    assert!(!folder.game().exists() && !part(&folder.game()).exists());
}

#[test]
fn a_setup_that_ends_for_another_reason_leaves_nothing_either() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    copy(&mut setup, "slow.iso");
    wait(&mut setup, "some progress", |s| s.view().bar.is_some_and(|b| b > 0.0));
    drop(setup);
    assert!(!folder.game().exists() && !part(&folder.game()).exists());
}

#[test]
fn a_search_that_fails_finds_no_drive_and_can_be_repeated() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp { drives_panic: true, ..MadeUp::default() }, folder.game(), folder.saves(), 0);
    press(&mut setup, Press::Confirm);
    for _ in 0..3 {
        wait(&mut setup, "the end of the search", |s| !s.is_searching());
        click(&mut setup, Act::Search);
        assert!(setup.is_searching());
    }
}

#[test]
fn a_mistake_in_a_look_that_nobody_waits_for_disturbs_nobody() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    setup.hear(Heard::Path("panics.iso".into()));
    press(&mut setup, Press::Back);
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(150) {
        setup.look_after();
        assert_eq!(*setup.page(), Page::Disc);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_window_answers_while_a_drive_sleeps() {
    let folder = Folder::new();
    let drives = vec![Place::Folder("/media/DONALD".into())];
    let mut setup = Setup::new(MadeUp { drives, drives_take: Duration::from_millis(400), ..MadeUp::default() }, folder.game(), folder.saves(), 0);
    press(&mut setup, Press::Confirm);
    let before = setup.buttons();
    assert_eq!(acts(&setup), [Act::PickImage, Act::PickFolder, Act::Search, Act::Back]);
    // Who has chosen something keeps it when the drive comes.
    press(&mut setup, Press::Down);
    wait(&mut setup, "the drive", |s| acts(s).contains(&Act::Drive(0)));
    assert_eq!(selected(&setup), Act::PickFolder);
    assert_eq!(setup.buttons()[1..], before[..], "nothing moves under the mouse");
    assert_eq!(press(&mut setup, Press::Confirm), Some(Wish::PickFolder));
    // Whoever looks again gets the drive offered first.
    click(&mut setup, Act::Search);
    wait(&mut setup, "the drive", |s| !s.is_searching());
    assert_eq!(selected(&setup), Act::Drive(0));
}

#[test]
fn a_second_press_does_not_stop_what_the_first_began() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    setup.hear(Heard::Path("good.iso".into()));
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Looking);
    copy(&mut setup, "slow.iso");
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Copying);
    std::thread::sleep(Duration::from_millis(600));
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Stopping);
}

#[test]
fn nothing_is_copied_into_a_folder_that_the_player_named() {
    let folder = Folder::new();
    // It need not be an edition that we know.
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    setup.take_as_given();
    assert_eq!(selected(&setup), Act::Keep);
    assert!(!acts(&setup).contains(&Act::CopyAnew));
    setup.hear(Heard::Path("good.iso".into()));
    assert_eq!(*setup.page(), Page::Welcome);
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Look);
}

#[test]
fn going_back_while_a_disc_is_looked_at_stays_back() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    setup.hear(Heard::Path("good.iso".into()));
    press(&mut setup, Press::Back);
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(100) {
        setup.look_after();
        assert_eq!(*setup.page(), Page::Disc);
    }
}

#[test]
fn a_system_without_a_window_for_files_says_so() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    press(&mut setup, Press::Confirm);
    assert_eq!(click(&mut setup, Act::PickImage), Some(Wish::PickImage));
    setup.hear(Heard::NoDialog);
    assert_eq!(*setup.page(), Page::Trouble(Trouble::NoDialog));
    press(&mut setup, Press::Confirm);
    assert_eq!(*setup.page(), Page::Disc);
}

/// Any but the first, and one that is offered.
const LAST: u8 = OFFERED[OFFERED.len() - 1];

#[test]
fn whoever_chooses_a_language_without_speech_is_told() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 0);
    click(&mut setup, Act::Language(4));
    let view = setup.view();
    assert_eq!(view.text, if OFFERED.iter().all(|l| is_spoken(*l)) { "" } else { LANGUAGES[4].speech_in_english });
    let [left, top, width, height] = view.text_rect;
    for button in &view.buttons {
        let Act::Language(language) = button.act else { continue };
        let is_below = button.rect[0] == left && button.rect[2] == width && button.rect[1] >= top + height;
        assert_eq!(is_below, !is_spoken(language), "{}", button.label);
    }
    assert_eq!(view.buttons.iter().filter(|b| matches!(b.act, Act::Language(_))).count(), OFFERED.len());
}

#[test]
fn the_language_changes_at_once() {
    let folder = Folder::new();
    let mut setup = Setup::new(MadeUp::default(), folder.game(), folder.saves(), 200);
    assert_eq!(setup.view().heading, LANGUAGES[0].welcome, "a number that no language has");
    click(&mut setup, Act::Language(4));
    assert_eq!(setup.view().heading, LANGUAGES[4].welcome);
    assert_eq!(selected(&setup), Act::Next);
    // Every button can be reached with the arrows.
    let (mut reached, mut open) = (BTreeSet::new(), vec![setup.view().selected]);
    while let Some(i) = open.pop() {
        if !reached.insert(i) {
            continue;
        }
        for way in [Press::Up, Press::Down, Press::Left, Press::Right] {
            let [left, top, width, height] = setup.buttons()[i].rect;
            setup.hear(Heard::Point([left + width / 2.0, top + height / 2.0]));
            press(&mut setup, way);
            open.push(setup.view().selected);
        }
    }
    assert_eq!(reached.len(), setup.buttons().len());
    assert_eq!(click(&mut setup, Act::Quit), Some(Wish::End(None)));
}

#[test]
fn what_is_filled_in_is_not_filled_in_again() {
    assert_eq!(fill("{a} {b} {c} {", &[("a", "{b}"), ("b", "2")]), "{b} 2 {c} {");
    assert_eq!([0, 1, 1_000_000, 1_000_001].map(size), ["0 MB", "1 MB", "1 MB", "2 MB"]);
}

#[test]
fn the_font_has_every_letter_of_every_language() {
    let letters = Letters::new().unwrap();
    // It must also say no, or the test is worth nothing.
    assert!(!letters.has('\u{e000}') && !letters.has('\u{4e2d}'));
    // Digits, signs of paths and sizes, and the letters of file names in these languages.
    const SIGNS: &str = "0123456789 %.,:;!?()[]{}<>/\\_-+=&#@~'\"*|$^`abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const NORTH_AND_OTHERS: &str = "åäöÅÄÖæøÆØéèêëÉÈÊàâÀÂçÇîïôœŒùûüÜßñÑ¿¡áíóúìòšžŠŽ";
    let missing = |text: &str| text.chars().filter(|c| *c != '\n' && !letters.has(*c)).collect::<String>();
    assert_eq!(missing(SIGNS) + &missing(NORTH_AND_OTHERS), "");
    for words in &LANGUAGES {
        for (name, text) in words.all() {
            assert_eq!(missing(text), "", "{}, {name}", words.name);
        }
    }
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

#[test]
fn every_page_can_be_read_in_every_language() {
    let (painter, letters) = (Painter::new().unwrap(), Letters::new().unwrap());
    let mut wrong = vec![];
    for (page, view) in OFFERED.iter().copied().flat_map(all_pages) {
        let mut say = |what: String| wrong.push(format!("{page}: {what}"));
        let labels = view.buttons.iter().map(|b| b.label.as_str());
        let abouts = view.buttons.iter().filter_map(|b| b.about);
        for text in labels.chain(abouts).chain([view.heading, &view.text]) {
            let missing: String = text.chars().filter(|c| *c != '\n' && !letters.has(*c)).collect();
            if !missing.is_empty() {
                say(format!("no letters for {missing:?}"));
            }
            if text.contains(['{', '}']) {
                say(format!("left as it is: {text:?}"));
            }
        }
        let (size, _) = painter.fitting(&view.text, view.text_rect);
        if size < SMALLEST {
            say(format!("text with letters of {size}: {}", view.text));
        }
        let heading = painter.fitting_word(view.heading, 26.0, SIZE[0] - 60.0);
        if heading < 18.0 {
            say(format!("heading with letters of {heading}"));
        }
        for (i, button) in view.buttons.iter().enumerate() {
            let is_path = matches!(button.act, Act::Drive(_));
            let least = if is_path { SMALLEST } else { 12.0 };
            let width = button.rect[2];
            let size = if is_path { painter.fitting_line(&button.label, 16.0, width - 20.0) } else { painter.fitting_word(&label(button), 19.0, width) };
            if size < least {
                say(format!("{:?} with letters of {size}", button.label));
            }
            if let Some(about) = button.about.map(|a| painter.fitting(a, look_text(button.rect)).0).filter(|s| *s < SMALLEST) {
                say(format!("{:?}: sentence with letters of {about}", button.label));
            }
            let [left, top, width, height] = button.rect;
            assert!(left >= 0.0 && top >= 80.0 && left + width <= SIZE[0] && top + height <= 440.0, "{page}: {button:?}");
            assert!(view.buttons[..i].iter().all(|b| !overlap(b.rect, button.rect)), "{page}: {button:?}");
            assert!(view.text.is_empty() || !overlap(view.text_rect, button.rect), "{page}: {button:?}");
        }
    }
    assert!(wrong.is_empty(), "{} things:\n{}", wrong.len(), wrong.join("\n"));
}

/// As the renderer keeps them.
fn take_in(there: &mut HashMap<TextureId, Texture>, list: &DrawList, loads: Loads) {
    let mut new = BTreeSet::new();
    for (id, texture) in loads.textures {
        assert_eq!(texture.rgba.len(), (texture.width * texture.height * 4) as usize);
        assert!(new.insert(id.0), "{id:?} is taken twice");
        there.insert(id, texture);
    }
    for item in list.views.iter().flat_map(|v| &v.items) {
        assert!(item.material.texture.is_none_or(|id| there.contains_key(&id)), "{:?} was never loaded", item.material.texture);
    }
}

#[test]
fn every_pad_has_pictures_for_what_its_buttons_do() {
    use duck_host::controls::Part;
    use duck_host::{buttons, glyph::Family};
    let letters = Letters::new().unwrap().for_buttons();
    let font = buttons::Font::new(letters.iter().map(Some)).expect("letters for the buttons");
    let of_pads = Family::ALL.into_iter().flat_map(|f| [Part::LeftStick, Part::South, Part::East].map(|p| format!("{}/{}", f.folder(), f.glyph(p).name)));
    for name in of_pads.chain(["arrows", "enter", "esc"].map(|key| format!("keyboard/{key}"))) {
        let picture = buttons::draw(&name, &font, 40).unwrap_or_else(|| panic!("no picture of {name}"));
        assert!(picture.rgba.chunks_exact(4).any(|t| t[3] > 200), "{name} is empty");
    }
}

#[test]
fn everything_that_is_drawn_was_loaded() {
    let mut painter = Painter::new().unwrap();
    let mut there = HashMap::new();
    let mut list = DrawList::default();
    let fit = Fit::new((1120, 700), (1120, 700));
    // Two languages are more texts than are kept at once.
    for (_, view) in [0, 4].into_iter().flat_map(all_pages) {
        for hand in [None, Some(duck_host::glyph::Family::PlayStation), Some(duck_host::glyph::Family::Generic)] {
            let (drawn, loads) = painter.paint(&view, &LANGUAGES[0], fit, hand, None, list);
            list = drawn;
            take_in(&mut there, &list, loads);
        }
    }
    // The bar moves on for a long time.
    let mut view = all_pages(0).into_iter().find(|p| p.0.ends_with("copying")).unwrap().1;
    for i in 0..1000 {
        view.text = format!("{i} MB");
        let (drawn, loads) = painter.paint(&view, &LANGUAGES[0], fit, None, None, list);
        list = drawn;
        take_in(&mut there, &list, loads);
    }
    assert!(there.len() < 400, "{} pictures", there.len());
}

#[test]
fn the_mouse_finds_the_page_in_a_window_of_any_shape() {
    for (window, picture, corner, end) in [
        ((640, 480), (640, 480), [0.0, 0.0], [640.0, 480.0]),
        ((1920, 1080), (1920, 1080), [240.0, 0.0], [1680.0, 1080.0]),
        // Narrower than the original's shape: black above and below.
        ((600, 900), (600, 450), [0.0, 225.0], [600.0, 675.0]),
    ] {
        let fit = Fit::new(window, picture);
        assert_eq!((fit.on_page(corner), fit.on_page(end)), ([0.0, 0.0], SIZE), "{window:?}");
    }
}
