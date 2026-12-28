//! The sizes that a player can choose, and how they are kept. The mode of the monitor is never changed: the picture is drawn at the size and
//! fitted into the window.

use duck_seam::ScreenWish;
use duck_settings::{Aspect, Resolution, Settings};
use osp_engine::draw::ScreenState;

/// Widths that people know, besides the monitor's own and half of it.
const WIDTHS: [u32; 4] = [1280, 1920, 2560, 3840];

/// How many lines the sizes for a monitor have, from few to its own. Their width comes from its shape.
fn lines([width, height]: [u32; 2]) -> Vec<u32> {
    let of_width = |w: u32| (f64::from(height) * f64::from(w) / f64::from(width.max(1)) / 2.0).round() as u32 * 2;
    let mut all: Vec<u32> = WIDTHS.into_iter().filter(|w| *w < width).map(of_width).collect();
    // Smaller than the smallest of them nothing is of use, unless the monitor itself is.
    all.extend(Some(height / 2).filter(|_| width / 2 >= WIDTHS[0]));
    all.push(height);
    // In a file this number says HIGH, which is the automatic size.
    // And below the least that a file can say there is nothing: the system may not know its screen.
    all.retain(|lines| *lines != Resolution::HIGH && *lines >= 240);
    all.sort_unstable();
    all.dedup();
    all
}

/// The settings to draw by. Someone may have chosen a size for a larger monitor: that counts as the automatic one here, and stays kept.
pub fn drawn(settings: &Settings, monitor: [u32; 2]) -> Settings {
    let mut drawn = settings.clone();
    drawn.resolution = match settings.drawn_resolution() {
        Resolution::Lines(n) if n > monitor[1] && monitor[1] > 0 => Resolution::Window,
        other => other,
    };
    drawn
}

/// Carries out what the player asks for on the page of the graphics.
pub fn carry_out(wish: ScreenWish, settings: &mut Settings, monitor: [u32; 2]) {
    match wish {
        ScreenWish::Fullscreen => settings.fullscreen = !settings.fullscreen,
        ScreenWish::Widescreen => {
            settings.aspect = if settings.aspect == Aspect::Original { Aspect::Window } else { Aspect::Original };
        }
        ScreenWish::Larger | ScreenWish::Smaller => {
            let all = lines(monitor);
            let now = match drawn(settings, monitor).resolution {
                Resolution::Window => None,
                Resolution::Original => Some(480),
                Resolution::Lines(n) => Some(n),
            };
            let is_larger = wish == ScreenWish::Larger;
            let next = match now {
                None if is_larger => all.first(),
                None => all.last(),
                Some(n) if is_larger => all.iter().find(|l| **l > n),
                Some(n) => all.iter().rev().find(|l| **l < n),
            };
            settings.resolution = next.map_or(Resolution::Window, |n| Resolution::Lines(*n));
        }
    }
}

/// What the page says. `picture` is the size that is drawn.
pub fn state(settings: &Settings, monitor: [u32; 2], picture: (u32, u32)) -> ScreenState {
    ScreenState {
        size: [picture.0, picture.1],
        is_automatic: drawn(settings, monitor).resolution == Resolution::Window,
        is_fullscreen: settings.fullscreen,
        is_wide: settings.aspect != Aspect::Original,
    }
}

/// The lines for the player's file: only what is other than before. The rest may come from a preset that was asked for this once.
pub fn kept(before: &Settings, settings: &Settings) -> Vec<(String, String)> {
    const NAMES: [&str; 3] = ["resolution", "fullscreen", "aspect"];
    let (before, all) = (before.write(), settings.write());
    let changed = all.lines().zip(before.lines()).filter(|(now, before)| now != before).filter_map(|(now, _)| now.split_once('='));
    changed.map(|(name, value)| (name.trim().to_string(), value.trim().to_string())).filter(|l| NAMES.contains(&l.0.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_render::picture_size;
    use duck_settings::Preset;

    const WIDE: [u32; 2] = [3440, 1440];

    fn drawn_size(settings: &Settings, monitor: [u32; 2], window: (u32, u32)) -> (u32, u32) {
        picture_size(window, &drawn(settings, monitor))
    }

    #[test]
    fn the_sizes_have_the_shape_of_the_monitor() {
        let sizes = |monitor: [u32; 2]| {
            let mut settings = Settings::new(Preset::Modern);
            let mut all = vec![];
            for _ in 0..20 {
                carry_out(ScreenWish::Larger, &mut settings, monitor);
                if settings.resolution == Resolution::Window {
                    return all;
                }
                all.push(drawn_size(&settings, monitor, (monitor[0], monitor[1])));
            }
            panic!("never round: {all:?}");
        };
        assert_eq!(sizes(WIDE), [(1280, 536), (1720, 720), (1920, 804), (2560, 1072), (3440, 1440)]);
        assert_eq!(sizes([2560, 1440]), [(1280, 720), (1920, 1080), (2560, 1440)]);
        assert_eq!(sizes([1920, 1080]), [(1280, 720), (1920, 1080)]);
        assert_eq!(sizes([1280, 800]), [(1280, 800)]);
        // Of 768 lines there is only the automatic size.
        assert_eq!(sizes([1024, 768]), []);
        assert_eq!(sizes([1366, 768]), [(1280, 720)]);
        assert_eq!(sizes([0, 0]), []);
    }

    #[test]
    fn only_what_was_changed_is_kept() {
        let before = Settings::new(Preset::Original);
        let mut settings = before.clone();
        assert!(kept(&before, &settings).is_empty());
        settings.fullscreen = !settings.fullscreen;
        settings.speech_volume = duck_settings::Volume::percent(30).unwrap();
        let line = |name: &str, value: &str| (name.to_string(), value.to_string());
        assert_eq!(kept(&before, &settings), [line("fullscreen", "on")]);
        carry_out(ScreenWish::Larger, &mut settings, WIDE);
        assert_eq!(kept(&before, &settings).len(), 2);
    }

    #[test]
    fn up_and_down_are_each_others_way_back() {
        let mut settings = Settings::new(Preset::Modern);
        let mut way = vec![settings.resolution];
        for _ in 0..6 {
            carry_out(ScreenWish::Larger, &mut settings, WIDE);
            way.push(settings.resolution);
        }
        assert_eq!(way[0], way[6], "once round");
        for before in way.iter().rev().skip(1) {
            carry_out(ScreenWish::Smaller, &mut settings, WIDE);
            assert_eq!(settings.resolution, *before);
        }
    }

    #[test]
    fn a_kept_size_comes_back_and_older_files_still_mean_something() {
        for lines in [536, 720, 1072, 1440] {
            let chosen = Settings { resolution: Resolution::Lines(lines), fullscreen: true, aspect: Aspect::Original, ..Settings::new(Preset::Modern) };
            let mut again = Settings::new(Preset::Modern);
            let text: String = kept(&again, &chosen).iter().map(|(name, value)| format!("{name} = {value}\n")).collect();
            assert_eq!(again.read(&text), []);
            assert_eq!(again, chosen);
        }
        let older = |line: &str| {
            let mut settings = Settings::new(Preset::Modern);
            assert_eq!(settings.read(line), []);
            (state(&settings, WIDE, (0, 0)).is_automatic, drawn_size(&settings, WIDE, (3440, 1440)))
        };
        assert_eq!(older("resolution = 768"), (true, (3440, 1440)), "it was HIGH");
        assert_eq!(older("resolution = 480"), (false, (1146, 480)));
        assert_eq!(older("resolution = 600"), (false, (1432, 600)));
        // From one that is not in the list the way goes on in it.
        let mut settings = Settings { resolution: Resolution::Lines(600), ..Settings::new(Preset::Modern) };
        carry_out(ScreenWish::Larger, &mut settings, WIDE);
        assert_eq!(settings.resolution, Resolution::Lines(720));
    }

    #[test]
    fn a_smaller_monitor_draws_automatically_and_forgets_nothing() {
        let settings = Settings { resolution: Resolution::Lines(1440), ..Settings::new(Preset::Modern) };
        assert_eq!(drawn_size(&settings, [1920, 1080], (1920, 1080)), (1920, 1080));
        assert!(state(&settings, [1920, 1080], (1920, 1080)).is_automatic);
        assert_eq!(settings.resolution, Resolution::Lines(1440));
        assert_eq!(drawn_size(&settings, WIDE, (3440, 1440)), (3440, 1440));
    }

    #[test]
    fn widescreen_off_keeps_the_lines() {
        let mut settings = Settings { resolution: Resolution::Lines(720), ..Settings::new(Preset::Modern) };
        carry_out(ScreenWish::Widescreen, &mut settings, WIDE);
        assert_eq!(drawn_size(&settings, WIDE, (3440, 1440)), (960, 720));
        carry_out(ScreenWish::Widescreen, &mut settings, WIDE);
        assert_eq!(drawn_size(&settings, WIDE, (3440, 1440)), (1720, 720));
        // A small window may be drawn larger than it is, and is scaled down then.
        assert_eq!(drawn_size(&settings, WIDE, (900, 500)), (1296, 720));
    }
}
