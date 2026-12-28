//! The setup at the first start: from the player's own disc to a game that can be played. It opens a window of its own, leads through a few
//! pages and closes it again.
//!
//! [`pages`] says what stands where and what follows what, [`paint`] draws it with the game's renderer, `work` keeps everything slow away
//! from the window. [`disc`] is what the importer has to give.

pub mod desk;
pub mod disc;
mod hands;
mod importer;
pub mod letters;
pub mod pages;
pub mod paint;
pub mod room;
pub mod words;
mod work;

use desk::{Dialogs, Mouse, Pointed};
use disc::Discs;
use duck_host::clock::wait_until;
use duck_host::prompts::Prompts;
use duck_host::window::Window;
use duck_render::{picture_size, GameRenderer};
use duck_settings::{Preset, Settings};
use hands::Hands;
use osp_engine::draw::DrawList;
use pages::{Heard, Setup, Wish};
use paint::{Fit, Painter};
use room::{Opening, Room};
use retro_wgpu::present::Presenter;
use retro_wgpu::{Backend, GpuOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Wishes {
    /// The folder for the game's files.
    pub game: PathBuf,
    /// The player named that folder themselves, and the game can be played from it. Then nothing is copied: only the look and the language
    /// are asked.
    pub is_given: bool,
    /// Where the kept games and the settings go. The last page says it, nothing else is done with it.
    pub saves: PathBuf,
    /// As the game counts them. `None`: the one of the player's system.
    pub language: Option<u8>,
    /// What the player has chosen before, if they have.
    pub preset: Option<Preset>,
    pub fullscreen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub preset: Preset,
    pub language: Option<u8>,
}

/// Opens a window and leads through the pages. `None`: the player closed it. The game's files are in `wishes.game` afterwards.
///
/// On the main thread, and with no other window of ours open.
pub fn run(wishes: &Wishes) -> Result<Option<Done>, String> {
    run_with(importer::Importer, wishes)
}

const WINDOW: (u32, u32) = (1120, 700);
/// Between two looks at the keys and the pad, in milliseconds.
const PAUSE: i32 = 15;
/// A picture is drawn anew at least this often, in case the system lost the last one.
const AGAIN: Duration = Duration::from_millis(500);

/// So long at a time pictures of the menu are given to the graphics card.
const A_FEW: Duration = Duration::from_millis(6);
/// So long nobody waits for a picture that does not come.
const BLIND: Duration = Duration::from_secs(10);

/// By the same way as the game and no other: whoever has no Vulkan shall hear it here, and not after everything was copied.
fn presenter(window: &Window, handles: retro_wgpu::present::WindowHandles) -> Result<Presenter, String> {
    let (w, h) = window.size();
    // The window outlives it: see the order in `run_with`.
    let made = unsafe { Presenter::new(Backend::Vulkan, handles, w, h, true, &GpuOptions::default()) };
    made.map_err(|why| format!("no way to draw with Vulkan: {why}"))
}

/// The same with another importer, for trying out the pages.
pub fn run_with<D: Discs>(discs: D, wishes: &Wishes) -> Result<Option<Done>, String> {
    let settings = Settings::new(Preset::Modern);
    // Locals are dropped in reverse order, so the window goes last.
    let (mut window, handles) = unsafe { Window::open(WINDOW, wishes.fullscreen)? };
    let mut presenter = presenter(&window, handles)?;
    let mut renderer = GameRenderer::new(&presenter.gpu, presenter.format(), &settings)?;
    let mut painter = Painter::new()?;
    let mut setup = Setup::new(discs, wishes.game.clone(), wishes.saves.clone(), wishes.language.or_else(desk::language).unwrap_or(0)).preferring(wishes.preset);
    if wishes.is_given {
        setup.take_as_given();
    }
    let (mut hands, mut dialogs, mut prompts) = (Hands::default(), Dialogs::default(), Prompts::new(&settings));
    let mut list = DrawList::default();
    let mut shown = None;
    let mut told = String::new();
    let mut mouse = Mouse::default();
    let mut drawn_at = Instant::now();
    // When the room is drawn again.
    let mut next = drawn_at;
    let mut blind: Option<Instant> = None;
    let (mut room, mut opening): (Option<Room>, Option<Opening>) = (None, None);
    let (mut coming, mut is_menu_lost): (Option<Room>, bool) = (None, false);
    let mut has_no_menu: Option<disc::Place> = None;
    let mut began = Instant::now();
    loop {
        // A room that moves goes by the pace of the screen, and by the clock where nobody waits for the screen: a driver can be told not to, and a
        // window that is quite hidden may have none.
        let due = room.as_ref().map(|_| next);
        let left = |due: Instant| due.saturating_duration_since(Instant::now());
        desk::rest(match due {
            Some(due) => left(due).as_millis().clamp(1, PAUSE as u128) as i32,
            None if coming.is_some() => 1,
            None => PAUSE,
        });
        let window_size = window.size();
        let fit = Fit::new(window_size, picture_size(window_size, &settings));
        // What the mouse and the system's windows say, before the window clears the queue.
        let mut heard: Vec<Heard> = desk::pointed().into_iter().filter_map(|p| match p {
            Pointed::At { at, on_desktop, by } => mouse.moves_to(on_desktop, by).then(|| Heard::Point(fit.on_page(at))),
            Pointed::Click(at) => Some(Heard::Click(fit.on_page(at))),
            Pointed::Dropped(path) => Some(Heard::Path(path)),
        }).collect();
        let events = window.poll();
        if events.close {
            // What is half done is taken away as the setup is dropped.
            duck_host::tell!("setup: {}", setup.closed());
            return Ok(None);
        }
        if events.switch_fullscreen {
            if let Err(why) = window.set_fullscreen(!window.is_fullscreen()) {
                duck_host::tell!("{why}");
            }
        }
        if events.resized || events.switch_fullscreen {
            mouse.window_changed();
            let (w, h) = window.size();
            presenter.resize(w, h);
            shown = None;
        }
        let (keys, pad) = (window.take_keys(true), window.pad());
        prompts.note(&keys, pad.as_ref().map(|pad| (pad, window.pad_family())));
        heard.extend(hands.presses(&keys, pad.as_ref()).into_iter().map(Heard::Press));
        heard.extend(dialogs.answer());

        setup.look_after();
        for one in heard {
            match setup.hear(one) {
                Some(Wish::PickImage) => dialogs.ask(false),
                Some(Wish::PickFolder) => dialogs.ask(true),
                Some(Wish::ShowFile(file)) => desk::show(&file),
                Some(Wish::End(done)) => {
                    if done.is_none() {
                        duck_host::tell!("setup: {}", setup.closed());
                    }
                    return Ok(done);
                }
                None => {}
            }
        }

        // The game's own menu behind the pages, from the disc or from the copy, whichever is there.
        let menu = setup.menu();
        if opening.as_ref().is_some_and(|o| Some(&o.place) != menu.as_ref()) {
            opening = None;
        }
        let is_wanted = room.is_none() && coming.is_none() && opening.is_none() && !is_menu_lost && menu != has_no_menu;
        if let Some(place) = menu.filter(|_| is_wanted) {
            (opening, began) = (Opening::begin(setup.discs(), place), Instant::now());
        }
        if let Some(answer) = opening.as_ref().and_then(Opening::answer) {
            let place = opening.take().map(|o| o.place.clone());
            // It is only for the look: whatever is wrong with it, the setup goes on without.
            match answer {
                Ok(new) => coming = Some(new),
                Err(why) => {
                    duck_host::tell!("the setup goes on without the game's menu: {why}");
                    has_no_menu = place;
                }
            }
        }
        if let Some(mut new) = coming.take() {
            // A few of its pictures at a time, so that the mouse and the keys do not wait for them.
            let begin = Instant::now();
            let mut loads = Ok(());
            let mut is_all = false;
            while loads.is_ok() && !is_all && begin.elapsed() < A_FEW {
                match new.next_texture() {
                    Some((id, texture)) => loads = renderer.load(&presenter.gpu, id, &texture),
                    None => is_all = true,
                }
            }
            match loads {
                Err(why) => {
                    duck_host::tell!("the setup goes on without the game's menu: {why}");
                    is_menu_lost = true;
                }
                Ok(()) if is_all => {
                    duck_host::tell!("the setup shows the game's menu, {:.1} s after it began to read it", began.elapsed().as_secs_f32());
                    new.enter();
                    (room, shown) = (Some(new), None);
                }
                Ok(()) => coming = Some(new),
            }
        }
        if room.as_ref().is_some_and(Room::is_broken) {
            duck_host::tell!("the setup goes on without the game's menu: a mistake in it");
            (room, shown, is_menu_lost) = (None, None, true);
        }

        // Whoever is sent a log sees how far the player came.
        let step = setup.step();
        if step != told {
            duck_host::tell!("setup: {step}");
            told = step;
        }

        // On Windows such a window has no place for a picture.
        if window.is_minimized() {
            (shown, blind) = (None, None);
            continue;
        }
        let now = (setup.view(), prompts.held(), window_size);
        if let Some(room) = &mut room {
            // It moves, so there is always something new to see. The keys and the mouse are looked at in between.
            if let Some(due) = due {
                if left(due) > Duration::from_millis(1) {
                    continue;
                }
                wait_until(due);
                next = room::next_picture(due, Instant::now(), window.refresh_rate());
            }
            room.follow(Instant::now());
        } else if shown.as_ref() == Some(&now) && drawn_at.elapsed() < AGAIN {
            continue;
        }
        let (view, hand, _) = &now;
        let (drawn, loads) = painter.paint(view, setup.words(), fit, *hand, room.as_mut(), list);
        list = drawn;
        for (id, texture) in &loads.textures {
            renderer.load(&presenter.gpu, *id, texture)?;
        }
        renderer.draw(&presenter.gpu, &list, presenter.size());
        drawn_at = Instant::now();
        match presenter.present(&mut renderer.inner, false) {
            Ok(_) => (shown, blind) = (Some(now), None),
            // A locked screen or a driver that starts anew has none for a while. What is copied meanwhile is not given up for that.
            Err(why) => {
                renderer.inner.end_frame();
                if blind.is_none() {
                    duck_host::tell!("a picture of the setup could not be shown: {why}");
                }
                let since = blind.filter(|_| !setup.is_busy()).unwrap_or(drawn_at);
                if since.elapsed() > BLIND {
                    return Err(why);
                }
                (shown, blind) = (None, Some(since));
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    }
}
