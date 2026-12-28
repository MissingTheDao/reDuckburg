//! Declares native structs and enums together with their original layout, and
//! reports which bytes nobody has declared yet.

use crate::{Field, OrigLayout};
use std::ops::Range;

/// Declares a struct with the original offset in front of every field:
///
/// ```
/// osp_image::orig_struct! {
///     /// One link of a chain.
///     #[derive(Clone, Debug, PartialEq)]
///     pub struct Link12: 0x0c {
///         0x00 next: Option<osp_image::Id<Link12>>,
///         0x08 weight: f32,
///     }
/// }
/// ```
///
/// Offsets must rise, fields must not overlap, and the last must end inside
/// the size; anything else does not compile:
///
/// ```compile_fail
/// osp_image::orig_struct! {
///     pub struct Overlapping: 8 {
///         0x00 a: u32,
///         0x02 b: u32,
///     }
/// }
/// ```
/// ```compile_fail
/// osp_image::orig_struct! {
///     pub struct TooLong: 6 {
///         0x00 a: u32,
///         0x04 b: u32,
///     }
/// }
/// ```
#[macro_export]
macro_rules! orig_struct {
    ($(#[$meta:meta])* $vis:vis struct $name:ident : $size:literal {
        $($(#[$fmeta:meta])* $offset:literal $field:ident : $ty:ty),+ $(,)?
    }) => {
        $(#[$meta])*
        $vis struct $name { $($(#[$fmeta])* pub $field: $ty),+ }

        impl $crate::OrigLayout for $name {
            const SIZE: u32 = $size;
            const FIELDS: &'static [$crate::Field] = &[$($crate::Field {
                name: stringify!($field),
                offset: $offset,
                size: <$ty as $crate::OrigLayout>::SIZE,
            }),+];
            fn from_image(
                image: &$crate::Image,
                at: u32,
                link: &mut $crate::Link,
            ) -> Result<Self, $crate::LayoutError> {
                Ok(Self {
                    $($field: $crate::OrigLayout::from_image(image, at.wrapping_add($offset), link)?),+
                })
            }
            fn to_image(
                &self,
                image: &mut $crate::Image,
                at: u32,
                link: &$crate::Link,
            ) -> Result<(), $crate::LayoutError> {
                $($crate::OrigLayout::to_image(&self.$field, image, at.wrapping_add($offset), link)?;)+
                Ok(())
            }
        }
        const _: () = $crate::check_fields(
            <$name as $crate::OrigLayout>::FIELDS,
            <$name as $crate::OrigLayout>::SIZE,
        );
    };
}

/// Declares an enum stored as a plain number. Reading a number that is not
/// listed is an error, never a silent default.
///
/// ```
/// osp_image::orig_enum! {
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Kind: u8 { Wall = 1, Floor = 2 }
/// }
/// ```
#[macro_export]
macro_rules! orig_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident : $repr:ty {
        $($(#[$vmeta:meta])* $variant:ident = $value:literal),+ $(,)?
    }) => {
        $(#[$meta])*
        $vis enum $name { $($(#[$vmeta])* $variant = $value),+ }

        impl $crate::OrigLayout for $name {
            const SIZE: u32 = <$repr as $crate::OrigLayout>::SIZE;
            const FIELDS: &'static [$crate::Field] = &[];
            fn from_image(
                image: &$crate::Image,
                at: u32,
                link: &mut $crate::Link,
            ) -> Result<Self, $crate::LayoutError> {
                match <$repr as $crate::OrigLayout>::from_image(image, at, link)? {
                    $($value => Ok(Self::$variant),)+
                    other => Err($crate::LayoutError::BadValue {
                        at,
                        what: stringify!($name),
                        value: other as u32,
                    }),
                }
            }
            fn to_image(
                &self,
                image: &mut $crate::Image,
                at: u32,
                link: &$crate::Link,
            ) -> Result<(), $crate::LayoutError> {
                let value: $repr = match self { $(Self::$variant => $value),+ };
                $crate::OrigLayout::to_image(&value, image, at, link)
            }
        }
    };
}

#[doc(hidden)]
pub const fn check_fields(fields: &[Field], size: u32) {
    let (mut i, mut end) = (0, 0);
    while i < fields.len() {
        assert!(fields[i].offset >= end, "fields overlap or are out of order");
        end = fields[i].offset + fields[i].size;
        i += 1;
    }
    assert!(end <= size, "the last field ends beyond the struct");
}

/// The declared share of one type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub type_name: &'static str,
    pub size: u32,
    /// Bytes that no field covers.
    pub holes: Vec<Range<u32>>,
}

impl Coverage {
    pub fn of<T: OrigLayout>() -> Self {
        let mut holes = Vec::new();
        let mut end = 0;
        for f in T::FIELDS {
            if f.offset > end {
                holes.push(end..f.offset);
            }
            end = f.offset + f.size;
        }
        // A type without fields is a plain value and covers itself.
        if !T::FIELDS.is_empty() && end < T::SIZE {
            holes.push(end..T::SIZE);
        }
        Self { type_name: std::any::type_name::<T>(), size: T::SIZE, holes }
    }

    pub fn declared(&self) -> u32 {
        self.size - self.holes.iter().map(|h| h.end - h.start).sum::<u32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Image, LayoutError, Link, Region, RegionKind};

    orig_enum! {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Kind: u16 { Wall = 1, Floor = 0x200 }
    }
    orig_struct! {
        #[derive(Clone, Debug, PartialEq)]
        struct Part: 0x14 {
            0x02 kind: Kind,
            0x04 pos: [f32; 3],
        }
    }

    #[test]
    fn reads_and_writes_only_what_is_declared() {
        let mut image = Image::new();
        image
            .add_region(Region { base: 0x40, kind: RegionKind::Heap, name: String::new(), bytes: vec![0x55; 0x14] })
            .unwrap();
        image.write(0x42, 0x200u16.to_le_bytes()).unwrap();
        let mut link = Link::new();
        let mut part = Part::from_image(&image, 0x40, &mut link).unwrap();
        assert_eq!(part.kind, Kind::Floor);
        let before = image.clone();
        part.to_image(&mut image, 0x40, &link).unwrap();
        assert_eq!(image, before);
        part.kind = Kind::Wall;
        part.to_image(&mut image, 0x40, &link).unwrap();
        assert_eq!(image.read::<4>(0x40).unwrap(), [0x55, 0x55, 1, 0]);

        image.write(0x42, 3u16.to_le_bytes()).unwrap();
        let bad = Part::from_image(&image, 0x40, &mut link);
        assert_eq!(bad, Err(LayoutError::BadValue { at: 0x42, what: "Kind", value: 3 }));
    }

    #[test]
    fn holes_are_listed() {
        let c = Coverage::of::<Part>();
        assert_eq!(c.holes, [0..2, 0x10..0x14]);
        assert_eq!(c.declared(), 14);
        assert_eq!(Coverage::of::<u32>().declared(), 4);
    }
}
