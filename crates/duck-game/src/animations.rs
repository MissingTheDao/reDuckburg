//! The tables of all animations. The shared data has them with room for the largest level; a level brings what it adds.

use crate::level_start::{StartError, Variables};
use osp_engine::animation::Bank;
use osp_engine::limbs::Joint;
use osp_image::{Image, LayoutError, Link, OrigLayout};

/// Tables in the order of the files, with the size of an element.
const SIZES: [u32; 12] = [0x38, 12, 8, 4, 6, 10, 0x10, 2, 4, 0x24, 12, 8];
/// This one has pointers in it.
const WITH_POINTERS: usize = 10;

/// Where the tables are, and how many of the elements every level shares.
pub struct Tables {
    places: [u32; 12],
    filled: [u32; 12],
    /// Place and length of the list of everything that the player can do.
    pub controls: (u32, u32),
    /// The list of languages, each with a list of its texts, and how many there are.
    pub languages: (u32, u32),
    /// Leads to the texts that are the same in all languages.
    pub common_texts: u32,
}

/// Per table four numbers; the second is the number of elements, the last how many of them are shared.
fn numbers(file: &mut Variables) -> Result<[[u32; 4]; 12], StartError> {
    let mut all = [[0; 4]; 12];
    let bytes = file.plain(12 * 16)?;
    for (number, bytes) in all.iter_mut().flatten().zip(bytes.as_chunks().0) {
        *number = u32::from_le_bytes(*bytes);
    }
    Ok(all)
}

impl Tables {
    /// From the shared data's variables.
    pub fn read(file: &mut Variables) -> Result<Self, StartError> {
        /// Variables in front of the controls: the identity, a stack of 50 transforms and its height, two lists, texts, and
        /// one more.
        const BEFORE: usize = 1 + 50 + 1 + 2 + 0xb0 / 4 + 1;
        /// The state of the devices has the number of controls in it.
        const DEVICES: usize = 0xb20;
        const COUNT: usize = 0x700;
        file.skip(BEFORE + COUNT / 4)?;
        let count = file.value()?;
        file.skip((DEVICES - COUNT) / 4 - 1)?;
        let controls = (file.value()?, count);
        // Two values of the animations, how many languages there are, their list with the texts, and those of all languages.
        file.skip(2)?;
        let count = file.value()?;
        let languages = (file.value()?, count);
        let common_texts = file.value()?;
        let filled = numbers(file)?.map(|n| n[1]);
        let mut places = [0; 12];
        for place in &mut places {
            *place = file.value()?;
        }
        // The list of actors that are always there.
        file.skip(1)?;
        file.finish()?;
        Ok(Self { places, filled, controls, languages, common_texts })
    }

    /// Writes what a level adds behind the shared elements.
    pub fn add(&mut self, image: &mut Image, file: &mut Variables) -> Result<(), StartError> {
        let numbers = numbers(file)?;
        for (i, [_, count, room, shared]) in numbers.into_iter().enumerate() {
            /// Keeps sizes in bytes within 32 bits.
            const MOST: u32 = 1 << 20;
            if shared != self.filled[i] || count < shared || count > room || room > MOST {
                return Err(file.fail("a table does not continue its shared part, or is larger than its room"));
            }
            let at = self.places[i] + SIZES[i] * shared;
            let size = SIZES[i] * (count - shared);
            if i == WITH_POINTERS {
                for offset in (0..size).step_by(4) {
                    image.write(at + offset, file.value()?.to_le_bytes())?;
                }
            } else {
                image.bytes_mut(at, size)?.copy_from_slice(file.plain(size as usize)?);
            }
            self.filled[i] = count;
        }
        Ok(())
    }

    fn table<T: OrigLayout>(&self, image: &Image, i: usize) -> Result<Vec<T>, LayoutError> {
        assert_eq!(T::SIZE, SIZES[i]);
        (0..self.filled[i]).map(|n| T::from_image(image, self.places[i] + n * T::SIZE, &mut Link::new())).collect()
    }

    /// Registers the joints, which the figures count by their place in the table.
    pub fn link_joints(&self, link: &mut Link) {
        const JOINTS: usize = 3;
        for i in 0..self.filled[JOINTS] {
            link.id::<Joint>(self.places[JOINTS] + i * Joint::SIZE);
        }
    }

    pub fn bank(&self, image: &Image) -> Result<Bank, LayoutError> {
        Ok(Bank {
            animations: self.table(image, 0)?,
            vectors: self.table(image, 1)?,
            rotations: self.table(image, 2)?,
            objects: self.table(image, 4)?,
            frames: self.table(image, 5)?,
            channels: self.table(image, 6)?,
            numbers: self.table(image, 7)?,
            key_of_frame: self.table(image, 8)?,
            keys: self.table(image, 9)?,
            blends: self.table(image, 11)?,
        })
    }
}
