use crate::{Image, ImageError};
use std::any::TypeId;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// Index into the arena of `T`. Replaces an original pointer to a `T`.
pub struct Id<T> {
    index: u32,
    of: PhantomData<fn() -> T>,
}

impl<T> Id<T> {
    pub const fn new(index: u32) -> Self {
        Self { index, of: PhantomData }
    }
    pub const fn index(self) -> usize {
        self.index as usize
    }
}

// Written by hand: a derive would demand the same trait of `T`.
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}
impl<T> Eq for Id<T> {}
impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.index.hash(h)
    }
}
impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.index)
    }
}

/// One declared member, for coverage reports and readable differences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub offset: u32,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutError {
    Image(ImageError),
    /// A stored value the native type cannot hold (an unknown enum number).
    BadValue { at: u32, what: &'static str, value: u32 },
    /// An id that has no original address yet; see [`Link::bind`].
    NoAddress { type_name: &'static str, index: u32 },
    /// Address or id already bound to something else.
    Rebound { type_name: &'static str, at: u32 },
    /// An object that something points to cannot be read there.
    Object { type_name: &'static str, at: u32, why: Box<LayoutError> },
}

impl From<ImageError> for LayoutError {
    fn from(e: ImageError) -> Self {
        Self::Image(e)
    }
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(e) => e.fmt(f),
            Self::BadValue { at, what, value } => write!(f, "{value:#x} at {at:#010x} is no {what}"),
            Self::NoAddress { type_name, index } => write!(f, "{type_name} #{index} has no address"),
            Self::Rebound { type_name, at } => write!(f, "{type_name} at {at:#010x} is bound twice"),
            Self::Object { type_name, at, why } => write!(f, "{type_name} at {at:#010x}: {why}"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// A native type that knows how the original laid it out in memory.
///
/// `from_image` and `to_image` touch only the declared fields: bytes the type
/// does not declare keep their value, and the coverage report lists them.
pub trait OrigLayout: Sized + 'static {
    /// `sizeof` in the original, padding included.
    const SIZE: u32;
    /// Declared fields in offset order. Nested structs appear as one field.
    const FIELDS: &'static [Field];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError>;
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError>;
}

/// An object some pointer refers to and that nobody has read yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub type_id: TypeId,
    pub type_name: &'static str,
    pub at: u32,
    pub index: u32,
}

/// Both directions between original addresses and typed ids, for one level.
///
/// The key is (type, address): a struct and its first member share an address
/// and still get separate ids. Indices count up from 0 per type in the order
/// of first sight, so they are the positions in that type's arena.
#[derive(Clone, Default)]
pub struct Link {
    to_index: HashMap<(TypeId, u32), u32>,
    to_addr: HashMap<TypeId, Vec<Option<u32>>>,
    /// First seen, first read: keeps arena positions equal to indices.
    pending: VecDeque<Pending>,
}

impl Link {
    pub fn new() -> Self {
        Self::default()
    }

    /// The id for a stored pointer; null gives `None`. The first sight of an
    /// address reserves the next index and queues the object for reading.
    pub fn id<T: 'static>(&mut self, at: u32) -> Option<Id<T>> {
        if at == 0 {
            return None;
        }
        let type_id = TypeId::of::<T>();
        if let Some(&index) = self.to_index.get(&(type_id, at)) {
            return Some(Id::new(index));
        }
        let addresses = self.to_addr.entry(type_id).or_default();
        let index = addresses.len() as u32;
        addresses.push(Some(at));
        self.to_index.insert((type_id, at), index);
        self.pending.push_back(Pending { type_id, type_name: std::any::type_name::<T>(), at, index });
        Some(Id::new(index))
    }

    /// The pointer to store for an id.
    pub fn addr<T: 'static>(&self, id: Option<Id<T>>) -> Result<u32, LayoutError> {
        let Some(id) = id else { return Ok(0) };
        self.to_addr
            .get(&TypeId::of::<T>())
            .and_then(|a| a.get(id.index()).copied().flatten())
            .ok_or(LayoutError::NoAddress {
                type_name: std::any::type_name::<T>(),
                index: id.index,
            })
    }

    /// Gives an object that native code created the address the original's
    /// allocator returned at the same point.
    pub fn bind<T: 'static>(&mut self, id: Id<T>, at: u32) -> Result<(), LayoutError> {
        let type_id = TypeId::of::<T>();
        let rebound = LayoutError::Rebound { type_name: std::any::type_name::<T>(), at };
        if at == 0 || self.to_index.contains_key(&(type_id, at)) {
            return Err(rebound);
        }
        let addresses = self.to_addr.entry(type_id).or_default();
        if addresses.len() <= id.index() {
            addresses.resize(id.index() + 1, None);
        }
        if addresses[id.index()].is_some() {
            return Err(rebound);
        }
        addresses[id.index()] = Some(at);
        self.to_index.insert((type_id, at), id.index);
        Ok(())
    }

    /// The next object to read, in order of first sight; the loader loops
    /// until this is empty.
    pub fn next_pending(&mut self) -> Option<Pending> {
        self.pending.pop_front()
    }
}

macro_rules! plain {
    ($($t:ty),*) => {$(
        impl OrigLayout for $t {
            const SIZE: u32 = std::mem::size_of::<$t>() as u32;
            const FIELDS: &'static [Field] = &[];
            fn from_image(image: &Image, at: u32, _: &mut Link) -> Result<Self, LayoutError> {
                Ok(<$t>::from_le_bytes(image.read(at)?))
            }
            fn to_image(&self, image: &mut Image, at: u32, _: &Link) -> Result<(), LayoutError> {
                Ok(image.write(at, self.to_le_bytes())?)
            }
        }
    )*};
}
plain!(u8, i8, u16, i16, u32, i32, f32, f64);

/// A byte that is 1 or 0.
impl OrigLayout for bool {
    const SIZE: u32 = 1;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        Ok(u8::from_image(image, at, link)? != 0)
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        u8::from(*self).to_image(image, at, link)
    }
}

/// A pointer that is never null.
impl<T: 'static> OrigLayout for Id<T> {
    const SIZE: u32 = 4;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        Option::from_image(image, at, link)?.ok_or(LayoutError::BadValue { at, what: std::any::type_name::<T>(), value: 0 })
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        Some(*self).to_image(image, at, link)
    }
}

impl<T: OrigLayout, const N: usize> OrigLayout for [T; N] {
    const SIZE: u32 = T::SIZE * N as u32;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let mut items = Vec::with_capacity(N);
        for i in 0..N as u32 {
            items.push(T::from_image(image, at.wrapping_add(i * T::SIZE), link)?);
        }
        Ok(items.try_into().unwrap_or_else(|_| unreachable!("N items were read")))
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        for (i, item) in self.iter().enumerate() {
            item.to_image(image, at.wrapping_add(i as u32 * T::SIZE), link)?;
        }
        Ok(())
    }
}

impl<T: 'static> OrigLayout for Option<Id<T>> {
    const SIZE: u32 = 4;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        Ok(link.id(u32::from_le_bytes(image.read(at)?)))
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        Ok(image.write(at, link.addr(*self)?.to_le_bytes())?)
    }
}

/// Something only its owner points to. The native value is part of the owner; its original address stays where the
/// pointer in the image says, so a new object cannot be written this way.
impl<T: OrigLayout> OrigLayout for Box<T> {
    const SIZE: u32 = 4;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let to = u32::from_le_bytes(image.read(at)?);
        Ok(Box::new(T::from_image(image, to, link)?))
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        let to = u32::from_le_bytes(image.read(at)?);
        (**self).to_image(image, to, link)
    }
}

impl<T: OrigLayout> OrigLayout for Option<Box<T>> {
    const SIZE: u32 = 4;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let there = image.read(at)? != [0; 4];
        there.then(|| Box::from_image(image, at, link)).transpose()
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        match self {
            Some(owned) => owned.to_image(image, at, link),
            None => Ok(image.write(at, [0; 4])?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Region, RegionKind};

    #[derive(Debug, PartialEq)]
    struct Node {
        next: Option<Id<Node>>,
        weight: f32,
    }

    impl OrigLayout for Node {
        const SIZE: u32 = 12;
        const FIELDS: &'static [Field] = &[
            Field { name: "next", offset: 0, size: 4 },
            Field { name: "weight", offset: 8, size: 4 },
        ];
        fn from_image(m: &Image, at: u32, l: &mut Link) -> Result<Self, LayoutError> {
            Ok(Self { next: OrigLayout::from_image(m, at, l)?, weight: f32::from_image(m, at + 8, l)? })
        }
        fn to_image(&self, m: &mut Image, at: u32, l: &Link) -> Result<(), LayoutError> {
            self.next.to_image(m, at, l)?;
            self.weight.to_image(m, at + 8, l)
        }
    }

    fn ring() -> Image {
        let mut m = Image::new();
        m.add_region(Region { base: 0x100, kind: RegionKind::Heap, name: String::new(), bytes: vec![0xaa; 24] })
            .unwrap();
        m.write(0x100, 0x10cu32.to_le_bytes()).unwrap();
        m.write(0x108, 1.5f32.to_le_bytes()).unwrap();
        m.write(0x10c, 0x100u32.to_le_bytes()).unwrap();
        m.write(0x114, 2.5f32.to_le_bytes()).unwrap();
        m
    }

    #[test]
    fn a_cycle_is_walked_once_and_written_back_unchanged() {
        let image = ring();
        let mut link = Link::new();
        link.id::<Node>(0x100);
        let mut arena = Vec::new();
        while let Some(p) = link.next_pending() {
            assert_eq!(p.index as usize, arena.len());
            arena.push(Node::from_image(&image, p.at, &mut link).unwrap());
        }
        assert_eq!(arena.len(), 2);
        assert_eq!(arena[1].next, Some(Id::new(0)));

        let mut back = image.clone();
        back.write(0x108, [0; 4]).unwrap();
        for (i, node) in arena.iter().enumerate() {
            let at = link.addr(Some(Id::<Node>::new(i as u32))).unwrap();
            node.to_image(&mut back, at, &link).unwrap();
        }
        assert_eq!(back, image, "undeclared bytes at +4 must survive too");
    }

    #[test]
    fn an_owned_object_is_read_and_written_through_its_pointer() {
        let mut image = ring();
        let mut link = Link::new();
        let mut owned = Option::<Box<[f32; 3]>>::from_image(&image, 0x100, &mut link).unwrap().unwrap();
        assert_eq!(owned[2], 2.5);
        owned[2] = 3.5;
        Some(owned).to_image(&mut image, 0x100, &link).unwrap();
        assert_eq!(image.read(0x114).unwrap(), 3.5f32.to_le_bytes());
        assert_eq!(image.read(0x100).unwrap(), 0x10cu32.to_le_bytes());
        None::<Box<f32>>.to_image(&mut image, 0x100, &link).unwrap();
        assert_eq!(Option::<Box<f32>>::from_image(&image, 0x100, &mut link), Ok(None));
    }

    #[test]
    fn objects_are_read_in_order_of_first_sight() {
        let mut link = Link::new();
        for at in [0x30, 0x10, 0x20, 0x10] {
            link.id::<u32>(at);
        }
        let order: Vec<_> = std::iter::from_fn(|| link.next_pending()).map(|p| (p.index, p.at)).collect();
        assert_eq!(order, [(0, 0x30), (1, 0x10), (2, 0x20)]);
    }

    #[test]
    fn new_objects_need_an_address_before_they_are_written() {
        let mut link = Link::new();
        let id = Id::<Node>::new(0);
        assert!(matches!(link.addr(Some(id)), Err(LayoutError::NoAddress { .. })));
        link.bind(id, 0x500).unwrap();
        assert_eq!(link.addr(Some(id)), Ok(0x500));
        assert_eq!(link.id::<Node>(0x500), Some(id));
        assert!(link.bind(Id::<Node>::new(1), 0x500).is_err());
        assert_eq!(link.id::<u32>(0x500), Some(Id::new(0)), "ids are per type");
    }
}
