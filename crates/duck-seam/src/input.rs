//! What the player does in one step, as the game sees it.

use osp_engine::controls::{Axis, Devices};

/// The pad as the game sees it. Axes are -32767..=32767, y down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GamePad {
    pub axes: [i16; 3],
    /// Bit 0 is button 1.
    pub buttons: u32,
}

impl GamePad {
    pub fn is_down(&self, button: u8) -> bool {
        self.buttons & (1 << (button - 1)) != 0
    }
}

/// Everything the player does in one step. It is recorded, and nothing else of the devices reaches the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepInput {
    keys: [u64; 4],
    pub pad: Option<GamePad>,
    /// Right stick for the port's own camera, already without its rest; zero unless the setting is on.
    pub camera: [i16; 2],
}

impl StepInput {
    pub fn press_key(&mut self, scan_code: u8) {
        self.keys[usize::from(scan_code >> 6)] |= 1 << (scan_code & 63);
    }

    pub fn key(&self, scan_code: u8) -> bool {
        self.keys[usize::from(scan_code >> 6)] & (1 << (scan_code & 63)) != 0
    }

    /// What is held here and in `other`, too. An axis counts as held as long as it is not back in the middle.
    pub fn also_in(&self, other: &Self) -> Self {
        let pad = |mine: GamePad, theirs: GamePad| GamePad {
            axes: std::array::from_fn(|i| if theirs.axes[i] == 0 { 0 } else { mine.axes[i] }),
            buttons: mine.buttons & theirs.buttons,
        };
        Self {
            keys: std::array::from_fn(|i| self.keys[i] & other.keys[i]),
            pad: self.pad.zip(other.pad).map(|(a, b)| pad(a, b)),
            camera: [0; 2],
        }
    }

    /// Lets go of what is held in `what`.
    pub fn leave_out(&mut self, what: &Self) {
        self.keys.iter_mut().zip(what.keys).for_each(|(mine, theirs)| *mine &= !theirs);
        if let (Some(pad), Some(what)) = (&mut self.pad, what.pad) {
            pad.buttons &= !what.buttons;
            pad.axes.iter_mut().zip(what.axes).filter(|(_, held)| *held != 0).for_each(|(axis, _)| *axis = 0);
        }
    }
}

impl Devices for StepInput {
    fn key(&self, code: u8) -> bool {
        self.key(code)
    }

    fn button(&self, number: u8) -> bool {
        self.pad.is_some_and(|pad| pad.is_down(number))
    }

    fn axis(&self, axis: Axis) -> Option<i16> {
        self.pad.map(|pad| pad.axes[axis as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_held_can_be_left_out_until_it_is_let_go_of() {
        let input = |keys: &[u8], x: i16, buttons: u32| {
            let mut input = StepInput { pad: Some(GamePad { axes: [x, 0, 0], buttons }), ..StepInput::default() };
            keys.iter().for_each(|k| input.press_key(*k));
            input
        };
        let mut hidden = input(&[1, 200], 30000, 0b11);
        let mut now = input(&[1, 28], 20000, 0b110);
        hidden = hidden.also_in(&now);
        now.leave_out(&hidden);
        assert_eq!(now, input(&[28], 0, 0b100));
        assert_eq!(hidden.also_in(&input(&[], 0, 0)), input(&[], 0, 0));
    }

    #[test]
    fn keys_do_not_touch_each_other() {
        let mut input = StepInput::default();
        for code in [0, 63, 64, 255] {
            assert!(!input.key(code));
            input.press_key(code);
        }
        let down: Vec<u8> = (0..=255).filter(|&c| input.key(c)).collect();
        assert_eq!(down, [0, 63, 64, 255]);
    }
}
