//! From SDL's key numbers (USB) to the PC scan codes the game knows (set 1; 128 is added for the extended keys).

use sdl3_sys::everything::*;

/// Letters A to Z in USB order.
const LETTERS: [u8; 26] =
    [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];

/// The rest of the main block from Return (40) to F12 (69).
const REST: [u8; 30] =
    [28, 1, 14, 15, 57, 12, 13, 26, 27, 43, 43, 39, 40, 41, 51, 52, 53, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88];

/// Print (70) to Up (82).
const MIDDLE: [u8; 13] = [183, 70, 197, 210, 199, 201, 211, 207, 209, 205, 203, 208, 200];

/// The number block from Num Lock (83) to its point (99), and the key left of Z on European keyboards (100).
const NUMBERS: [u8; 18] = [69, 181, 55, 74, 78, 156, 79, 80, 81, 75, 76, 77, 71, 72, 73, 82, 83, 86];

/// Control, shift, alt and system keys, left then right (224 to 231).
const HELD: [u8; 8] = [29, 42, 56, 219, 157, 54, 184, 220];

pub fn from_sdl(scancode: u32) -> Option<u8> {
    let at = |table: &[u8], first: u32| table.get((scancode - first) as usize).copied();
    match scancode {
        4..=29 => at(&LETTERS, 4),
        30..=39 => Some((scancode - 28) as u8),
        40..=69 => at(&REST, 40),
        70..=82 => at(&MIDDLE, 70),
        83..=100 => at(&NUMBERS, 83),
        224..=231 => at(&HELD, 224),
        _ => None,
    }
}

/// What is printed on a key of the player's keyboard, in capital letters and short: `W`, `L SHIFT`.
pub fn key_name(code: u8) -> String {
    let Some(scancode) = (4..=231).find(|s| from_sdl(*s) == Some(code)) else { return code.to_string() };
    let name = unsafe {
        let key = SDL_GetKeyFromScancode(SDL_Scancode(scancode as i32), SDL_KMOD_NONE, false);
        std::ffi::CStr::from_ptr(SDL_GetKeyName(key)).to_string_lossy().to_uppercase()
    };
    match name.split_once(' ') {
        _ if name.is_empty() => code.to_string(),
        Some(("LEFT", what)) => format!("L {what}"),
        Some(("RIGHT", what)) => format!("R {what}"),
        Some(("KEYPAD", what)) => format!("NUM {what}"),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3_sys::everything as sdl;

    #[test]
    fn keys_the_game_uses() {
        for (key, code) in [
            (sdl::SDL_SCANCODE_A, 30),
            (sdl::SDL_SCANCODE_Z, 44),
            (sdl::SDL_SCANCODE_Q, 16),
            (sdl::SDL_SCANCODE_1, 2),
            (sdl::SDL_SCANCODE_0, 11),
            (sdl::SDL_SCANCODE_ESCAPE, 1),
            (sdl::SDL_SCANCODE_RETURN, 28),
            (sdl::SDL_SCANCODE_SPACE, 57),
            (sdl::SDL_SCANCODE_F12, 88),
            (sdl::SDL_SCANCODE_LEFT, 203),
            (sdl::SDL_SCANCODE_RIGHT, 205),
            (sdl::SDL_SCANCODE_UP, 200),
            (sdl::SDL_SCANCODE_DOWN, 208),
            (sdl::SDL_SCANCODE_KP_ENTER, 156),
            (sdl::SDL_SCANCODE_KP_0, 82),
            (sdl::SDL_SCANCODE_NONUSBACKSLASH, 86),
            (sdl::SDL_SCANCODE_LSHIFT, 42),
            (sdl::SDL_SCANCODE_LCTRL, 29),
            (sdl::SDL_SCANCODE_RALT, 184),
        ] {
            assert_eq!(from_sdl(key.0 as u32), Some(code), "key {}", key.0);
        }
        assert_eq!(from_sdl(0), None);
        assert_eq!(from_sdl(500), None);
    }

    #[test]
    fn no_two_keys_share_a_code() {
        let mut codes: Vec<u8> = (0..512).filter(|k| *k != 50).filter_map(from_sdl).collect();
        let all = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), all);
        assert!(all > 100);
    }

    #[test]
    fn keys_have_names() {
        // Without a window SDL knows the American keyboard.
        assert_eq!([17, 42, 157, 57, 200, 71].map(key_name), ["W", "L SHIFT", "R CTRL", "SPACE", "UP", "NUM 7"]);
    }
}
