//! Finds a level's textures in the disc's archive.

use crate::level_start::StartError;
use duck_formats::archive::Archive;
use duck_formats::texture::Picture;
use duck_seam::Texture;
use osp_engine::draw::TextureId;
use osp_engine::look::Surfaces;
use std::collections::HashMap;

/// The authors' files and those of the archive differ in their ending, in the slashes and in upper and lower case.
fn plain(path: &str) -> String {
    path.rsplit_once('.').map_or(path, |(start, _)| start).to_ascii_lowercase().replace('\\', "/")
}

/// All textures that a level's surfaces ask for. `archive` is the content of `Textures.cnt`.
pub fn textures(archive: &[u8], surfaces: &Surfaces) -> Result<Vec<(TextureId, Texture)>, StartError> {
    let failed = |why| StartError::Content("Textures.cnt".into(), why);
    let archive = Archive::parse(archive).map_err(failed)?;
    let entries: HashMap<String, _> = archive.entries().iter().map(|e| (plain(&e.path), e)).collect();
    let mut all = vec![];
    for (number, name) in (0..).zip(surfaces.textures()) {
        let entry = entries.get(&plain(&name.path)).ok_or_else(|| StartError::File(format!("no texture {}", name.path)))?;
        let picture = archive.read(entry).and_then(|data| Picture::parse(&data)).map_err(failed)?;
        let texture = Texture { width: picture.width, height: picture.height, rgba: picture.to_rgba(), key: name.key };
        all.push((TextureId(number), texture));
    }
    Ok(all)
}

/// See [`duck_seam::Assets::signs`]. They are known by the names of their files, which are the same in all editions.
pub fn signs(surfaces: &Surfaces) -> Vec<TextureId> {
    (0..).zip(surfaces.textures()).filter(|(_, name)| is_sign(&plain(&name.path))).map(|(number, _)| TextureId(number)).collect()
}

fn is_sign(path: &str) -> bool {
    // The smallest ones, `s_`, stand inside of texts in their own size.
    const LETTERS: [&str; 4] = ["l_", "m_", "pcm_", "bracket_"];
    const NUMBERS: [&str; 2] = ["a_common/numbers/number_", "a_city/dynamite/number_"];
    let is_letter = path.strip_prefix("a_common/alphabet/").is_some_and(|name| LETTERS.iter().any(|l| name.starts_with(l)));
    is_letter || NUMBERS.iter().any(|n| path.starts_with(n)) || path == "a_common/icon/x_chrono"
}

#[cfg(test)]
mod tests {
    #[test]
    fn letters_numbers_and_the_clock_are_signs() {
        let is = |path: &str| super::is_sign(&super::plain(path));
        assert!([r"A_common\Alphabet\m_G_aaa.tga", r"A_common\numbers\Number_Zero.tga", r"A_City\Dynamite\Number_One_NZ.tga", r"A_common\icon\X_chrono.tga"].into_iter().all(is));
        assert!(![r"A_common\Alphabet\s_padA_aaa.tga", r"A_common\icon\X_book.tga", r"A_common\lives\lif_ang.tga", r"Forest\X_Grass.tga"].into_iter().any(is));
    }

    #[test]
    fn names_differ_only_in_their_writing() {
        assert_eq!(super::plain(r"Forest\X_Grass.01.tga"), super::plain("forest/x_grass.01.gf"));
    }
}
