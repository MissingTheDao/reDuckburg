//! What Donald can pick up, and checkpoints. A wide picture shows them at its sides (`filled_sides`) before the game's own camera has seen them: until then
//! the game gives them no shape, and they would come out of nothing there.

/// Folders of textures that belong to pickups and nothing else: small, red and blue stars, lives, and the milkshakes that make Donald strong. The numbers of
/// their models are other ones in each level.
const FOLDERS: [&str; 5] = ["it_small_star", "it_red_star", "it_blue_star", "lives", "milky"];

/// Checkpoints, and how their own textures begin: the smoke from the same folder is none of them.
const CHECKPOINT: (&str, &str) = ("chekpoint", "check");

/// Whether a texture, by its path in the archive, is of one of them.
pub fn is_of_one(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let mut parts = path.rsplit(['\\', '/']);
    let (Some(name), Some(folder)) = (parts.next(), parts.next()) else { return false };
    FOLDERS.contains(&folder) || folder == CHECKPOINT.0 && name.starts_with(CHECKPOINT.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_known_by_the_folder_of_their_textures() {
        let paths = ["A_common\\It_Small_Star\\Star1.tga", "a_common/lives/lif_det.tga", "A_common\\ChekPoint\\checkR3.tga", "A_common\\milky\\milky_nz.tga"];
        assert!(paths.iter().all(|p| is_of_one(p)));
        assert!(!["A_common\\ChekPoint\\smoke_a_nz.tga", "lives.tga", "A_common\\Donald\\milky.tga"].iter().any(|p| is_of_one(p)));
    }
}
