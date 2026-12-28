//! Builds small discs.
#![allow(dead_code)] // Not every test needs all of it.

use duck_importer::disc::{edc, SECTOR};
use std::collections::BTreeSet;

pub fn both(v: u32) -> [u8; 8] {
    let mut b = [0; 8];
    b[..4].copy_from_slice(&v.to_le_bytes());
    b[4..].copy_from_slice(&v.to_be_bytes());
    b
}

pub fn record(name: &[u8], sector: u32, size: u32, folder: bool) -> Vec<u8> {
    let mut r = vec![0; 33 + name.len() + (name.len() + 1) % 2];
    r[0] = r.len() as u8;
    r[2..10].copy_from_slice(&both(sector));
    r[10..18].copy_from_slice(&both(size));
    r[25] = if folder { 2 } else { 0 };
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    r
}

pub fn long(name: &str) -> Vec<u8> {
    name.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

pub fn raw_image(plain: &[u8]) -> Vec<u8> {
    let bcd = |v: usize| (v / 10 * 16 + v % 10) as u8;
    let mut raw = Vec::new();
    for (n, user) in plain.chunks(SECTOR).enumerate() {
        let start = raw.len();
        raw.push(0);
        raw.extend([255; 10]);
        raw.push(0);
        raw.extend([0, bcd((n + 150) / 75), bcd((n + 150) % 75), 1]);
        raw.extend(user);
        raw.extend(edc(&raw[start..]).to_le_bytes());
        raw.resize(start + 2352, 0);
    }
    raw
}

/// The plain image of a disc with these files, by path and content. Every folder has a sector, then come the files.
pub fn image_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let folder_of = |path: &str| path.rsplit_once('/').map_or(String::new(), |p| p.0.to_string());
    let name_of = |path: &str| path.rsplit('/').next().unwrap().to_string();
    let mut folders = BTreeSet::from([String::new()]);
    for (path, _) in files {
        let mut folder = folder_of(path);
        while folders.insert(folder.clone()) {
            folder = folder_of(&folder);
        }
    }
    // The root, which has no name, is the first.
    let folders: Vec<String> = folders.into_iter().collect();
    let sector_of = |folder: &str| 20 + folders.iter().position(|f| f == folder).unwrap() as u32;
    let mut sector = 20 + folders.len() as u32;
    let mut starts = vec![];
    for (_, content) in files {
        starts.push(sector);
        sector += content.len().div_ceil(SECTOR) as u32;
    }

    let mut image = vec![0; sector as usize * SECTOR];
    let mut put = |sector: u32, at: usize, bytes: &[u8]| {
        image[sector as usize * SECTOR + at..][..bytes.len()].copy_from_slice(bytes);
    };
    for (number, kind) in [(16, 1), (17, 2), (18, 255)] {
        put(number, 0, &[kind]);
        put(number, 1, b"CD001\x01");
    }
    for number in [16, 17] {
        put(number, 40, format!("{:32}", "TESTDISC").as_bytes());
        put(number, 80, &both(sector));
        put(number, 156, &record(&[0], 20, SECTOR as u32, true));
    }
    put(17, 88, b"%/E");
    for folder in &folders {
        let own = sector_of(folder);
        let above = sector_of(&folder_of(folder));
        let mut records = [record(&[0], own, 2048, true), record(&[1], above, 2048, true)].concat();
        for inner in folders.iter().filter(|f| !f.is_empty() && folder_of(f) == *folder) {
            records.extend(record(&long(&name_of(inner)), sector_of(inner), 2048, true));
        }
        for ((path, content), start) in files.iter().zip(&starts).filter(|((path, _), _)| folder_of(path) == *folder) {
            records.extend(record(&long(&name_of(path)), *start, content.len() as u32, false));
        }
        put(own, 0, &records);
    }
    for ((_, content), start) in files.iter().zip(&starts) {
        put(*start, 0, content);
    }
    image
}
