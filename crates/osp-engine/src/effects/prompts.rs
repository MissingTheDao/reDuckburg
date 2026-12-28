//! Pictures of buttons in texts, in the place of what a text calls them. Only drawing knows of them: the texts of the game stay as
//! they are.

use super::Text;
use crate::draw::{ButtonPicture, Buttons};
use osp_image::Id;
use std::collections::HashMap;

/// What the player presses for something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wish {
    Jump,
    Hit,
    Confirm,
    Walk,
}

impl Wish {
    pub const ALL: [Self; 4] = [Self::Jump, Self::Hit, Self::Confirm, Self::Walk];

    pub(super) fn picture(self, of: &Buttons) -> ButtonPicture {
        of.0[self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instead {
    Button(Wish),
    /// What stands there is left out.
    Nothing,
    Space,
}

/// A place in a text where something else is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub from: usize,
    /// How many bytes it takes the place of. 0: it is put between two.
    pub length: usize,
    pub shows: Instead,
}

/// The places of each text that has some, in their order.
pub type Prompts = HashMap<Id<Text>, Vec<Place>>;
