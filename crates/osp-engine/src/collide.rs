//! Collision geometry: triangles, spheres, boxes and cones over shared points, with an octree for the large ones.

use crate::intersect::{distance_squared_mixed, Aabb, Segment, Sphere, Triangle};
use crate::math::{mul, Vec3, Wide};
use crate::transform::Transform;
use osp_image::{Field, Id, Image, LayoutError, Link, OrigLayout};
use std::collections::HashSet;

/// What a surface is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Friction and bounce.
    pub grip: Option<[f32; 2]>,
    /// What steps on it sound like.
    pub sound: u32,
    /// Collision flags.
    pub flags: Option<u16>,
}

impl OrigLayout for Material {
    const SIZE: u32 = 0x10;
    const FIELDS: &'static [Field] =
        &[Field { name: "grip", offset: 4, size: 4 }, Field { name: "sound", offset: 8, size: 4 }, Field { name: "flags", offset: 0xc, size: 4 }];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [mechanics, sound, collision] = <[u32; 3]>::from_image(image, at + 4, link)?;
        Ok(Self {
            grip: (mechanics != 0).then(|| OrigLayout::from_image(image, mechanics, link)).transpose()?,
            sound,
            flags: (!matches!(collision, 0 | u32::MAX)).then(|| u16::from_image(image, collision + 2, link)).transpose()?,
        })
    }

    /// Materials never change.
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub material: Option<Id<Material>>,
    /// Collision flags, if the material has any.
    pub flags: Option<u16>,
    /// The material says how rough and bouncy it is.
    pub has_mechanics: bool,
    /// Friction and bounce, if so.
    pub grip: [f32; 2],
}

/// Surfaces with one of these flags do not block a line of sight.
const SEE_THROUGH: u16 = 0xc000;

impl Surface {
    /// Without a material.
    pub const NONE: Self = Self { material: None, flags: None, has_mechanics: false, grip: [0.0; 2] };

    /// Whether a flag is set; no when there are no flags.
    pub fn has(&self, flag: u16) -> bool {
        self.flags.is_some_and(|f| f & flag != 0)
    }

    pub fn is_see_through(&self) -> bool {
        self.flags.is_some_and(|f| f & SEE_THROUGH != 0)
    }
}

/// In memory a pointer to the material.
impl OrigLayout for Surface {
    const SIZE: u32 = 4;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let at = u32::from_image(image, at, link)?;
        if at == 0 {
            return Ok(Self::NONE);
        }
        let Material { grip, flags, .. } = Material::from_image(image, at, link)?;
        Ok(Self { material: link.id(at), flags, has_mechanics: grip.is_some(), grip: grip.unwrap_or_default() })
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        self.material.to_image(image, at, link)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Triangles { surface: Surface, faces: Vec<([u16; 3], Vec3)> },
    Spheres(Vec<Ball>),
    Boxes(Vec<Block>),
    Cones(Vec<Cone>),
    /// Kinds that take no part in collisions.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ball {
    pub center: u16,
    pub radius: f32,
    pub surface: Surface,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub min: u16,
    pub max: u16,
    pub surface: Surface,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    pub tip: u16,
    pub base: u16,
    pub radius: f32,
}

/// A primitive: number of the part, number within the part.
pub type Item = (u16, u16);

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub bounds: Aabb,
    /// Eight cells, or the primitives of a last cell.
    pub children: Vec<Cell>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub points: Vec<Vec3>,
    pub parts: Vec<Part>,
    pub octree: Option<Box<Cell>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub point: Vec3,
    pub distance: f32,
    pub item: Item,
}

/// The original has room for this many octree cells on one line and forgets the farther ones.
const MOST_CELLS: usize = 100;

impl Cell {
    /// Last cells with primitives that a line touches, nearest entry first.
    pub fn along(&self, line: &Segment) -> Vec<(f32, &Cell)> {
        let mut found = Vec::new();
        self.collect_along(line, &mut found);
        found
    }

    fn collect_along<'a>(&'a self, line: &Segment, found: &mut Vec<(f32, &'a Cell)>) {
        let Some(t) = self.bounds.entry(line) else { return };
        if !self.children.is_empty() {
            self.children.iter().for_each(|c| c.collect_along(line, found));
        } else if !self.items.is_empty() {
            // After those that are equally near.
            let at = found.partition_point(|(other, _)| *other <= t);
            found.insert(at, (t, self));
            found.truncate(MOST_CELLS);
        }
    }

    /// Last cells with primitives that a box touches.
    pub fn touching(&self, area: &Aabb) -> Vec<&Cell> {
        let mut found = Vec::new();
        self.collect_touching(area, &mut found);
        found.truncate(MOST_CELLS);
        found
    }

    fn collect_touching<'a>(&'a self, area: &Aabb, found: &mut Vec<&'a Cell>) {
        if !area.touches(&self.bounds) {
            return;
        }
        if !self.children.is_empty() {
            self.children.iter().for_each(|c| c.collect_touching(area, found));
        } else if !self.items.is_empty() {
            found.push(self);
        }
    }
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    let d: [Wide; 3] = std::array::from_fn(|i| Wide::from(a[i]) - Wide::from(b[i]));
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() as f32
}

/// Puts a contact into a list that keeps the `most` nearest, nearest first.
pub fn keep_nearest(list: &mut Vec<Contact>, most: usize, from: Vec3, point: Vec3, item: Item) {
    // Compared before it is rounded; that decides between contacts that are almost equally far.
    let distance = distance_squared_mixed(point, from).sqrt();
    let at = list.partition_point(|c| Wide::from(c.distance) <= distance);
    list.insert(at, Contact { point, distance: distance as f32, item });
    list.truncate(most);
}

impl Mesh {
    fn point(&self, i: u16) -> Vec3 {
        self.points[usize::from(i)]
    }

    pub(crate) fn triangle(&self, (corners, normal): &([u16; 3], Vec3)) -> Triangle {
        let corners = corners.map(|c| self.point(c));
        let to_plane = mul(normal[0], corners[0][0]) + mul(normal[1], corners[0][1]) + mul(normal[2], corners[0][2]);
        Triangle { corners, normal: *normal, distance: -(to_plane as f32) }
    }

    pub(crate) fn sphere(&self, b: &Ball) -> Sphere {
        Sphere { center: self.point(b.center), radius: b.radius }
    }

    fn bounds(&self, b: &Block) -> Aabb {
        Aabb { min: self.point(b.min), max: self.point(b.max) }
    }

    fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.parts.iter().enumerate().flat_map(|(p, part)| {
            let count = match part {
                Part::Triangles { faces, .. } => faces.len(),
                Part::Spheres(s) => s.len(),
                Part::Boxes(b) => b.len(),
                Part::Cones(_) | Part::Other => 0,
            };
            (0..count).map(move |i| (p as u16, i as u16))
        })
    }

    /// The primitives a line may touch, each once.
    fn items_along(&self, line: &Segment) -> Vec<Item> {
        match &self.octree {
            None => self.items().collect(),
            Some(root) => {
                let mut seen = HashSet::new();
                let cells = root.along(line);
                cells.iter().flat_map(|(_, c)| &c.items).copied().filter(|i| seen.insert(*i)).collect()
            }
        }
    }

    /// The `most` nearest points where a line enters the mesh. `end` is the line's end as the caller has it. With a
    /// `mask`, triangles count only if their surface has one of its flags.
    pub fn contacts(&self, line: &Segment, end: Vec3, most: usize, mask: u16) -> Vec<Contact> {
        let mut contacts = Vec::new();
        for item in self.items_along(line) {
            let i = usize::from(item.1);
            let point = match &self.parts[usize::from(item.0)] {
                Part::Triangles { surface, faces } if mask == 0 || surface.flags.is_some_and(|f| f & mask != 0) => {
                    self.triangle(&faces[i]).crossing(line).map(|h| h.point)
                }
                Part::Spheres(s) => self.sphere(&s[i]).entry(line).map(|(h, _)| h.point),
                Part::Boxes(b) => self.bounds(&b[i]).entry_face(line, end).map(|(h, _)| h.point),
                _ => None,
            };
            if let Some(point) = point {
                keep_nearest(&mut contacts, most, line.start, point, item);
            }
        }
        contacts
    }

    /// The three nearest contacts of a line in the mesh's own space, moved into the world. `line` stays as it is.
    pub fn contacts_in_world(&self, line: &Segment, at: &Transform, mask: u16) -> Vec<Contact> {
        let from = at.point(line.start);
        let mut contacts = self.contacts(line, line.end(), 3, mask);
        for c in &mut contacts {
            c.point = at.point(c.point);
            c.distance = distance(c.point, from);
        }
        contacts
    }

    /// What is straight up from a contact. `point` gives it in the mesh's own space.
    pub fn normal_at(&self, (part, i): Item, point: impl FnOnce() -> Vec3) -> Vec3 {
        match &self.parts[usize::from(part)] {
            Part::Triangles { faces, .. } => faces[usize::from(i)].1,
            Part::Spheres(balls) => {
                let (point, center) = (point(), self.point(balls[usize::from(i)].center));
                std::array::from_fn(|axis| point[axis] - center[axis])
            }
            _ => [0.0, 0.0, 1.0],
        }
    }

    /// Whether anything that can be seen lies on a line.
    pub fn blocks(&self, line: &Segment) -> bool {
        self.items_along(line).into_iter().any(|(p, i)| {
            let i = usize::from(i);
            match &self.parts[usize::from(p)] {
                Part::Triangles { surface, faces } => {
                    !surface.is_see_through() && self.triangle(&faces[i]).is_crossed(line)
                }
                Part::Spheres(s) => !s[i].surface.is_see_through() && self.sphere(&s[i]).touches_segment(line),
                Part::Boxes(b) => !b[i].surface.is_see_through() && self.bounds(&b[i]).entry(line).is_some(),
                Part::Cones(_) | Part::Other => false,
            }
        })
    }

    /// Whether a point lies inside. For triangles: whether a line one unit up crosses an odd number of them.
    pub fn contains(&self, p: Vec3) -> bool {
        let up = Segment { start: p, dir: [0.0, 0.0, 1.0] };
        self.parts.iter().any(|part| match part {
            Part::Triangles { faces, .. } => {
                faces.iter().filter(|f| self.triangle(f).crossing(&up).is_some()).count() % 2 == 1
            }
            Part::Spheres(s) => s.iter().any(|b| self.sphere(b).contains(p)),
            Part::Boxes(b) => b.iter().any(|b| self.bounds(b).contains(p)),
            Part::Cones(c) => {
                c.iter().any(|c| crate::intersect::in_cone(p, self.point(c.tip), self.point(c.base), c.radius))
            }
            Part::Other => false,
        })
    }

    /// The first sphere or box of this mesh that touches one of the other, as the surfaces of the two.
    pub fn touches(&self, at: &Transform, other: &Self, other_at: &Transform) -> Option<(Surface, Surface)> {
        let (scale, other_scale) = (at.largest_scale() as f32, other_at.largest_scale() as f32);
        let into_other = other_at.inverse().then_after(at);
        let from_other = into_other.inverse();
        let scaled = |radius: f32, by: f32, over: f32| (mul(by, radius) / Wide::from(over)) as f32;
        let two = |mine: &Volume, theirs: &Volume| match (mine, theirs) {
            (Volume::Ball(a), Volume::Ball(b)) => {
                let a = Sphere { center: at.point(self.point(a.center)), radius: scale * a.radius };
                let b = Sphere { center: other_at.point(other.point(b.center)), radius: other_scale * b.radius };
                a.touches(&b)
            }
            (Volume::Ball(a), Volume::Block(b)) => {
                let center = into_other.point(self.point(a.center));
                other.bounds(b).overlaps_sphere(&Sphere { center, radius: scaled(a.radius, scale, other_scale) })
            }
            (Volume::Block(a), Volume::Ball(b)) => {
                let center = from_other.point(other.point(b.center));
                self.bounds(a).overlaps_sphere(&Sphere { center, radius: scaled(b.radius, other_scale, scale) })
            }
            (Volume::Block(a), Volume::Block(b)) => {
                let (a, b) = (self.bounds(a), other.bounds(b));
                edge_enters(&b, &from_other, &a) || edge_enters(&a, &into_other, &b)
            }
        };
        self.volumes().find_map(|a| {
            other.volumes().find(|b| two(&a, b)).map(|b| (a.surface(), b.surface()))
        })
    }

    fn volumes(&self) -> impl Iterator<Item = Volume> + '_ {
        self.parts.iter().flat_map(|part| -> Box<dyn Iterator<Item = Volume>> {
            match part {
                Part::Spheres(s) => Box::new(s.iter().copied().map(Volume::Ball)),
                Part::Boxes(b) => Box::new(b.iter().copied().map(Volume::Block)),
                _ => Box::new(std::iter::empty()),
            }
        })
    }
}

enum Volume {
    Ball(Ball),
    Block(Block),
}

impl Volume {
    fn surface(&self) -> Surface {
        match self {
            Self::Ball(b) => b.surface,
            Self::Block(b) => b.surface,
        }
    }
}

/// Whether an edge of `moved`, seen through `to`, touches `fixed`.
fn edge_enters(moved: &Aabb, to: &Transform, fixed: &Aabb) -> bool {
    // Pairs of numbers in the order of `Aabb::corners`: along x, y, z.
    const EDGES: [(usize, usize); 12] = [
        (0, 4), (1, 5), (2, 6), (3, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 1), (2, 3), (4, 5), (6, 7),
    ];
    let corners = moved.corners().map(|c| to.point(c));
    EDGES.iter().any(|&(a, b)| {
        let dir = std::array::from_fn(|i| corners[b][i] - corners[a][i]);
        fixed.entry(&Segment { start: corners[a], dir }).is_some()
    })
}

impl Mesh {
    /// Reads a mesh of the original.
    pub fn read(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let word = |at: u32| -> Result<u32, LayoutError> { Ok(u32::from_le_bytes(image.read(at)?)) };
        let short = |at: u32| -> Result<u16, LayoutError> { Ok(u16::from_le_bytes(image.read(at)?)) };
        let count = |at: u32| -> Result<u32, LayoutError> { Ok(u32::try_from(short(at)? as i16).unwrap_or(0)) };
        let real = |at: u32| -> Result<f32, LayoutError> { Ok(f32::from_bits(word(at)?)) };
        let vector = |at: u32| -> Result<Vec3, LayoutError> { Ok([real(at)?, real(at + 4)?, real(at + 8)?]) };
        let surface = |at: u32, link: &mut Link| Surface::from_image(image, at, link);

        let points = word(at)?;
        let points = (0..count(at + 0x2c)?).map(|i| vector(points + 12 * i)).collect::<Result<_, _>>()?;
        let (kinds, places) = (word(at + 0x10)?, word(at + 0x14)?);
        let mut parts = Vec::new();
        for i in 0..count(at + 0x2e)? {
            let part = word(places + 4 * i)?;
            let kind = short(kinds + 2 * i)?;
            if !matches!(kind, 1 | 7 | 8 | 9) {
                parts.push(Part::Other);
                continue;
            }
            let (list, n) = (word(part)?, count(part + 4)?);
            parts.push(match kind {
                1 => {
                    let (corners, normals) = (word(part + 8)?, word(part + 0x10)?);
                    let face = |i: u32| -> Result<_, LayoutError> {
                        let at = corners + 6 * i;
                        Ok(([short(at)?, short(at + 2)?, short(at + 4)?], vector(normals + 12 * i)?))
                    };
                    Part::Triangles { surface: surface(part, link)?, faces: (0..n).map(face).collect::<Result<_, _>>()? }
                }
                7 => {
                    let mut ball = |at: u32| -> Result<Ball, LayoutError> {
                        Ok(Ball { center: short(at + 8)?, radius: real(at)?, surface: surface(at + 4, link)? })
                    };
                    Part::Spheres((0..n).map(|i| ball(list + 12 * i)).collect::<Result<_, _>>()?)
                }
                8 => {
                    let mut block = |at: u32| -> Result<Block, LayoutError> {
                        Ok(Block { min: short(at)?, max: short(at + 2)?, surface: surface(at + 4, link)? })
                    };
                    Part::Boxes((0..n).map(|i| block(list + 8 * i)).collect::<Result<_, _>>()?)
                }
                _ => {
                    let cone = |at: u32| -> Result<Cone, LayoutError> {
                        Ok(Cone { tip: short(at)?, base: short(at + 2)?, radius: real(at + 4)? })
                    };
                    Part::Cones((0..n).map(|i| cone(list + 12 * i)).collect::<Result<_, _>>()?)
                }
            });
        }
        let octree = match word(at + 0x18)? {
            0 => None,
            tree => Some(Box::new(Cell::read(image, word(tree)?)?)),
        };
        Ok(Self { points, parts, octree })
    }
}

impl Cell {
    fn read(image: &Image, at: u32) -> Result<Self, LayoutError> {
        let word = |at: u32| -> Result<u32, LayoutError> { Ok(u32::from_le_bytes(image.read(at)?)) };
        let vector = |at: u32| -> Result<Vec3, LayoutError> {
            Ok([f32::from_bits(word(at)?), f32::from_bits(word(at + 4)?), f32::from_bits(word(at + 8)?)])
        };
        let bounds = Aabb { min: vector(at)?, max: vector(at + 12)? };
        let (below, list) = (word(at + 0x18)?, word(at + 0x1c)?);
        let children = match below {
            0 => vec![],
            _ => (0..8).map(|i| Self::read(image, word(below + 4 * i)?)).collect::<Result<_, _>>()?,
        };
        let mut items = Vec::new();
        if list != 0 {
            let count = u16::from_le_bytes(image.read(list)?);
            let mut at = list + 2;
            // Numbers below 128 take one byte, others two, high byte first.
            let mut number = || -> Result<u16, LayoutError> {
                let [high] = image.read(at)?;
                at += 1;
                if high < 0x80 {
                    return Ok(high.into());
                }
                let [low] = image.read(at)?;
                at += 1;
                Ok(u16::from_be_bytes([high & 0x7f, low]))
            };
            for _ in 0..count {
                items.push((number()?, number()?));
            }
        }
        Ok(Self { bounds, children, items })
    }
}
