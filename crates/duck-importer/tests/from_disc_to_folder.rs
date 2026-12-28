//! From a disc to the folder of the game, with small discs built here.

mod common;

use common::{image_of, raw_image, raw_image_of_mode_2};
use duck_importer::known::{discs, KnownDisc, KnownFile};
use duck_importer::report;
use duck_importer::sha1::{hex, Digest, Sha1};
use duck_importer::source::Opened;
use duck_importer::{copy, drives, full_report, full_report_among, is_whole, is_whole_among, look_among, look_at};
use duck_importer::{CopyError, Files as SingleFiles, Found, Progress, Refusal, Source};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// This program puts it into every folder it makes.
const NOTE: &str = "reduckburg.txt";

type Files = Vec<(String, Vec<u8>)>;

fn sum(content: &[u8]) -> Digest {
    let mut sum = Sha1::default();
    sum.update(content);
    sum.finish()
}

/// Four files of the game, one of them larger than what is read at once, and three that the game does not need.
fn files() -> Files {
    let long: Vec<u8> = (0..700_001u32).map(|n| (n * 7 / 3) as u8).collect();
    let files: [(&str, &[u8]); 7] = [
        ("Data/Game.dsb", b"settings"),
        ("Data/World/Levels/One/One.sna", b"level one"),
        ("Data/World/Sound/a.apm", &long),
        ("Donald/Intro.avi", b"a film"),
        ("Donald/Donald.exe", b"program"),
        ("Data/World/Sound/notes.txt", b"notes"),
        ("Setup.exe", b"setup"),
    ];
    files.map(|(path, content)| (path.to_string(), content.to_vec())).into()
}

/// The one disc that is known here.
fn known() -> &'static [KnownDisc] {
    static KNOWN: LazyLock<Vec<KnownDisc>> = LazyLock::new(|| {
        let file = |(path, content): (String, Vec<u8>)| KnownFile { path, size: content.len() as u64, sum: sum(&content) };
        vec![KnownDisc { name: "Test disc".into(), files: files().into_iter().take(4).map(file).collect() }]
    });
    &KNOWN
}

fn changed(path: &str, content: Option<&[u8]>) -> Files {
    let mut files = files();
    files.retain(|f| f.0 != path);
    files.extend(content.map(|c| (path.to_string(), c.to_vec())));
    files
}

/// A folder of its own for each test, gone afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn put(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn folder(&self, name: &str, files: &Files) -> PathBuf {
        for (path, content) in files {
            self.put(&format!("{name}/{path}"), content);
        }
        self.0.join(name)
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.0.join(folder)).unwrap();
        let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The folder as a source, and what was found in it.
fn found(folder: &Path) -> (Source, Found) {
    let source = Source::Folder(folder.into());
    let found = look_among(&source, known()).unwrap();
    (source, found)
}

#[test]
fn a_single_file_is_given_only_if_it_is_exactly_the_one_of_the_list() {
    let scratch = Scratch::new("single");
    let same_size = |content: &[u8]| vec![b'x'; content.len()];
    let good = scratch.folder("good", &files());
    let bad = scratch.folder("bad", &changed("Data/World/Levels/One/One.sna", Some(&same_size(b"level one"))));
    let open = |folder: &Path| SingleFiles::open_among(&Source::Folder(folder.into()), known());
    let mut from_good = open(&good).unwrap();
    assert_eq!(from_good.read("data/GAME.dsb").unwrap(), b"settings");
    assert_eq!(from_good.read("Data/World/Sound/a.apm").unwrap(), files()[2].1);
    assert_eq!(from_good.read("Setup.exe").unwrap_err().kind(), ErrorKind::NotFound, "it is not on the list");
    let mut from_bad = open(&bad).unwrap();
    assert_eq!(from_bad.read("Data/World/Levels/One/One.sna").unwrap_err().kind(), ErrorKind::InvalidData);
    assert_eq!(from_bad.read("Data/Game.dsb").unwrap(), b"settings");
    // Cut short, or taken away, after it was looked at.
    fs::write(good.join("Data/Game.dsb"), b"set").unwrap();
    assert!(from_good.read("Data/Game.dsb").is_err());
    fs::remove_file(good.join("Data/Game.dsb")).unwrap();
    assert!(from_good.read("Data/Game.dsb").is_err());
    assert!(open(&scratch.folder("other", &changed("Data/Game.dsb", None))).is_err(), "a disc that is not whole");
}

fn copy_from(folder: &Path, target: &Path) -> Result<(), CopyError> {
    let (source, found) = found(folder);
    copy(&source, &found, target, &mut |_| true)
}

fn assert_whole(target: &Path) {
    assert!(is_whole_among(target, known()));
    for (path, content) in files().into_iter().take(4) {
        assert!(fs::read(target.join(&path)).unwrap() == content, "{path}");
    }
}

#[test]
fn every_kind_of_source_gives_the_same_folder() {
    let scratch = Scratch::new("kinds");
    let image = image_of(&files());
    let cue = b"FILE \"C:\\dumps\\RAW.BIN\" BINARY\r\n  TRACK 01 MODE1/2352\r\n";
    let cue_of_mode_2 = b"FILE \"mode 2.bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n";
    // As another system may show the names.
    let other_case = files().into_iter().map(|(path, content)| (path.to_uppercase(), content)).collect();
    let sources = [
        Source::Image(scratch.put("plain.iso", &image)),
        Source::Image(scratch.put("Raw.bin", &raw_image(&image))),
        Source::Image(scratch.put("raw.cue", cue)),
        Source::Image(scratch.put("Mode 2.bin", &raw_image_of_mode_2(&image))),
        Source::Image(scratch.put("mode 2.cue", cue_of_mode_2)),
        Source::Folder(scratch.folder("disc", &files())),
        Source::Folder(scratch.folder("upper", &other_case)),
        // Some choose a folder inside.
        Source::Folder(scratch.0.join("disc/Data")),
        Source::Folder(scratch.0.join("disc/Donald")),
    ];
    for (number, source) in sources.iter().enumerate() {
        let found = look_among(source, known()).unwrap();
        let size = known()[0].size();
        assert_eq!((found.edition, found.files, found.bytes), ("Test disc", 4, size), "{source:?}");
        let target = scratch.0.join(format!("out/{number}/game"));
        let mut told = vec![];
        copy(source, &found, &target, &mut |p: Progress| {
            told.push((p.done, p.all, p.file.to_string()));
            true
        })
        .unwrap();
        assert_whole(&target);
        assert_eq!(scratch.names(&format!("out/{number}")), ["game", "game.lock"]);
        assert_eq!(scratch.names(&format!("out/{number}/game")), ["Data", "Donald", NOTE]);
        assert_eq!(scratch.names(&format!("out/{number}/game/Donald")), ["Intro.avi"]);
        assert!(told.is_sorted_by_key(|p| p.0));
        assert_eq!(told.last().unwrap(), &(size, size, "Donald/Intro.avi".to_string()));
    }
}

#[test]
fn what_is_no_source() {
    let scratch = Scratch::new("none");
    let image = |path: PathBuf| look_among(&Source::Image(path), known()).unwrap_err();
    assert!(matches!(image(scratch.0.join("nothing.iso")), Refusal::NotThere));
    let cue = image(scratch.put("a.cue", b"FILE \"gone.bin\" BINARY"));
    assert!(matches!(&cue, Refusal::NotReadable(why) if why.to_string().contains("gone.bin")), "{cue}");
    assert!(matches!(image(scratch.put("b.cue", b"hello")), Refusal::NotReadable(_)));
    assert!(matches!(image(scratch.put("a.iso", b"hello")), Refusal::NotTheGame));
    let whole = image_of(&files());
    let cut = image(scratch.put("cut.iso", &whole[..whole.len() - 2048]));
    assert!(matches!(&cut, Refusal::NotReadable(why) if why.to_string().contains("incomplete")), "{cut}");
    // Any folder can be chosen, and what is in it is nobody's business.
    scratch.put("home/letters/Data/Game.dsb", b"private");
    let home = scratch.0.join("home");
    assert!(Opened::open(&home).is_ok_and(|o| o.files.is_empty()));
    assert!(matches!(look_among(&Source::Folder(home), known()), Err(Refusal::NotTheGame)));
}

#[test]
fn damaged_and_unknown_are_told_apart() {
    let scratch = Scratch::new("apart");
    let film = "Donald/Intro.avi";
    let look = |name: &str, files: Files| look_among(&Source::Folder(scratch.folder(name, &files)), known());
    let with = |mut files: Files| {
        files.push(("Data/World/Sound/b.apm".into(), b"new".to_vec()));
        files
    };
    for (name, files) in [("gone", changed(film, None)), ("cut", changed(film, Some(b"a fi")))] {
        match look(name, files) {
            Err(Refusal::Incomplete { edition: "Test disc", wrong }) => assert_eq!(wrong, [film], "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
    for (name, files, same) in [
        ("longer", changed(film, Some(b"another film")), 3),
        ("other", with(changed(film, None)), 3),
        ("little", files().into_iter().take(1).collect(), 1),
    ] {
        match look(name, files) {
            Err(Refusal::UnknownEdition { report }) => {
                assert!(report.contains(&format!("the same: {same} of 4, by names and sizes")), "{name}: {report}");
            }
            other => panic!("{name}: {other:?}"),
        }
    }
    // Everything that is needed is there.
    assert!(look("more", with(files())).is_ok());
}

#[test]
fn a_disc_that_changes_after_the_look() {
    let scratch = Scratch::new("later");
    let (source, found) = found(&scratch.folder("disc", &files()));
    let target = scratch.0.join("out/game");
    fs::remove_file(scratch.0.join("disc/Donald/Intro.avi")).unwrap();
    match copy(&source, &found, &target, &mut |_| true) {
        Err(CopyError::Read { file, why }) => {
            assert_eq!((file.as_str(), why.kind()), ("Donald/Intro.avi", ErrorKind::NotFound));
        }
        other => panic!("{other:?}"),
    }
    fs::remove_dir_all(scratch.0.join("disc")).unwrap();
    let result = copy(&source, &found, &target, &mut |_| true);
    assert!(matches!(result, Err(CopyError::Read { why, .. }) if why.kind() == ErrorKind::NotFound));
    assert!(!scratch.0.join("out").exists(), "nothing was begun");
}

#[test]
fn a_changed_file_is_found_and_the_others_are_not_copied_again() {
    let scratch = Scratch::new("changed");
    let film = "Donald/Intro.avi";
    let target = scratch.0.join("game");
    let result = copy_from(&scratch.folder("bad", &changed(film, Some(b"A film"))), &target);
    assert!(matches!(result, Err(CopyError::Damaged { file }) if file == film));
    assert!(!target.exists());
    assert!(!scratch.0.join("game.unfinished").join(film).exists());
    // The second source is wrong where the first was right: nobody looks there again.
    copy_from(&scratch.folder("good", &changed("Data/Game.dsb", Some(b"SETTINGS"))), &target).unwrap();
    assert_whole(&target);
}

#[test]
fn a_damaged_sector_is_named_with_its_file() {
    let scratch = Scratch::new("sector");
    let mut image = raw_image(&image_of(&files()));
    let at = image.windows(6).position(|w| w == b"a film").unwrap();
    image[at] ^= 1;
    let source = Source::Image(scratch.put("raw.bin", &image));
    let found = look_among(&source, known()).unwrap();
    match copy(&source, &found, &scratch.0.join("game"), &mut |_| true) {
        Err(CopyError::Read { file, why }) => {
            assert_eq!(file, "Donald/Intro.avi");
            assert!(why.to_string().contains(&format!("sector {}", at / 2352)), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn stopped_by_the_player() {
    let scratch = Scratch::new("stopped");
    let (source, found) = found(&scratch.folder("disc", &files()));
    let target = scratch.0.join("game");
    let mut pieces = 0;
    let result = copy(&source, &found, &target, &mut |p: Progress| {
        // In the long file, which is the third.
        pieces += usize::from(p.file.ends_with(".apm"));
        pieces < 2
    });
    assert!(matches!(result, Err(CopyError::Stopped)));
    assert_eq!(pieces, 2);
    assert_eq!(scratch.names(""), ["disc", "game.lock"]);
}

#[test]
fn cut_off_in_the_middle_and_begun_again() {
    let scratch = Scratch::new("cut");
    let disc = scratch.folder("disc", &files());
    let target = scratch.0.join("game");
    // One file is whole, one half, and one has the right size but not the right content.
    scratch.put("game.unfinished/reduckburg.txt", b"");
    scratch.put("game.unfinished/Data/World/Levels/One/One.sna", b"level one");
    scratch.put("game.unfinished/Data/World/Sound/a.apm", &files()[2].1[..300_000]);
    scratch.put("game.unfinished/Data/Game.dsb", b"SETTINGS");
    // As completion in a shell writes it.
    copy_from(&disc, &target.join("")).unwrap();
    assert_whole(&target);
    assert_eq!(scratch.names(""), ["disc", "game", "game.lock"]);

    // Between the two names. The old one is back, even if the player stops now.
    fs::rename(&target, scratch.0.join("game.old")).unwrap();
    scratch.put("game.unfinished/reduckburg.txt", b"");
    let (source, found) = found(&disc);
    let result = copy(&source, &found, &target, &mut |_| false);
    assert!(matches!(result, Err(CopyError::Stopped)));
    assert_whole(&target);
    assert_eq!(scratch.names(""), ["disc", "game", "game.lock"]);
}

/// All files below a folder with their content.
fn all_below(folder: &Path) -> Files {
    let mut all = vec![];
    for entry in fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
        if entry.is_dir() {
            all.extend(all_below(&entry));
        } else {
            all.push((entry.to_str().unwrap().to_string(), fs::read(&entry).unwrap()));
        }
    }
    all.sort();
    all
}

#[test]
fn folders_of_the_players_are_not_touched() {
    let scratch = Scratch::new("theirs");
    let disc = scratch.folder("disc", &files());
    let refused = |target: &Path| {
        let result = copy_from(&disc, target);
        assert!(matches!(result, Err(CopyError::Write { why, .. }) if why.kind() == ErrorKind::AlreadyExists));
    };
    // A copy of their own that is not whole, with something else in it.
    let own = scratch.folder("own/game", &changed("Data/Game.dsb", None));
    scratch.put("own/game/Data/mine.wav", b"mine");
    let before = all_below(&own);
    refused(&own);
    assert_eq!(all_below(&own), before);

    // A folder of theirs with the name that ours would need for a moment.
    for name in ["old/game.old", "work/game.unfinished"] {
        let theirs = scratch.folder(name, &files());
        let target = theirs.with_file_name("game");
        if name.starts_with("old") {
            scratch.folder("old/game", &files().into_iter().take(1).collect());
            scratch.put("old/game/reduckburg.txt", b"");
        }
        let before = all_below(theirs.parent().unwrap());
        refused(&target);
        fs::remove_file(theirs.with_file_name("game.lock")).unwrap();
        assert_eq!(all_below(theirs.parent().unwrap()), before);
    }

    // An empty one is as good as none.
    fs::create_dir_all(scratch.0.join("empty/game")).unwrap();
    copy_from(&disc, &scratch.0.join("empty/game")).unwrap();
    assert_whole(&scratch.0.join("empty/game"));
}

#[test]
fn our_own_folder_is_replaced_and_what_the_player_put_there_is_kept() {
    let scratch = Scratch::new("replaced");
    let disc = scratch.folder("disc", &files());
    let target = scratch.0.join("game");
    copy_from(&disc, &target).unwrap();
    fs::remove_file(target.join("Data/Game.dsb")).unwrap();
    assert!(!is_whole_among(&target, known()));
    copy_from(&disc, &target).unwrap();
    assert_whole(&target);
    assert_eq!(scratch.names(""), ["disc", "game", "game.lock"]);

    scratch.put("game/Data/mine.wav", b"mine");
    copy_from(&disc, &target).unwrap();
    assert_whole(&target);
    let kept = all_below(&scratch.0.join("game.old"));
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read(scratch.0.join("game.old/Data/mine.wav")).unwrap(), b"mine");
    // From now on it is theirs, and in the way.
    let result = copy_from(&disc, &target);
    assert!(matches!(result, Err(CopyError::Write { why, .. }) if why.kind() == ErrorKind::AlreadyExists));
    assert_whole(&target);
    assert_eq!(all_below(&scratch.0.join("game.old")), kept);
}

#[test]
fn a_copy_as_the_source_is_not_lost() {
    let scratch = Scratch::new("itself");
    let disc = scratch.folder("disc", &files());
    let target = scratch.0.join("game");
    // The good one is the old one, and the one in place is broken.
    copy_from(&disc, &target).unwrap();
    fs::rename(&target, scratch.0.join("game.old")).unwrap();
    scratch.put("game/reduckburg.txt", b"");
    copy_from(&scratch.0.join("game.old"), &target).unwrap();
    assert_whole(&target);
    // Onto itself.
    copy_from(&target, &target).unwrap();
    assert_whole(&target);
}

#[test]
fn only_one_program_copies() {
    let scratch = Scratch::new("busy");
    let disc = scratch.folder("disc", &files());
    let target = scratch.0.join("game");
    let lock = fs::File::create(scratch.0.join("game.lock")).unwrap();
    lock.try_lock().unwrap();
    let result = copy_from(&disc, &target);
    assert!(matches!(result, Err(CopyError::Write { why, .. }) if why.kind() == ErrorKind::ResourceBusy));
    drop(lock);
    copy_from(&disc, &target).unwrap();
}

#[test]
fn the_room_is_looked_at_before() {
    let scratch = Scratch::new("room");
    let disc = scratch.folder("disc", &files());
    // It takes no room itself: 8 TB of nothing.
    let size = 1 << 43;
    let large = fs::File::options().write(true).open(disc.join("Donald/Intro.avi")).unwrap();
    if large.set_len(size).is_err() {
        println!("NOT TESTED: no such large files here");
        return;
    }
    let mut known = known()[0].clone();
    known.files[3].size = size;
    let source = Source::Folder(disc);
    let found = look_among(&source, vec![known].leak()).unwrap();
    let mut told = 0;
    let result = copy(&source, &found, &scratch.0.join("game"), &mut |_| {
        told += 1;
        true
    });
    match result {
        Err(CopyError::DiskFull { needed, free }) => assert!(needed > size && free < size && free > 0),
        other => panic!("{other:?}"),
    }
    assert_eq!(told, 0, "nothing was copied before");
    assert_eq!(scratch.names(""), ["disc", "game.lock"]);
}

#[cfg(unix)]
#[test]
fn no_right_to_write() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("right");
    let disc = scratch.folder("disc", &files());
    let closed = scratch.0.join("closed");
    fs::create_dir(&closed).unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o555)).unwrap();
    let result = copy_from(&disc, &closed.join("game"));
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(result, Err(CopyError::Write { why, .. }) if why.kind() == ErrorKind::PermissionDenied));
}

#[test]
fn a_long_path() {
    let scratch = Scratch::new("long");
    let disc = scratch.folder("disc", &files());
    let target = (0..6).fold(scratch.0.clone(), |at, n| at.join(format!("{n}").repeat(60))).join("game");
    copy_from(&disc, &target).unwrap();
    assert_whole(&target);
}

#[test]
fn a_report_has_names_sizes_and_sums_and_nothing_else() {
    let scratch = Scratch::new("private-place");
    let mut files = changed("Donald/Intro.avi", None);
    files[0].1 = b"SETTINGS".to_vec();
    files[1].1 = b"level one, but longer".to_vec();
    files.push(("Data/World/Sound/b.apm".into(), b"new".to_vec()));
    scratch.put("disc/letter.txt", b"private");
    let mut opened = match Opened::open(&scratch.folder("disc", &files)) {
        Ok(opened) => opened,
        Err(why) => panic!("{why}"),
    };
    let sums = report::sums(&mut opened, &mut |_| true).unwrap();
    let text = report::describe(&opened, known(), Some(&sums));
    let line = |path: &str, content: &[u8]| format!("{} {} {path}", hex(&sum(content)), content.len());
    let mut expected: Vec<String> = [
        "reDuckburg: files of a disc of the game",
        "",
        "compared with: Test disc",
        "other content: Data/Game.dsb",
        "other size: Data/World/Levels/One/One.sna (21 instead of 9)",
        "missing: Donald/Intro.avi",
        "not on that disc: Data/World/Sound/b.apm",
        "the same: 1 of 4",
        "",
        "all files:",
    ]
    .map(String::from)
    .into();
    expected.extend([
        line("Data/Game.dsb", b"SETTINGS"),
        line("Data/World/Levels/One/One.sna", b"level one, but longer"),
        line("Data/World/Sound/a.apm", &files[2].1),
        line("Data/World/Sound/b.apm", b"new"),
        line("Donald/Donald.exe", b"program"),
    ]);
    assert_eq!(text.lines().collect::<Vec<_>>(), expected);
    // Its last part can become the list of a known disc.
    let list = text.split("all files:\n").nth(1).unwrap();
    assert_eq!(KnownDisc::parse(&format!("disc New\n{list}")).unwrap().files.len(), 5);

    let quick = report::describe(&opened, known(), None);
    assert!(quick.contains("\n- 3 Data/World/Sound/b.apm\n"), "{quick}");
    assert!(report::sums(&mut opened, &mut |_| false).is_none());
}

#[test]
fn no_report_about_other_folders() {
    let scratch = Scratch::new("no-report");
    // A home folder of somebody with this name, with a folder `Data` beside it.
    scratch.put("home/donald/holiday.avi", b"private");
    scratch.put("home/Data/letter.dat", b"private");
    for folder in ["home", "home/donald", "home/Data"] {
        let source = Source::Folder(scratch.0.join(folder));
        let report = full_report_among(&source, known(), &mut |_| true);
        assert!(matches!(report, Err(Refusal::NotTheGame)), "{folder}: {report:?}");
        assert!(matches!(look_among(&source, known()), Err(Refusal::NotTheGame)), "{folder}");
    }
    let source = Source::Folder(scratch.folder("disc", &changed("Donald/Intro.avi", None)));
    let report = full_report_among(&source, known(), &mut |_| true).unwrap().unwrap();
    assert!(report.contains("the same: 3 of 4\n"), "{report}");
}

/// The player's own disc: `DUCK_IMAGE` is an image of it, `DUCK_MOUNTED` a folder where the system shows its files. Started
/// by `tests/real_disc.sh`. Writes 500 MB below the target folder of the build, twice, one after the other.
#[test]
#[ignore = "needs the player's disc"]
fn the_real_disc() {
    let scratch = Scratch::new("real");
    let place = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let mounted = Source::Folder(place("DUCK_MOUNTED"));
    // It may be mounted more than once.
    let listed = drives();
    assert!(listed.contains(&mounted), "{mounted:?} is not among {listed:?}");
    for (name, source) in [("from image", Source::Image(place("DUCK_IMAGE"))), ("from mounted", mounted)] {
        let begun = std::time::Instant::now();
        let found = look_at(&source).unwrap();
        println!("{name}: {found:?}, looked at in {:?}", begun.elapsed());
        assert!(discs().iter().any(|disc| disc.name == found.edition));
        let target = scratch.0.join(name);
        let begun = std::time::Instant::now();
        let mut longest = std::time::Duration::ZERO;
        let mut last = begun;
        let mut done = 0;
        copy(&source, &found, &target, &mut |p: Progress| {
            longest = longest.max(last.elapsed());
            last = std::time::Instant::now();
            done = p.done;
            true
        })
        .unwrap();
        println!("copied in {:?}, at most {longest:?} without a word", begun.elapsed());
        assert_eq!(done, found.bytes);
        assert!(is_whole(&target));
        // What was copied is itself a source.
        let report = full_report(&Source::Folder(target.clone()), &mut |_| true).unwrap().unwrap();
        assert!(report.contains(&format!("the same: {0} of {0}\n", found.files)), "{report}");
        fs::remove_file(target.join("Data/Game.dsb")).unwrap();
        assert!(!is_whole(&target));
        fs::remove_dir_all(target).unwrap();
    }
}
