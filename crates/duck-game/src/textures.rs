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

#[cfg(test)]
mod tests {
    #[test]
    fn names_differ_only_in_their_writing() {
        assert_eq!(super::plain(r"Forest\X_Grass.01.tga"), super::plain("forest/x_grass.01.gf"));
    }
}
