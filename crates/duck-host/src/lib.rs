//! Window, input, pacing and the program's loop.

/// A line for the log.
#[macro_export]
macro_rules! tell {
    ($($what:tt)*) => { $crate::log::line(format_args!($($what)*)) };
}

pub mod adapts;
pub mod ahead;
pub mod buttons;
pub mod clock;
pub mod controls;
pub mod cut_out;
pub mod felt;
pub mod glyph;
pub mod hold;
pub mod keep;
pub mod log;
pub mod motors;
pub mod own_buttons;
pub mod own_settings;
pub mod patient;
pub mod prompts;
pub mod record;
pub mod run;
pub mod screen;
pub mod times;
pub mod title;
pub mod scan;
pub mod window;

/// What a picture may show beyond the original's, as the settings want it. Everything that draws a picture of the game asks for it here, so that what is
/// measured and compared is what the player sees.
pub fn wish(list: &mut osp_engine::draw::DrawList, settings: &duck_settings::Settings) {
    let is_wide = settings.aspect != duck_settings::Aspect::Original;
    // The game knows nothing of what a wide picture has at its sides.
    list.whole_figures = settings.whole_figures || is_wide;
    list.filled_sides = settings.filled_sides && is_wide;
    list.early_particles = settings.effects_from_the_first_picture;
    list.wants_figure_shadows = settings.figure_shadows;
    list.fitted_spots = settings.fitted_spots;
    list.button_hints = settings.button_hints;
}
