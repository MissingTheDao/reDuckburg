//! The settings on the port's own page in the menu: what they are now, and what a press changes. All of them act outside of the
//! game's steps, so they count at once, and no play depends on them.

use duck_seam::{MenuRow, MenuValue};
use duck_settings::{PadLayout, Seconds, Settings, Volume};

/// Name in the settings, from top to bottom.
const ROWS: [(MenuRow, &str); 11] = [
    (MenuRow::Speech, "speech_volume"),
    (MenuRow::SofterMusic, "duck_music"),
    (MenuRow::StickCamera, "stick_camera"),
    (MenuRow::ButtonPictures, "button_pictures"),
    (MenuRow::ButtonHints, "button_hints"),
    (MenuRow::PauseWithoutPad, "pause_without_pad"),
    (MenuRow::Vibration, "vibration"),
    (MenuRow::SaveAfterLevel, "save_after_level"),
    (MenuRow::LoadingPicture, "loading_picture_seconds"),
    (MenuRow::FigureShadows, "figure_shadows"),
    (MenuRow::PauseOnPlates, "pause_on_plates"),
];

pub fn rows(settings: &Settings) -> Vec<(MenuRow, MenuValue)> {
    let value = |row| match row {
        MenuRow::Speech => MenuValue::Percent(settings.speech_volume.of_100()),
        MenuRow::SofterMusic => MenuValue::Is(settings.duck_music),
        MenuRow::StickCamera => MenuValue::Is(settings.stick_camera),
        MenuRow::ButtonPictures => MenuValue::Is(settings.button_pictures),
        MenuRow::ButtonHints => MenuValue::Is(settings.button_hints),
        MenuRow::PauseWithoutPad => MenuValue::Is(settings.pause_without_pad),
        MenuRow::Vibration => MenuValue::Percent(settings.vibration.of_100()),
        MenuRow::SaveAfterLevel => MenuValue::Is(settings.save_after_level),
        MenuRow::LoadingPicture => MenuValue::Seconds(settings.loading_picture_seconds.0),
        MenuRow::FigureShadows => MenuValue::Is(settings.figure_shadows),
        MenuRow::PauseOnPlates => MenuValue::Is(settings.pause_on_plates),
        _ => unreachable!("not in the list above"),
    };
    let own = ROWS.iter().map(|(row, _)| (*row, value(*row)));
    // The original's layout has nothing to choose.
    let pad = (settings.pad_layout == PadLayout::Modern).then_some(MenuRow::PadButtons);
    own.chain(pad.into_iter().chain([MenuRow::Keys]).map(|row| (row, MenuValue::Leads))).collect()
}

/// The next value of a row, or the one before. Numbers stop at their ends.
pub fn change(settings: &mut Settings, row: MenuRow, more: bool) {
    const TENTH: u8 = 10;
    let to = |now: u8, step: u8, most: u8| if more { (now + step).min(most) } else { now.saturating_sub(step) };
    let percent = |now: Volume| {
        // Whatever a file said, the page counts in tens.
        let now = now.of_100();
        let now = if more { now / TENTH * TENTH } else { now.div_ceil(TENTH) * TENTH };
        Volume::percent(to(now, TENTH, 100)).expect("at most 100")
    };
    match row {
        MenuRow::Speech => settings.speech_volume = percent(settings.speech_volume),
        MenuRow::SofterMusic => settings.duck_music ^= true,
        MenuRow::StickCamera => settings.stick_camera ^= true,
        MenuRow::ButtonPictures => settings.button_pictures ^= true,
        MenuRow::ButtonHints => settings.button_hints ^= true,
        MenuRow::PauseWithoutPad => settings.pause_without_pad ^= true,
        MenuRow::Vibration => settings.vibration = percent(settings.vibration),
        MenuRow::SaveAfterLevel => settings.save_after_level ^= true,
        MenuRow::LoadingPicture => settings.loading_picture_seconds = Seconds(to(settings.loading_picture_seconds.0, 1, Seconds::MOST)),
        MenuRow::FigureShadows => settings.figure_shadows ^= true,
        MenuRow::PauseOnPlates => settings.pause_on_plates ^= true,
        // See `own_buttons`.
        MenuRow::PadButtons | MenuRow::Keys | MenuRow::Does(_) | MenuRow::UsualOnes => {}
    }
}

/// The line for the player's file.
pub fn kept(settings: &Settings, row: MenuRow) -> (String, String) {
    let (_, name) = ROWS.iter().find(|r| r.0 == row).expect("every row has its name");
    (name.to_string(), duck_settings::find(name).expect("a setting").of(settings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_settings::Preset;

    #[test]
    fn every_row_changes_its_own_setting_and_back() {
        // A number at its lower end would not change.
        let first = Settings { loading_picture_seconds: Seconds(3), ..Settings::new(Preset::Modern) };
        for (i, (row, name)) in ROWS.iter().enumerate() {
            let mut s = first.clone();
            change(&mut s, *row, false);
            let differs: Vec<_> = duck_settings::TABLE.iter().filter(|e| e.of(&s) != e.of(&first)).map(|e| e.name).collect();
            assert_eq!(differs, [*name]);
            assert_eq!(kept(&s, *row), (name.to_string(), duck_settings::find(name).unwrap().of(&s)));
            assert_ne!(rows(&s)[i], rows(&first)[i], "it is seen");
            change(&mut s, *row, true);
            assert_eq!(s, first);
        }
    }

    #[test]
    fn numbers_stop_at_their_ends() {
        let mut s = Settings::new(Preset::Modern);
        (0..20).for_each(|_| change(&mut s, MenuRow::Speech, false));
        (0..20).for_each(|_| change(&mut s, MenuRow::LoadingPicture, true));
        assert_eq!((s.speech_volume.of_100(), s.loading_picture_seconds), (0, Seconds(10)));
        s.speech_volume = Volume::percent(35).unwrap();
        change(&mut s, MenuRow::Speech, true);
        assert_eq!(s.speech_volume.of_100(), 40);
        s.speech_volume = Volume::percent(35).unwrap();
        change(&mut s, MenuRow::Speech, false);
        assert_eq!(s.speech_volume.of_100(), 30);
    }
}
