use duck_importer::known::is_game_file;
use duck_importer::source::{Opened, ReadError};
use duck_importer::{census, disc::Disc, extract, identify, iso, sha1, EDITIONS};
use duck_importer::{copy, drives, full_report, look_at, Progress, Refusal, Source};
use std::error::Error;
use std::fs::File;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage, with a disc image, its .cue, or a folder with the files of the disc as <disc>:
  importer drives                         discs of the game that the system shows
  importer look <disc>                    which disc it is
  importer copy <disc> <folder>           copy the files that the game needs, and check them
  importer report <disc> <file>           write a list of the files of a disc that is not known
For work on the port, with a whole image of a known disc only:
  importer check <disc image>             recognise the disc
  importer list <disc image>              show the files on it
  importer census <disc image>            read every file and report on it
  importer extract <disc image> <folder>  copy all files out of it
  importer sums <disc image>              sums of the files that the game needs, for the list of known discs";

fn source(path: &str) -> Source {
    let is_folder = Path::new(path).is_dir();
    if is_folder { Source::Folder(path.into()) } else { Source::Image(path.into()) }
}

fn run(args: &[&str]) -> Result<(), Box<dyn Error>> {
    match args {
        ["drives"] => drives().iter().for_each(|d| println!("{}", d.path().display())),
        ["look", from] => match look_at(&source(from)) {
            Ok(found) => println!("{found:?}"),
            Err(Refusal::UnknownEdition { report }) => print!("{report}"),
            Err(why) => return Err(why.into()),
        },
        ["copy", from, to] => {
            let from = source(from);
            copy(&from, &look_at(&from)?, Path::new(to), &mut show())?;
        }
        ["report", from, to] => {
            let text = full_report(&source(from), &mut show())?.ok_or("stopped")?;
            std::fs::write(to, text)?;
        }
        ["sums", image] => sums(image)?,
        _ => whole_image(args)?,
    }
    Ok(())
}

/// Tells every tenth of the work.
fn show() -> impl FnMut(Progress) -> bool {
    let mut told = 0;
    move |p| {
        let tenth = p.done * 10 / p.all.max(1);
        if tenth > told {
            told = tenth;
            eprintln!("{} % {}", tenth * 10, p.file);
        }
        true
    }
}

fn sums(image: &str) -> Result<(), Box<dyn Error>> {
    // A list is only made from an image that is right as a whole.
    let edition = identify(&mut Disc::open(File::open(image)?)?, EDITIONS)?;
    println!("disc {}", edition.name);
    let mut source = Opened::open(Path::new(image))?;
    for number in 0..source.files.len() {
        let (path, size) = (source.files[number].path.clone(), source.files[number].size);
        if !is_game_file(&path) {
            continue;
        }
        let mut sum = sha1::Sha1::default();
        let read = source.read(number, |piece| -> Result<(), std::io::Error> {
            sum.update(piece);
            Ok(())
        });
        read.map_err(|(ReadError::Source(why) | ReadError::Sink(why))| format!("{path}: {why}"))?;
        println!("{} {size} {path}", sha1::hex(&sum.finish()));
    }
    Ok(())
}

fn whole_image(args: &[&str]) -> Result<(), Box<dyn Error>> {
    let (command, image) = match args {
        ["check" | "list" | "census", image] | ["extract", image, _] => (args[0], *image),
        _ => return Err(USAGE.into()),
    };
    let file = File::open(image).map_err(|e| format!("{image} could not be opened: {e}"))?;
    let mut disc = Disc::open(file)?;
    let edition = identify(&mut disc, EDITIONS)?;
    println!("{}", edition.name);
    if command == "check" {
        return Ok(());
    }
    let listing = iso::list(&mut disc)?;
    if command == "list" {
        for f in &listing.files {
            println!("{:>10} {:>7} {}", f.size, f.first_sector, f.path);
        }
    } else if command == "census" {
        let reports = census::census(&mut disc, &listing)?;
        for report in &reports {
            println!("{report}");
        }
        let damaged = reports.iter().filter(|r| r.is_problem()).count();
        if damaged > 0 {
            return Err(format!("{damaged} files could not be read").into());
        }
    } else {
        extract(&mut disc, &listing, Path::new(args[2]))?;
    }
    println!("{} files", listing.files.len());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
