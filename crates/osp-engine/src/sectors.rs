//! Sectors: boxes that divide a level. Every actor is in one, and only what is near the hero's is awake.

use crate::intersect::Aabb;
use crate::math::*;
use crate::scene::{End, SceneNode};
use crate::transform::Transform;
use crate::world::{Content, World};
use osp_image::{orig_struct, Field, Id, Image, LayoutError, Link, OrigLayout};

#[derive(Clone, Debug, PartialEq)]
pub struct Sector {
    /// Those that carry others come first.
    pub actors: Vec<Id<SceneNode>>,
    /// Where one can go from here, the most important first.
    pub neighbours: Vec<Id<SceneNode>>,
    /// What one sees from here, in the order in which it is drawn, and whether only when a script switches that on.
    pub in_sight: Vec<(Id<SceneNode>, bool)>,
    /// Whose actors are awake while the hero is here.
    pub awake: Vec<Id<SceneNode>>,
    /// Sounds for coming from a sector, or from anywhere, by their address.
    pub entry_sounds: Vec<(Option<Id<SceneNode>>, u32)>,
    /// Whether one hears from here what sounds in another sector. All that are not listed are heard.
    pub hears: Vec<(Id<SceneNode>, bool)>,
    /// What is farther away than this is not drawn in it; 0: everything is.
    pub ends_at: f32,
    pub bounds: Aabb,
    /// Lies over others and only counts where there is nothing else.
    pub is_virtual: bool,
    pub priority: i8,
    /// Low byte of the last step in which it was near the hero, when he left it behind.
    pub near_until: u8,
    /// For how many more pictures it shines white, without its textures: a flash of light. Only those in which it is drawn count.
    pub flash: u8,
}

const SECTOR: u32 = 4;
const NEAR_UNTIL: u32 = 0x7e;
const FLASH: u32 = 0x84;

/// Reads one of the original's lists: `at` holds the first element, each element's `next` leads to the following one.
fn walk<T>(
    image: &Image,
    link: &mut Link,
    at: u32,
    next: u32,
    read: impl Fn(&Image, u32, &mut Link) -> Result<T, LayoutError>,
) -> Result<Vec<T>, LayoutError> {
    let mut all = vec![];
    let mut element = u32::from_image(image, at, link)?;
    while element != 0 {
        all.push(read(image, element, link)?);
        element = u32::from_image(image, element + next, link)?;
    }
    Ok(all)
}

/// The original's list element of an actor, in its place part.
fn list_link(image: &Image, node: u32, link: &mut Link) -> Result<u32, LayoutError> {
    [4, 0x20, 4].iter().try_fold(node, |at, step| u32::from_image(image, at + step, link))
}

impl OrigLayout for Sector {
    const SIZE: u32 = 0x80;
    const FIELDS: &'static [Field] = &[];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        type Node = Option<Id<SceneNode>>;
        let node = |image: &Image, at: u32, link: &mut Link| -> Result<Id<SceneNode>, LayoutError> {
            let node = Node::from_image(image, at, link)?;
            node.ok_or(LayoutError::BadValue { at, what: "sector's list element", value: 0 })
        };
        const ON_DEMAND: u8 = 2;
        Ok(Self {
            ends_at: f32::from_image(image, at + 0x78, link)?,
            actors: walk(image, link, at, 4, node)?,
            neighbours: walk(image, link, at + 0x30, 4, node)?,
            in_sight: walk(image, link, at + 0x24, 8, |image, at, link| {
                Ok((node(image, at + 4, link)?, u8::from_image(image, at + 2, link)? == ON_DEMAND))
            })?,
            awake: walk(image, link, at + 0x3c, 4, node)?,
            entry_sounds: walk(image, link, at + 0x54, 8, |image, at, link| {
                Ok((Node::from_image(image, at, link)?, u32::from_image(image, at + 4, link)?))
            })?,
            hears: walk(image, link, at + 0x48, 8, |image, at, link| {
                Ok((node(image, at, link)?, u32::from_image(image, at + 4, link)? != 0))
            })?,
            bounds: Aabb { min: Vec3::from_image(image, at + 0x60, link)?, max: Vec3::from_image(image, at + 0x6c, link)? },
            is_virtual: u8::from_image(image, at + 0x7c, link)? != 0,
            priority: i8::from_image(image, at + 0x7f, link)?,
            near_until: u8::from_image(image, at + NEAR_UNTIL, link)?,
            flash: u8::from_image(image, at + FLASH, link)?,
        })
    }

    /// Only the list of actors ever changes, when it was near, and its flash.
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        self.near_until.to_image(image, at + NEAR_UNTIL, link)?;
        self.flash.to_image(image, at + FLASH, link)?;
        let mut links = vec![];
        for actor in &self.actors {
            links.push(list_link(image, link.addr(Some(*actor))?, &mut Link::new())?);
        }
        let get = |i: Option<usize>| i.and_then(|i| links.get(i)).copied().unwrap_or(0);
        [get(Some(0)), get(links.len().checked_sub(1)), links.len() as u32].to_image(image, at, link)?;
        for (i, element) in links.iter().enumerate() {
            [get(Some(i + 1)), get(i.checked_sub(1)), at].to_image(image, element + 4, link)?;
        }
        Ok(())
    }
}

orig_struct! {
    /// In which sector an actor is.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Whereabouts: 0x14 {
        0x00 sector: Option<Id<SceneNode>>,
        /// Where the actor was when its sector was looked up last.
        0x08 position: Vec3,
    }
}

/// Reads what a scene node of the sectors' kind stands for.
pub(crate) fn content(kind: u32, at: u32, link: &mut Link) -> Option<Id<Sector>> {
    if kind == SECTOR { link.id(at) } else { None }
}

pub(crate) fn content_to_image(id: Id<Sector>, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
    [SECTOR, link.addr(Some(id))?].to_image(image, at, link)
}

impl Sector {
    pub fn contains(&self, p: Vec3) -> bool {
        (0..3).all(|i| self.bounds.min[i] <= p[i] && p[i] <= self.bounds.max[i])
    }

    pub fn middle(&self) -> Vec3 {
        scale(add(self.bounds.min, self.bounds.max), 0.5)
    }
}

/// Actor `from` went from one sector to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    pub from: Option<Id<SceneNode>>,
    pub to: Id<SceneNode>,
}

impl World {
    pub fn sector(&self, node: Id<SceneNode>) -> &Sector {
        let Content::Sector(id) = self.nodes[node.index()].content else { panic!("{node:?} is no sector") };
        &self.sectors[id.index()]
    }

    pub(crate) fn sector_mut(&mut self, node: Id<SceneNode>) -> &mut Sector {
        let Content::Sector(id) = self.nodes[node.index()].content else { panic!("{node:?} is no sector") };
        &mut self.sectors[id.index()]
    }

    /// The best sector at a point among the children of `root`: high priority, then the nearest middle; virtual ones only
    /// if there is no other. Outside of all, the last of them.
    pub fn find_sector(&self, root: Id<SceneNode>, p: Vec3) -> Option<Id<SceneNode>> {
        let mut best = [(0i8, 3.402_822e38f32, None); 2];
        let mut last = None;
        let mut child = self.nodes[root.index()].first_child;
        while let Some(node) = child {
            last = child;
            child = self.nodes[node.index()].next;
            let sector = self.sector(node);
            if !sector.contains(p) {
                continue;
            }
            let middle = sector.middle();
            let distance = length_squared(std::array::from_fn(|i| middle[i] - p[i])).sqrt();
            let best = &mut best[usize::from(sector.is_virtual)];
            if best.0 < sector.priority || best.0 == sector.priority && distance < Wide::from(best.1) {
                *best = (sector.priority, distance as f32, Some(node));
            }
        }
        best[0].2.or(best[1].2).or(last)
    }

    /// The sector at a point for something that was in `sector`: mostly the same or a neighbour.
    pub fn follow_sector(&self, node: Id<SceneNode>, p: Vec3) -> Option<Id<SceneNode>> {
        let sector = self.sector(node);
        let fits = |n: &Id<SceneNode>| !self.sector(*n).is_virtual && self.sector(*n).contains(p);
        if !sector.contains(p) || sector.is_virtual {
            let neighbour = sector.neighbours.iter().copied().find(fits);
            return neighbour.or_else(|| self.find_sector(self.nodes[node.index()].parent?, p));
        }
        let better = sector.neighbours.iter().copied().take_while(|n| self.sector(*n).priority > sector.priority);
        better.into_iter().find(fits).or(Some(node))
    }

    /// Takes an actor out of its sector's list.
    pub fn leave_sector(&mut self, actor: Id<SceneNode>) {
        for sector in &mut self.sectors {
            sector.actors.retain(|a| *a != actor);
        }
    }

    pub fn enter_sector(&mut self, actor: Id<SceneNode>, sector: Id<SceneNode>) {
        self.leave_sector(actor);
        let is_first = self.standard(actor).carries != 0;
        let actors = &mut self.sector_mut(sector).actors;
        if is_first {
            actors.insert(0, actor);
        } else {
            actors.push(actor);
        }
    }

    fn whereabouts(&mut self, node: Id<SceneNode>) -> &mut Whereabouts {
        self.actor_mut(node).whereabouts.as_mut().expect("whereabouts")
    }

    /// Puts an actor into the sector at a point, unless it belongs to the part of the world that a saved game brings.
    pub fn place_in_sector(&mut self, node: Id<SceneNode>, p: Vec3) {
        if !self.may_change(node) {
            return;
        }
        let sector = self.find_sector(self.sector_root.expect("a root for sectors"), p);
        self.whereabouts(node).sector = sector;
        self.leave_sector(node);
        if let Some(sector) = sector {
            self.enter_sector(node, sector);
        }
    }

    /// Keeps an actor's sector up to date after it moved. An actor that leaves the sectors that are awake goes to sleep.
    pub fn follow_actor(&mut self, node: Id<SceneNode>) -> Option<Crossing> {
        /// The point that counts lies this much above the actor.
        const ABOVE: f32 = 0.2;
        const FROM_POOL: u8 = 0x10;
        const NEVER_SLEEPS: u8 = 0x40;
        const AWAKE: u8 = 0x04;
        let place = self.nodes[node.index()].to_world.expect("a transform");
        let Transform { position, rotation, .. } = self.transforms[place.index()];
        let up = scale(rotation[2], ABOVE);
        let from = self.whereabouts(node).sector;
        let to = self.follow_sector(from.expect("a sector"), add(position, up));
        let mut crossing = None;
        if let Some(to) = to.filter(|to| from != Some(*to)) {
            self.whereabouts(node).sector = Some(to);
            crossing = Some(Crossing { from, to });
            let never_sleeps = self.standard(node).flags & (FROM_POOL | NEVER_SLEEPS) != 0;
            let hero = self.hero_sector.expect("the hero's sector");
            if !never_sleeps && to != hero && !self.sector(hero).awake.contains(&to) {
                let end = if self.standard(node).carries != 0 { End::First } else { End::Last };
                self.hang_under(node, self.asleep.expect("a root for sleeping things"), end);
                self.actor_mut(node).standard.as_mut().expect("a standard part").flags &= !AWAKE;
            }
            self.enter_sector(node, to);
        }
        crossing
    }

    /// Notes where an actor is, after [`Self::follow_actor`] and after what the crossing led to: whoever wakes by it still
    /// finds the place before.
    pub fn note_place(&mut self, node: Id<SceneNode>) {
        let place = self.nodes[node.index()].to_world.expect("a transform");
        self.whereabouts(node).position = self.transforms[place.index()].position;
    }

    /// The sounds for the way from one sector to another.
    pub fn crossing_sounds(&self, crossing: Crossing) -> impl Iterator<Item = u32> + '_ {
        let sounds = self.sector(crossing.to).entry_sounds.iter();
        sounds.filter(move |(from, _)| from.is_none() || *from == crossing.from).map(|(_, sound)| *sound)
    }
}
