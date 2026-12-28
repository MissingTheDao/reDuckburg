//! Whole images: small discs built here, whole and damaged.

mod common;

use common::{both, long, raw_image, raw_image_of_mode_2, record};
use duck_importer::disc::{edc, Disc, DiscError, SECTOR};
use duck_importer::iso::{self, FileEntry};
use duck_importer::{extract, identify, sha1, Edition, ImportError};
use std::io::Cursor;

const BIG: usize = SECTOR + 5;

/// Root folder in sector 20, `Sub` in 21, `a.txt` in 22, `Sub/Big.dat` in 23 and 24.
fn plain_image() -> Vec<u8> {
    let mut image = vec![0; 26 * SECTOR];
    let mut put = |sector: usize, at: usize, bytes: &[u8]| {
        image[sector * SECTOR + at..][..bytes.len()].copy_from_slice(bytes);
    };
    for (sector, kind) in [(16, 1), (17, 2), (18, 255)] {
        put(sector, 0, &[kind]);
        put(sector, 1, b"CD001\x01");
    }
    for sector in [16, 17] {
        put(sector, 40, format!("{:32}", "TESTDISC").as_bytes());
        put(sector, 80, &both(26));
        put(sector, 156, &record(&[0], 20, SECTOR as u32, true));
    }
    put(17, 88, b"%/E");
    let dots = |own| [record(&[0], own, 2048, true), record(&[1], 20, 2048, true)].concat();
    let root =
        [dots(20), record(&long("a.txt;1"), 22, 5, false), record(&long("Sub"), 21, 2048, true)];
    put(20, 0, &root.concat());
    put(21, 0, &[dots(21), record(&long("Big.dat"), 23, BIG as u32, false)].concat());
    put(22, 0, b"hello");
    put(23, 0, &[7; BIG]);
    image
}

fn known(image: &[u8]) -> &'static [Edition] {
    let mut hash = sha1::Sha1::default();
    hash.update(image);
    let hash: &'static str = sha1::hex(&hash.finish()).leak();
    vec![Edition { name: "Test", raw_sha1: hash, plain_sha1: "", volume: "TESTDISC", sectors: 26 }]
        .leak()
}

fn open(image: Vec<u8>) -> Disc<Cursor<Vec<u8>>> {
    Disc::open(Cursor::new(image)).unwrap()
}

#[test]
fn all_layouts_give_the_same_files() {
    let plain = plain_image();
    for image in [raw_image(&plain), raw_image_of_mode_2(&plain), plain] {
        let listing = iso::list(&mut open(image)).unwrap();
        assert_eq!(listing.volume, "TESTDISC");
        assert_eq!(
            listing.files,
            [
                FileEntry { path: "Sub/Big.dat".into(), first_sector: 23, size: BIG as u32 },
                FileEntry { path: "a.txt".into(), first_sector: 22, size: 5 },
            ]
        );
    }
}

#[test]
fn a_known_disc_is_recognised_and_extracted() {
    let image = raw_image(&plain_image());
    let editions = known(&image);
    let mut disc = open(image);
    assert_eq!(identify(&mut disc, editions).unwrap().name, "Test");
    let target = std::env::temp_dir().join(format!("importer-test-{}", std::process::id()));
    let listing = iso::list(&mut disc).unwrap();
    extract(&mut disc, &listing, &target).unwrap();
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(target.join("Sub/Big.dat")).unwrap(), [7; BIG]);
    std::fs::remove_dir_all(target).unwrap();
}

#[test]
fn one_flipped_bit_is_found_in_its_sector() {
    let mut image = raw_image(&plain_image());
    let editions = known(&image);
    image[22 * 2352 + 16] ^= 1;
    let result = identify(&mut open(image), editions);
    assert!(matches!(result, Err(ImportError::Disc(DiscError::BadSector(22)))));
}

#[test]
fn sectors_of_mode_2_are_checked_as_well() {
    let good = raw_image_of_mode_2(&plain_image());
    let editions = known(&good);
    assert_eq!(identify(&mut open(good.clone()), editions).unwrap().name, "Test");
    assert_eq!(open(good.clone()).first_bad_sector().unwrap(), None);
    // A byte of the sync pattern, of the address, the mode, the kind of content, the content's first and last byte, and the checksum.
    for at in [5, 13, 15, 18, 24, 24 + SECTOR - 1, 24 + SECTOR] {
        let mut image = good.clone();
        image[22 * 2352 + at] ^= 1;
        assert_eq!(open(image).first_bad_sector().unwrap(), Some(22), "byte {at}");
    }
    // Sound or film has more bytes in a sector, and nothing of the game is in one.
    let mut image = good.clone();
    let sector = &mut image[22 * 2352..][..2352];
    (sector[18], sector[22]) = (0x28, 0x28);
    let sum = edc(&sector[16..24 + SECTOR]);
    sector[24 + SECTOR..][..4].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(open(image).first_bad_sector().unwrap(), Some(22));
    // The last sectors of a disc may be empty, their checksum, too.
    let mut image = good;
    image[25 * 2352 + 16..].fill(0);
    assert_eq!(open(image).first_bad_sector().unwrap(), None);
    // Another mode is no disc of files.
    let mut image = raw_image(&plain_image());
    image[15] = 0;
    assert!(matches!(Disc::open(Cursor::new(image)), Err(DiscError::NotAnImage(_))));
}

#[test]
fn a_plain_image_with_a_flipped_bit_is_altered() {
    let plain = plain_image();
    let editions = known(&raw_image(&plain));
    let mut image = plain;
    image[22 * SECTOR] ^= 1;
    let result = identify(&mut open(image), editions);
    assert!(matches!(result, Err(ImportError::Altered { edition: "Test" })));
}

#[test]
fn another_disc_is_named() {
    let editions = known(b"something else");
    let mut image = plain_image();
    image[16 * SECTOR + 40..][..4].copy_from_slice(b"NOPE");
    match identify(&mut open(image), editions) {
        Err(ImportError::WrongDisc { volume }) => assert_eq!(volume, "NOPEDISC"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn cut_images_are_refused() {
    let raw = raw_image(&plain_image());
    let editions = known(&raw);
    // Cut inside a sector.
    let cut = Disc::open(Cursor::new(raw[..raw.len() - 1].to_vec()));
    assert!(matches!(cut, Err(DiscError::Truncated(25))));
    // Cut between two sectors.
    let result = identify(&mut open(raw[..24 * 2352].to_vec()), editions);
    assert!(matches!(result, Err(ImportError::Disc(DiscError::Truncated(24)))));
    // Nothing, and something that is no disc.
    for no_disc in [vec![], vec![1; 40 * SECTOR], vec![1; 40 * SECTOR + 3]] {
        let result = Disc::open(Cursor::new(no_disc));
        assert!(matches!(result, Err(DiscError::NotAnImage(_))));
    }
}

#[test]
fn names_cannot_leave_the_target_folder() {
    let mut image = plain_image();
    let bad = record(&long("../up"), 22, 5, false);
    let at = 21 * SECTOR + 68;
    image[at..at + bad.len()].copy_from_slice(&bad);
    assert!(matches!(iso::list(&mut open(image)), Err(DiscError::BadFileSystem(_))));
}
