//! Lists of the level's data.

use osp_image::{Field, Image, LayoutError, Link, OrigLayout};
use std::ops::Deref;

/// A list in the level's data. It never changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain<T>(Vec<T>);

impl<T> Deref for Chain<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<T: OrigLayout> OrigLayout for Chain<T> {
    const SIZE: u32 = 0xc;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let mut all = vec![];
        let mut element = u32::from_image(image, at, link)?;
        while element != 0 {
            all.push(T::from_image(image, element + 4, link)?);
            element = u32::from_image(image, element, link)?;
        }
        Ok(Self(all))
    }
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}
