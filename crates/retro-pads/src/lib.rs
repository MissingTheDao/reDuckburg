//! What a port of an old game needs around a pad, without the game and without the device: [`shock`] says how strongly it vibrates, [`assign`] which
//! button does what when the player may choose. Neither knows a menu page; both are asked once in every step.

pub mod assign;
pub mod shock;
