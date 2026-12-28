//! What the setup needs from the system beside the window of the game's host: the mouse, files dropped on the window, the system's own
//! window for choosing a file, its languages.

use crate::pages::Heard;
use sdl3_sys::everything::*;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Something the mouse did, in pixels of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Pointed {
    /// `by` is what the system calls the movement. On Windows that is only the way from the last place in the window, whoever of the two moved.
    At { at: [f32; 2], on_desktop: [f32; 2], by: [f32; 2] },
    Click([f32; 2]),
    Dropped(PathBuf),
}

impl Pointed {
    /// From what SDL says: a place in the window, the window's corner on the desktop, the movement. `density` is how many pixels one of its steps has.
    fn at(place: [f32; 2], corner: [f32; 2], density: f32, by: [f32; 2]) -> Self {
        Self::At { at: place.map(|v| v * density), on_desktop: [place[0] + corner[0], place[1] + corner[1]], by }
    }
}

/// Whether the mouse moves. The system also says where it rests: as our window opens under it, and as a window over ours goes away. And it is in
/// another place of ours without having moved when the window itself is moved or made larger, as some desktops do while it opens. Whoever has a
/// key or a pad in hand shall not find another button chosen by that.
///
/// So its place on the whole desktop counts. Wayland tells nobody where a window is: there the first word after a change of the window is only
/// taken as the place where the mouse rests.
#[derive(Default)]
pub struct Mouse {
    rests: Option<[f32; 2]>,
}

impl Mouse {
    pub fn moves_to(&mut self, on_desktop: [f32; 2], by: [f32; 2]) -> bool {
        self.rests.replace(on_desktop).is_some_and(|before| before != on_desktop) && by != [0.0; 2]
    }

    /// The window has another size or place now.
    pub fn window_changed(&mut self) {
        self.rests = None;
    }
}

/// The only window there is. On the main thread.
unsafe fn window() -> *mut SDL_Window {
    let mut count = 0;
    let all = SDL_GetWindows(&mut count);
    if all.is_null() {
        return null_mut();
    }
    let first = if count > 0 { *all } else { null_mut() };
    SDL_free(all.cast());
    first
}

/// A path as SDL writes it: UTF-8 on every system.
unsafe fn path(text: *const c_char) -> Option<PathBuf> {
    if text.is_null() {
        return None;
    }
    let bytes = CStr::from_ptr(text).to_bytes();
    // Some desktops hand over names that are no UTF-8, and Linux allows them.
    #[cfg(unix)]
    let path = PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes));
    #[cfg(not(unix))]
    let path = PathBuf::from(String::from_utf8_lossy(bytes).into_owned());
    Some(path).filter(|p| !p.as_os_str().is_empty())
}

/// Takes what the host's window would throw away out of SDL's queue. To be called before the window looks at the rest, on the main thread.
pub fn pointed() -> Vec<Pointed> {
    let mut all = vec![];
    unsafe {
        SDL_PumpEvents();
        let density = SDL_GetWindowPixelDensity(window());
        let density = if density > 0.0 { density } else { 1.0 };
        let (mut left, mut top) = (0, 0);
        SDL_GetWindowPosition(window(), &mut left, &mut top);
        for (first, last) in [(SDL_EVENT_MOUSE_MOTION, SDL_EVENT_MOUSE_WHEEL), (SDL_EVENT_DROP_FILE, SDL_EVENT_DROP_POSITION)] {
            let mut event = SDL_Event::default();
            while SDL_PeepEvents(&mut event, 1, SDL_GETEVENT, first.0, last.0) == 1 {
                match SDL_EventType(event.r#type) {
                    SDL_EVENT_MOUSE_MOTION => {
                        let motion = event.motion;
                        all.push(Pointed::at([motion.x, motion.y], [left as f32, top as f32], density, [motion.xrel, motion.yrel]));
                    }
                    // The second click of a double one would press what the next page has at that place.
                    SDL_EVENT_MOUSE_BUTTON_DOWN if i32::from(event.button.button) == SDL_BUTTON_LEFT && event.button.clicks == 1 => {
                        all.push(Pointed::Click([event.button.x, event.button.y].map(|v| v * density)));
                    }
                    SDL_EVENT_DROP_FILE => all.extend(path(event.drop.data).map(Pointed::Dropped)),
                    _ => {}
                }
            }
        }
    }
    all
}

/// Waits for something to happen, for a short time.
pub fn rest(milliseconds: i32) {
    unsafe { SDL_WaitEventTimeout(null_mut(), milliseconds) };
}

/// The system's own window for choosing something. It stays open beside ours, and says some time later what was chosen.
pub struct Dialogs {
    tell: Sender<Option<Heard>>,
    hear: Receiver<Option<Heard>>,
    /// Since when one is open.
    open: Option<Instant>,
}

/// What SDL gives back to the function that hears the answer.
struct Question {
    tell: Sender<Option<Heard>>,
    /// SDL reads it until the answer is there.
    filters: [SDL_DialogFileFilter; 2],
}

/// Called once for each question, on whatever thread the system likes.
unsafe extern "C" fn answered(question: *mut c_void, files: *const *const c_char, _: c_int) {
    let question = Box::from_raw(question.cast::<Question>());
    let answer = if files.is_null() { Some(Heard::NoDialog) } else { path(*files).map(Heard::Path) };
    // Nobody hears it any more if our window is closed.
    let _ = question.tell.send(answer);
}

impl Default for Dialogs {
    fn default() -> Self {
        let (tell, hear) = channel();
        Self { tell, hear, open: None }
    }
}

impl Dialogs {
    /// On the main thread.
    pub fn ask(&mut self, for_folder: bool) {
        /// One is enough. But some systems never answer, and whoever presses again after this time sees none.
        const LOST: Duration = Duration::from_secs(10);
        if self.open.is_some_and(|since| since.elapsed() < LOST) {
            return;
        }
        self.open = Some(Instant::now());
        let filter = |name: &'static CStr, pattern: &'static CStr| SDL_DialogFileFilter { name: name.as_ptr(), pattern: pattern.as_ptr() };
        let filters = [filter(c"Disc image", c"iso;bin;cue;img;ISO;BIN;CUE;IMG"), filter(c"*", c"*")];
        let question = Box::into_raw(Box::new(Question { tell: self.tell.clone(), filters }));
        unsafe {
            if for_folder {
                SDL_ShowOpenFolderDialog(Some(answered), question.cast(), window(), null(), false);
            } else {
                let filters = (&raw const (*question).filters).cast::<SDL_DialogFileFilter>();
                SDL_ShowOpenFileDialog(Some(answered), question.cast(), window(), filters, 2, null(), false);
            }
        }
    }

    /// What was chosen since the last call. Nothing if the player closed the system's window.
    pub fn answer(&mut self) -> Option<Heard> {
        let answer = self.hear.try_recv().ok()?;
        self.open = None;
        answer
    }
}

/// Opens a file in the system's own program for it.
pub fn show(file: &Path) {
    let Ok(url) = CString::new(url_of(&file.to_string_lossy())) else { return };
    if !unsafe { SDL_OpenURL(url.as_ptr()) } {
        duck_host::tell!("{} could not be shown", file.display());
    }
}

fn url_of(path: &str) -> String {
    let mut url = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for byte in path.replace('\\', "/").bytes() {
        if byte.is_ascii_alphanumeric() || b"/:._-~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            url += &format!("%{byte:02X}");
        }
    }
    url
}

/// The first language of the player's system that is offered. After the video part of SDL was started.
pub fn language() -> Option<u8> {
    let mut all = vec![];
    unsafe {
        let mut count = 0;
        let locales = SDL_GetPreferredLocales(&mut count);
        if locales.is_null() {
            return None;
        }
        for i in 0..count as usize {
            let locale = *locales.add(i);
            if !locale.is_null() && !(*locale).language.is_null() {
                all.push(CStr::from_ptr((*locale).language).to_string_lossy().into_owned());
            }
        }
        SDL_free(locales.cast());
    }
    all.iter().filter_map(|l| number_of(l)).find(|l| crate::words::is_offered(*l))
}

/// As the game counts them.
fn number_of(language: &str) -> Option<u8> {
    const ALL: [&[&str]; 10] = [&["en"], &["fr"], &["es"], &["it"], &["de"], &["sv"], &["da"], &["no", "nb", "nn"], &["fi"], &["nl"]];
    ALL.iter().position(|names| names.contains(&language)).map(|i| i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_that_rests_does_not_move() {
        let mut mouse = Mouse::default();
        assert!(!mouse.moves_to([5.0, 5.0], [0.0; 2]), "the window has opened under it");
        assert!(!mouse.moves_to([5.0, 5.0], [0.0; 2]), "another window over ours has gone");
        assert!(!mouse.moves_to([85.0, 135.0], [0.0; 2]), "the window has been moved, not the mouse");
        assert!(mouse.moves_to([85.0, 136.0], [0.0, 1.0]));
        assert!(!mouse.moves_to([85.0, 136.0], [0.0; 2]));
    }

    /// What is heard of a mouse, in the words of SDL.
    fn moves(mouse: &mut Mouse, place: [f32; 2], corner: [f32; 2], by: [f32; 2]) -> bool {
        match Pointed::at(place, corner, 1.0, by) {
            Pointed::At { on_desktop, by, .. } => mouse.moves_to(on_desktop, by),
            other => panic!("{other:?}"),
        }
    }

    /// Windows: the mouse rests at 960, 540 of the desktop, and the movement is only the way from the last place in the window.
    #[test]
    fn the_whole_screen_and_back_do_not_move_the_mouse() {
        let (small, whole) = ([400.0, 190.0], [0.0, 0.0]);
        let mut mouse = Mouse::default();
        assert!(!moves(&mut mouse, [560.0, 350.0], small, [0.0; 2]));
        assert!(!moves(&mut mouse, [960.0, 540.0], whole, [400.0, 190.0]), "to the whole screen");
        assert!(!moves(&mut mouse, [560.0, 350.0], small, [-400.0, -190.0]), "back into the window");
        assert!(moves(&mut mouse, [561.0, 350.0], small, [1.0, 0.0]), "a mouse that really moves");
    }

    /// Wayland does not say where a window is.
    #[test]
    fn a_window_without_a_place_does_not_move_the_mouse_either() {
        let nowhere = [0.0; 2];
        let mut mouse = Mouse::default();
        assert!(!moves(&mut mouse, [560.0, 350.0], nowhere, [0.0; 2]));
        for (place, by) in [([960.0, 540.0], [400.0, 190.0]), ([560.0, 350.0], [-400.0, -190.0])] {
            mouse.window_changed();
            assert!(!moves(&mut mouse, place, nowhere, by));
        }
        assert!(moves(&mut mouse, [561.0, 350.0], nowhere, [1.0, 0.0]), "a mouse that really moves");
    }

    #[test]
    fn paths_become_addresses() {
        assert_eq!(url_of("/home/a b/50%"), "file:///home/a%20b/50%25");
        assert_eq!(url_of("C:\\Users\\é"), "file:///C:/Users/%C3%A9");
    }

    #[test]
    fn languages_are_counted_as_in_the_game() {
        assert_eq!(["en", "de", "nb", "nl", "pl"].map(number_of), [Some(0), Some(4), Some(7), Some(9), None]);
    }
}
