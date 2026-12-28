//! Pictures of the buttons that the player has in hand, for the texts of the game.

use crate::buttons::{draw, Font};
use crate::controls::{part_for, Axis, Control, RealPad};
use crate::glyph::Family;
use duck_render::GameRenderer;
use duck_seam::{Assets, Texture};
use duck_settings::{PadLayout, Settings};
use osp_engine::draw::{ButtonPicture, Buttons, TextureId};
use osp_engine::effects::Wish;
use retro_wgpu::Gpu;

/// Numbers that no level comes to.
const FIRST: u32 = 0x4000_0000;
/// Pixels. They are shown smaller, which the graphics card does well.
const HEIGHT: u32 = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Device {
    Keyboard,
    Pad(Family),
}

pub struct Prompts {
    is_on: bool,
    device: Device,
    keys: Vec<u8>,
    pad: Hands,
    font: Option<Font>,
    /// For which device and layout the pictures are that the renderer has.
    shown: Option<(Device, PadLayout, Buttons)>,
}

/// What of a pad is held: each button, and whether each stick is more than half of its way from its rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Hands {
    buttons: i64,
    sticks: [bool; 4],
}

impl Hands {
    fn of(pad: &RealPad) -> Self {
        const HALF: i64 = 16384;
        let [lx, ly, rx, ry, left, right, buttons] = pad.numbers();
        let is_far = |x: i64, y: i64| x * x + y * y > HALF * HALF;
        Self { buttons, sticks: [is_far(lx, ly), is_far(rx, ry), left > HALF, right > HALF] }
    }

    /// Something is held that was not before.
    fn is_new(&self, before: &Self) -> bool {
        self.buttons & !before.buttons != 0 || self.sticks.iter().zip(before.sticks).any(|(now, then)| *now && !then)
    }
}

fn name(device: Device, layout: PadLayout, wish: Wish) -> String {
    let Device::Pad(family) = device else {
        // The game has several keys for each, and these are the ones that its texts name.
        let key = match wish {
            Wish::Jump => "v",
            Wish::Hit => "b",
            Wish::Confirm => "enter",
            Wish::Walk => "arrows",
        };
        return format!("keyboard/{key}");
    };
    let control = match wish {
        // The game's button for jumping is its "ok", too.
        Wish::Jump | Wish::Confirm => Control::Button(2),
        Wish::Hit => Control::Button(1),
        Wish::Walk => Control::Axis(Axis::X),
    };
    let part = part_for(layout, control).expect("every layout has these");
    format!("{}/{}", family.folder(), family.glyph(part).name)
}

impl Prompts {
    pub fn new(settings: &Settings) -> Self {
        Self { is_on: settings.button_pictures, device: Device::Keyboard, keys: vec![], pad: Hands::default(), font: None, shown: None }
    }

    /// The player wants them, or does not want them any more.
    pub fn turn(&mut self, on: bool) {
        self.is_on = on;
    }

    /// Before each step: the keys and the pad as they are. What was pressed last says what the player has in hand. A stick counts
    /// from half of its way on, so that one that trembles changes nothing.
    pub fn note(&mut self, keys: &[u8], pad: Option<(&RealPad, Family)>) {
        let hands = pad.map_or(Hands::default(), |(pad, _)| Hands::of(pad));
        if keys.iter().any(|k| !self.keys.contains(k)) {
            self.device = Device::Keyboard;
        } else if let Some((_, family)) = pad.filter(|_| hands.is_new(&self.pad)) {
            self.device = Device::Pad(family);
        }
        self.keys = keys.to_vec();
        self.pad = hands;
    }

    /// For pictures without a player: as if this was pressed last. `None`: a key.
    pub fn hold(&mut self, pad: Option<Family>) {
        self.device = pad.map_or(Device::Keyboard, Device::Pad);
    }

    /// The pad whose buttons are shown, `None` for the keyboard.
    pub fn held(&self) -> Option<Family> {
        match self.device {
            Device::Keyboard => None,
            Device::Pad(family) => Some(family),
        }
    }

    /// The renderer has just forgotten all pictures.
    pub fn new_level(&mut self, assets: &Assets) {
        self.shown = None;
        if assets.letters.is_empty() {
            return;
        }
        let texture = |id: TextureId| assets.textures.iter().find(|t| t.0 == id).map(|t| &t.1);
        self.font = Font::new(assets.letters.iter().map(|id| texture((*id)?)));
        if self.font.is_none() {
            crate::tell!("the game's letters are not as they should be: its texts name keys as before");
        }
    }

    /// Before each picture: what texts show in the place of the names of keys. Draws it anew when the player took another device.
    pub fn show(&mut self, gpu: &Gpu, renderer: &mut GameRenderer, layout: PadLayout) -> Option<Buttons> {
        self.show_with(layout, |id, picture| renderer.load(gpu, id, picture))
    }

    /// `None` if a picture is missing: then the texts name keys as before.
    fn show_with(&mut self, layout: PadLayout, mut load: impl FnMut(TextureId, &Texture) -> Result<(), String>) -> Option<Buttons> {
        let font = self.font.as_ref().filter(|_| self.is_on)?;
        if let Some((_, _, buttons)) = self.shown.filter(|s| (s.0, s.1) == (self.device, layout)) {
            return Some(buttons);
        }
        let pictures = Wish::ALL.map(|wish| draw(&name(self.device, layout, wish), font, HEIGHT));
        let pictures = pictures.into_iter().collect::<Option<Vec<Texture>>>()?;
        let mut all = [ButtonPicture { texture: TextureId(FIRST), width: 1.0 }; 4];
        for ((picture, place), number) in pictures.iter().zip(&mut all).zip(FIRST..) {
            *place = ButtonPicture { texture: TextureId(number), width: picture.width as f32 / picture.height as f32 };
            if let Err(why) = load(place.texture, picture) {
                crate::tell!("no pictures of buttons: {why}");
                self.font = None;
                return None;
            }
        }
        self.shown = Some((self.device, layout, Buttons(all)));
        Some(Buttons(all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::Part;
    use duck_settings::Preset;

    fn modern() -> Prompts {
        Prompts::new(&Settings::new(Preset::Modern))
    }

    #[test]
    fn the_last_press_says_what_the_player_has_in_hand() {
        let mut prompts = modern();
        let mut pad = RealPad::default();
        let ps = Family::PlayStation;
        prompts.note(&[], Some((&pad, ps)));
        assert_eq!(prompts.device, Device::Keyboard, "a pad that only lies there");
        pad.left = [9000, -9000];
        prompts.note(&[], Some((&pad, ps)));
        assert_eq!(prompts.device, Device::Keyboard, "a stick that trembles");
        pad.press(Part::South);
        prompts.note(&[], Some((&pad, ps)));
        assert_eq!(prompts.device, Device::Pad(ps));
        prompts.note(&[47], Some((&pad, ps)));
        assert_eq!(prompts.device, Device::Keyboard, "though the button is still held");
        prompts.note(&[47], Some((&pad, ps)));
        assert_eq!(prompts.device, Device::Keyboard, "nothing is new");
        pad.left = [20000, 0];
        prompts.note(&[47], Some((&pad, ps)));
        assert_eq!(prompts.device, Device::Pad(ps), "though the key is still held");
        prompts.note(&[47], None);
        assert_eq!(prompts.device, Device::Pad(ps), "its cable was pulled out, and no key was pressed yet");
        prompts.note(&[47, 48], None);
        assert_eq!(prompts.device, Device::Keyboard);
    }

    #[test]
    fn pictures_follow_the_layout() {
        let of = |device, layout| Wish::ALL.map(|w| name(device, layout, w));
        let pad = Device::Pad;
        assert_eq!(of(pad(Family::PlayStation), PadLayout::Modern), ["cross", "square", "cross", "left_stick"].map(|n| format!("playstation/{n}")));
        assert_eq!(of(pad(Family::Xbox), PadLayout::Original), ["b", "a", "b", "left_stick"].map(|n| format!("xbox/{n}")));
        assert_eq!(of(pad(Family::Switch), PadLayout::Modern), ["b", "y", "b", "left_stick"].map(|n| format!("switch/{n}")));
        assert_eq!(of(Device::Keyboard, PadLayout::Modern), ["v", "b", "enter", "arrows"].map(|n| format!("keyboard/{n}")));
        let font = crate::buttons::tests::font();
        let families = Family::ALL.map(pad).into_iter().chain([Device::Keyboard]);
        for (device, layout) in families.flat_map(|f| [PadLayout::Original, PadLayout::Modern].map(|l| (f, l))) {
            of(device, layout).iter().for_each(|n| assert!(draw(n, &font, 32).is_some(), "{n}"));
        }
    }

    fn level() -> Assets {
        let bar = |x: u32| if (20..44).contains(&x) { 255 } else { 0 };
        let rgba = (0..64 * 64).flat_map(|i| [255, 255, 255, bar(i % 64)]).collect();
        let letter = Texture { width: 64, height: 64, rgba, key: None };
        Assets { textures: vec![(TextureId(7), letter)], letters: vec![Some(TextureId(7)); 0x3b], ..Assets::default() }
    }

    #[test]
    fn every_level_and_every_device_gets_its_pictures_once() {
        let mut prompts = modern();
        let loads = |prompts: &mut Prompts| {
            let mut count = 0;
            let shows = prompts.show_with(PadLayout::Modern, |_, _| { count += 1; Ok(()) });
            (count, shows.is_some())
        };
        assert_eq!(loads(&mut prompts), (0, false), "no letters yet");
        prompts.new_level(&level());
        assert_eq!([loads(&mut prompts), loads(&mut prompts)], [(4, true), (0, true)]);
        // The renderer forgets everything with a level, and with a film between two.
        prompts.new_level(&level());
        assert_eq!(loads(&mut prompts), (4, true));
        prompts.new_level(&Assets::default());
        assert_eq!(loads(&mut prompts), (4, true));
        prompts.hold(Some(Family::Xbox));
        assert_eq!([loads(&mut prompts), loads(&mut prompts)], [(4, true), (0, true)]);
        prompts.hold(None);
        assert_eq!(prompts.show_with(PadLayout::Modern, |_, _| Err("no room".into())), None);
        assert_eq!(loads(&mut prompts), (0, false), "it does not try again before the next level");
    }

    #[test]
    fn original_has_no_pictures() {
        let mut original = Prompts::new(&Settings::new(Preset::Original));
        original.new_level(&level());
        assert_eq!(original.show_with(PadLayout::Original, |_, _| panic!("loaded")), None);
    }
}
