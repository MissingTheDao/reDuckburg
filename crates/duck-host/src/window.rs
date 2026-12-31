//! The window, its keyboard and its pads. The only place that talks to SDL.

use crate::controls::{Part, RealPad};
use crate::motors::{open_pad, Motors};
use crate::glyph::Family;
use crate::scan;
use retro_sdl::gamepad::{self, Pads};
use retro_wgpu::present::WindowHandles;
use sdl3_sys::everything::*;
use std::ffi::{c_void, CStr};
use std::num::NonZeroIsize;
use std::ptr::{null_mut, NonNull};

pub struct Window {
    raw: *mut SDL_Window,
    pads: Pads,
    motors: Motors,
    /// The pad that the log knows.
    told: Option<u32>,
    /// Scan codes held down.
    held: Vec<u8>,
    /// Pressed since the last look, so that a quick tap between two steps is not lost.
    tapped: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub close: bool,
    /// The picture's size changed.
    pub resized: bool,
    /// The window went to another screen, or a screen changed its rate.
    pub other_screen: bool,
    /// Alt and Return: between window and whole screen.
    pub switch_fullscreen: bool,
    pub focus: Option<bool>,
}

fn failure(what: &str) -> String {
    format!("{what}: {}", unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy())
}

const TITLE: &CStr = c"reDuckburg";
const TITLE_HALTED: &CStr = c"reDuckburg - pause";

fn show(text: &str, over: *mut SDL_Window) {
    let Ok(text) = std::ffi::CString::new(text.replace('\0', " ")) else { return };
    if !unsafe { SDL_ShowSimpleMessageBox(SDL_MESSAGEBOX_WARNING, TITLE.as_ptr(), text.as_ptr(), over) } {
        crate::tell!("{}", failure("the message could not be shown"));
    }
}

/// Like [`Window::tell`] where there is no window yet, or none any more. On the main thread.
pub fn tell(text: &str) {
    show(text, null_mut());
}

impl Window {
    /// Opens the window and gives the handles a presenter needs.
    ///
    /// # Safety
    /// On the main thread, once at a time. The handles are good as long as the window lives.
    pub unsafe fn open(size: (u32, u32), fullscreen: bool) -> Result<(Self, WindowHandles), String> {
        if !SDL_Init(SDL_INIT_VIDEO) {
            return Err(failure("no video"));
        }
        let mut flags = SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY;
        if fullscreen {
            flags |= SDL_WINDOW_FULLSCREEN;
        }
        let raw = SDL_CreateWindow(TITLE.as_ptr(), size.0 as i32, size.1 as i32, flags);
        if raw.is_null() {
            return Err(failure("no window"));
        }
        SDL_SyncWindow(raw);
        let window = Self { raw, pads: Pads::open(None)?, motors: Motors::default(), told: None, held: vec![], tapped: vec![] };
        let handles = window.handles()?;
        Ok((window, handles))
    }

    unsafe fn handles(&self) -> Result<WindowHandles, String> {
        let properties = SDL_GetWindowProperties(self.raw);
        let pointer = |name: *const std::ffi::c_char| -> Option<NonNull<c_void>> {
            NonNull::new(SDL_GetPointerProperty(properties, name, null_mut()))
        };
        let number = |name: *const std::ffi::c_char| SDL_GetNumberProperty(properties, name, 0);
        let missing = || "the window has no native handle".to_string();
        match CStr::from_ptr(SDL_GetCurrentVideoDriver()).to_str() {
            Ok("wayland") => Ok(WindowHandles::wayland(
                pointer(SDL_PROP_WINDOW_WAYLAND_DISPLAY_POINTER).ok_or_else(missing)?,
                pointer(SDL_PROP_WINDOW_WAYLAND_SURFACE_POINTER).ok_or_else(missing)?,
            )),
            Ok("x11") => Ok(WindowHandles::xlib(
                pointer(SDL_PROP_WINDOW_X11_DISPLAY_POINTER),
                number(SDL_PROP_WINDOW_X11_SCREEN_NUMBER) as i32,
                number(SDL_PROP_WINDOW_X11_WINDOW_NUMBER) as u64,
            )),
            Ok("windows") => Ok(WindowHandles::win32(
                pointer(SDL_PROP_WINDOW_WIN32_HWND_POINTER)
                    .and_then(|p| NonZeroIsize::new(p.as_ptr() as isize))
                    .ok_or_else(missing)?,
                pointer(SDL_PROP_WINDOW_WIN32_INSTANCE_POINTER).and_then(|p| NonZeroIsize::new(p.as_ptr() as isize)),
            )),
            other => Err(format!("windows of kind {other:?} are not supported")),
        }
    }

    /// Size in pixels.
    pub fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        unsafe { SDL_GetWindowSizeInPixels(self.raw, &mut w, &mut h) };
        (w.max(1) as u32, h.max(1) as u32)
    }

    /// Refresh rate of the screen the window is on; 0 if the system does not say.
    pub fn refresh_rate(&self) -> f32 {
        unsafe {
            let mode = SDL_GetCurrentDisplayMode(SDL_GetDisplayForWindow(self.raw));
            if mode.is_null() { 0.0 } else { (*mode).refresh_rate }
        }
    }

    /// Width and height of the screen that the window is on, in pixels, as the desktop has it; 0 if the system does not say.
    pub fn screen_size(&self) -> [u32; 2] {
        unsafe {
            let mode = SDL_GetDesktopDisplayMode(SDL_GetDisplayForWindow(self.raw));
            if mode.is_null() {
                return [0; 2];
            }
            [(*mode).w, (*mode).h].map(|side| (side as f32 * (*mode).pixel_density).round().max(0.0) as u32)
        }
    }

    /// What the system calls the screen that the window is on.
    pub fn screen_name(&self) -> String {
        unsafe {
            let name = SDL_GetDisplayName(SDL_GetDisplayForWindow(self.raw));
            if name.is_null() { "without a name".into() } else { CStr::from_ptr(name).to_string_lossy().into_owned() }
        }
    }

    /// The original writes it into the title, too.
    pub fn show_halted(&self, is_halted: bool) {
        unsafe { SDL_SetWindowTitle(self.raw, if is_halted { TITLE_HALTED } else { TITLE }.as_ptr()) };
    }

    /// Shows a message over the window and waits until the player has read it. If that fails, only the log has it.
    pub fn tell(&self, text: &str) {
        show(text, self.raw);
    }

    pub fn is_fullscreen(&self) -> bool {
        unsafe { SDL_GetWindowFlags(self.raw) }.0 & SDL_WINDOW_FULLSCREEN.0 != 0
    }

    pub fn is_minimized(&self) -> bool {
        unsafe { SDL_GetWindowFlags(self.raw) }.0 & SDL_WINDOW_MINIMIZED.0 != 0
    }

    pub fn set_fullscreen(&mut self, on: bool) -> Result<(), String> {
        if unsafe { SDL_SetWindowFullscreen(self.raw, on) } { Ok(()) } else { Err(failure("fullscreen")) }
    }

    /// Takes in everything that happened since the last call.
    pub fn poll(&mut self) -> Events {
        let mut out = Events::default();
        let mut event = SDL_Event::default();
        while unsafe { SDL_PollEvent(&mut event) } {
            match SDL_EventType(unsafe { event.r#type }) {
                SDL_EVENT_QUIT | SDL_EVENT_WINDOW_CLOSE_REQUESTED => out.close = true,
                SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED => out.resized = true,
                SDL_EVENT_WINDOW_DISPLAY_CHANGED | SDL_EVENT_DISPLAY_CURRENT_MODE_CHANGED => out.other_screen = true,
                SDL_EVENT_WINDOW_FOCUS_GAINED => out.focus = Some(true),
                SDL_EVENT_WINDOW_FOCUS_LOST => {
                    // Keys released elsewhere are never reported here.
                    self.held.clear();
                    out.focus = Some(false);
                }
                SDL_EVENT_KEY_DOWN => {
                    let key = unsafe { event.key };
                    if key.scancode == SDL_SCANCODE_RETURN && key.r#mod.0 & SDL_KMOD_ALT.0 != 0 {
                        out.switch_fullscreen |= !key.repeat;
                    } else if let Some(code) = scan::from_sdl(key.scancode.0 as u32) {
                        if !key.repeat {
                            self.held.push(code);
                            self.tapped.push(code);
                        }
                    }
                }
                SDL_EVENT_KEY_UP => {
                    let code = scan::from_sdl(unsafe { event.key }.scancode.0 as u32);
                    self.held.retain(|c| Some(*c) != code);
                }
                _ => {}
            }
        }
        out
    }

    /// Scan codes down now, and `with_short` also those that went down and up again since the last call.
    pub fn take_keys(&mut self, with_short: bool) -> Vec<u8> {
        let mut keys = std::mem::take(&mut self.tapped);
        if !with_short {
            keys.clear();
        }
        keys.extend(&self.held);
        keys
    }

    pub fn pad(&mut self) -> Option<RealPad> {
        let read = self.pads.poll().map(|s| real_pad(&s));
        let pad = read.and_then(|_| open_pad());
        let id = pad.map(|p| p.0 .0);
        if id != self.told {
            self.told = id;
            match pad {
                Some((id, pad)) => crate::tell!("a pad: {}", about(id, pad)),
                None => crate::tell!("the pad is gone"),
            }
        }
        read
    }

    /// Lets the pad in use vibrate, the heavy motor and the light one with a strength from 0 to 1. To be asked for in every picture.
    pub fn vibrate(&mut self, motors: [f32; 2]) {
        self.motors.run(motors);
    }

    /// How many commands went to the motors.
    pub fn commands(&self) -> usize {
        self.motors.commands()
    }

    /// What was written to the motors, for the log.
    pub fn about_motors(&self) -> Option<String> {
        self.motors.summary()
    }

    /// Maker of the pad in use, for the pictures in prompts.
    pub fn pad_family(&self) -> Family {
        unsafe {
            let mut count = 0;
            let ids = SDL_GetGamepads(&mut count);
            let first = if ids.is_null() || count == 0 { None } else { Some(*ids) };
            SDL_free(ids.cast());
            first.map_or(Family::Generic, |id| {
                let deck = std::env::var_os("SteamDeck").is_some();
                Family::of(SDL_GetGamepadVendorForID(id), SDL_GetGamepadProductForID(id), SDL_GetGamepadTypeForID(id).0, deck)
            })
        }
    }
}

/// For the log.
fn about(id: SDL_JoystickID, pad: *mut SDL_Gamepad) -> String {
    unsafe {
        let text = |p: *const std::ffi::c_char| if p.is_null() { "?".into() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
        let mut count = 0;
        SDL_free(SDL_GetGamepads(&mut count).cast());
        let vibrates = SDL_GetBooleanProperty(SDL_GetGamepadProperties(pad), SDL_PROP_GAMEPAD_CAP_RUMBLE_BOOLEAN, false);
        format!(
            "{}, {:04x}:{:04x}, at {}, number {} of {count}, it can vibrate: {}",
            text(SDL_GetGamepadName(pad)),
            SDL_GetGamepadVendor(pad),
            SDL_GetGamepadProduct(pad),
            text(SDL_GetGamepadPath(pad)),
            id.0,
            if vibrates { "yes" } else { "NO" }
        )
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { SDL_DestroyWindow(self.raw) };
    }
}

fn real_pad(s: &gamepad::Snapshot) -> RealPad {
    const PARTS: [(usize, Part); 14] = [
        (gamepad::SOUTH, Part::South),
        (gamepad::EAST, Part::East),
        (gamepad::WEST, Part::West),
        (gamepad::NORTH, Part::North),
        (gamepad::BACK, Part::Back),
        (gamepad::START, Part::Start),
        (gamepad::LEFT_STICK, Part::LeftStickPress),
        (gamepad::RIGHT_STICK, Part::RightStickPress),
        (gamepad::LEFT_SHOULDER, Part::LeftShoulder),
        (gamepad::RIGHT_SHOULDER, Part::RightShoulder),
        (gamepad::DPAD_UP, Part::Up),
        (gamepad::DPAD_DOWN, Part::Down),
        (gamepad::DPAD_LEFT, Part::Left),
        (gamepad::DPAD_RIGHT, Part::Right),
    ];
    let axis = |a, b| [s.axes[a], s.axes[b]];
    let mut pad = RealPad::default();
    pad.left = axis(gamepad::LEFT_X, gamepad::LEFT_Y);
    pad.right = axis(gamepad::RIGHT_X, gamepad::RIGHT_Y);
    pad.triggers = axis(gamepad::LEFT_TRIGGER, gamepad::RIGHT_TRIGGER);
    for (index, part) in PARTS {
        if s.buttons[index] {
            pad.press(part);
        }
    }
    pad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_reading_keeps_its_places() {
        let mut s = gamepad::Snapshot::default();
        s.buttons[gamepad::WEST] = true;
        s.axes[gamepad::RIGHT_TRIGGER] = 300;
        s.axes[gamepad::LEFT_Y] = -5;
        let mut want = RealPad::default();
        want.left = [0, -5];
        want.triggers = [0, 300];
        want.press(Part::West);
        assert_eq!(real_pad(&s), want);
    }
}
