//! Networks of waypoints, and the routes that actors follow through them.

use crate::math::Vec3;
use crate::scene::SceneNode;
use crate::world::World;
use osp_image::{orig_struct, Field, Id, Image, LayoutError, Link, OrigLayout};

orig_struct! {
    /// A place in the level that scripts and routes know.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Point: 0x14 {
        0x00 position: Vec3,
        0x0c radius: f32,
        /// It moves with this one.
        0x10 parent: Option<Id<SceneNode>>,
    }
}

/// A place, or none.
pub type Waypoint = Option<Id<Point>>;

impl World {
    /// Where a waypoint is in the world.
    pub fn position_of(&self, point: Id<Point>) -> Vec3 {
        let Point { position, parent, .. } = self.points[point.index()];
        let parent = parent.and_then(|p| self.nodes[p.index()].to_world);
        parent.map_or(position, |p| self.transforms[p.index()].point(position))
    }
}

/// Something a script can change and the level's start restores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changing<T> {
    pub now: T,
    pub initial: T,
}

impl<T: Copy> Changing<T> {
    fn new(value: T) -> Self {
        Self { now: value, initial: value }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub waypoint: Waypoint,
    /// Of what sort of way it is part.
    pub kind: Changing<u32>,
    pub arcs: Vec<Arc>,
}

/// The way to another node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arc {
    /// Its number in the network.
    pub to: usize,
    /// What an actor must be able to do for it, one bit each; one of them is enough.
    pub abilities: Changing<u32>,
    pub length: Changing<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub nodes: Vec<Node>,
}

/// How a script changes the abilities of an arc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Add,
    Replace,
    Remove,
    Clear,
}

impl Change {
    pub fn from_number(n: u32) -> Option<Self> {
        match n {
            0 | 2 => Some(Self::Add),
            1 | 3 => Some(Self::Replace),
            4 => Some(Self::Remove),
            5 => Some(Self::Clear),
            _ => None,
        }
    }
}

impl Network {
    fn number_of(&self, waypoint: Waypoint) -> Option<usize> {
        self.nodes.iter().position(|n| n.waypoint == waypoint)
    }

    /// The arc from one waypoint to another.
    pub fn arc(&self, from: Waypoint, to: Waypoint) -> Option<&Arc> {
        self.arc_between(self.number_of(from)?, self.number_of(to)?)
    }

    pub fn arc_mut(&mut self, from: Waypoint, to: Waypoint) -> Option<&mut Arc> {
        let (from, to) = (self.number_of(from)?, self.number_of(to)?);
        self.nodes[from].arcs.iter_mut().find(|a| a.to == to)
    }

    fn arc_between(&self, from: usize, to: usize) -> Option<&Arc> {
        self.nodes[from].arcs.iter().find(|a| a.to == to)
    }

    pub fn add_node(&mut self, waypoint: Waypoint, kind: u32) {
        self.nodes.push(Node { waypoint, kind: Changing::new(kind), arcs: vec![] });
    }

    /// Adds an arc or replaces the one there is. False if one of the waypoints is missing.
    pub fn connect(&mut self, from: Waypoint, to: Waypoint, length: i32, abilities: u32) -> bool {
        let (Some(from), Some(to)) = (self.number_of(from), self.number_of(to)) else { return false };
        let new = Arc { to, abilities: Changing::new(abilities), length: Changing::new(length) };
        let arcs = &mut self.nodes[from].arcs;
        match arcs.iter_mut().find(|a| a.to == to) {
            Some(arc) => *arc = new,
            None => arcs.push(new),
        }
        true
    }

    /// Undoes what scripts changed.
    pub fn restore(&mut self) {
        for node in &mut self.nodes {
            node.kind.now = node.kind.initial;
            for arc in &mut node.arcs {
                arc.abilities.now = arc.abilities.initial;
                arc.length.now = arc.length.initial;
            }
        }
    }

    /// The shortest route for somebody with these abilities, as a network of its own that begins with the target.
    pub fn shortest_route(&self, from: Waypoint, to: Waypoint, abilities: u32) -> Option<Self> {
        #[derive(Clone, Copy)]
        struct Reached {
            node: usize,
            length: i32,
            /// Number of the one before in `done`.
            before: Option<usize>,
        }
        let mut open = vec![Reached { node: self.number_of(from)?, length: 0, before: None }];
        let mut done: Vec<Reached> = vec![];
        let end = loop {
            let nearest = (0..open.len()).min_by_key(|i| open[*i].length)?;
            let here = open.remove(nearest);
            let number = done.len();
            done.push(here);
            if self.nodes[here.node].waypoint == to {
                break number;
            }
            for arc in self.nodes[here.node].arcs.iter().filter(|a| a.abilities.now & abilities != 0) {
                if done.iter().any(|d| d.node == arc.to) {
                    continue;
                }
                let new = Reached {
                    node: arc.to,
                    length: here.length.wrapping_add(arc.length.now),
                    before: Some(number),
                };
                match open.iter_mut().find(|o| o.node == arc.to) {
                    Some(old) if new.length < old.length => *old = new,
                    Some(_) => {}
                    None => open.push(new),
                }
            }
        };
        let way: Vec<usize> = std::iter::successors(Some(end), |i| done[*i].before).map(|i| done[i].node).collect();
        let mut route = Self::default();
        for node in way.iter().map(|n| &self.nodes[*n]) {
            route.add_node(node.waypoint, node.kind.now);
        }
        for pair in way.windows(2) {
            let (to, from) = (self.nodes[pair[0]].waypoint, self.nodes[pair[1]].waypoint);
            if let Some(arc) = self.arc(from, to) {
                route.connect(from, to, arc.length.now, arc.abilities.now);
            }
        }
        Some(route)
    }

    /// A round from a waypoint: always to the nearest one that was not visited yet. Begins with the last, too.
    pub fn round_trip(&self, from: Waypoint) -> Option<Self> {
        let count = self.nodes.len();
        let first = self.number_of(from)?;
        // The nodes in the order of the network, but starting here.
        let order: Vec<usize> = (0..count).map(|i| (first + i) % count).collect();
        let mut visited = vec![false; count];
        let mut stops = vec![(first, 0, 0)];
        let mut here = 0;
        loop {
            let mut next: Option<(usize, &Arc)> = None;
            for i in (1..count).filter(|i| *i != here && !visited[*i]) {
                let nearest = next.map_or(i32::MAX, |(_, arc)| arc.length.now);
                if let Some(arc) = self.arc_between(order[here], order[i]).filter(|a| a.length.now < nearest) {
                    next = Some((i, arc));
                }
            }
            let Some((i, arc)) = next else { break };
            stops.push((order[i], arc.length.now, arc.abilities.now));
            visited[here] = true;
            here = i;
        }
        let last = order[here];
        let back = if last == first && stops.len() > 1 { None } else { self.arc_between(last, first) };
        let (back_length, back_abilities) = back.map_or((0, 0), |a| (a.length.now, a.abilities.now));
        let mut trip = Self::default();
        for (node, ..) in stops.iter().rev() {
            trip.add_node(self.nodes[*node].waypoint, self.nodes[*node].kind.now);
        }
        for pair in stops.windows(2).rev() {
            let ((from, ..), (to, length, abilities)) = (pair[0], pair[1]);
            trip.connect(self.nodes[from].waypoint, self.nodes[to].waypoint, length, abilities);
        }
        trip.connect(self.nodes[last].waypoint, from, back_length, back_abilities);
        Some(trip)
    }
}

/// The route an actor follows. Its network begins with the target, so the numbers here count from the network's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub network: Option<Network>,
    /// Where on the way the actor is; -1 without a route.
    pub at: i32,
    /// After the last waypoint comes the first.
    pub is_round: bool,
}

impl Default for Route {
    fn default() -> Self {
        Self { network: None, at: -1, is_round: false }
    }
}

impl Route {
    pub fn follow(&mut self, network: Network, is_round: bool) {
        *self = Self { network: Some(network), at: 0, is_round };
    }

    fn count(&self) -> i32 {
        self.network.as_ref().map_or(0, |n| n.nodes.len() as i32)
    }

    /// A number on the way, brought into the round if there is one.
    fn number(&self, i: i32) -> i32 {
        if self.is_round { i.rem_euclid(self.count()) } else { i }
    }

    /// Goes to a waypoint by number, as far as there is one. -1 without a route.
    pub fn go_to(&mut self, i: i32) -> i32 {
        if self.network.is_none() {
            return -1;
        }
        self.at = self.number(i).min(self.count() - 1).max(0);
        self.at
    }

    /// Goes on by some waypoints. -1 if that leads off the route; then nothing changes.
    pub fn go_on(&mut self, by: i32) -> i32 {
        let next = self.at.wrapping_add(by);
        if self.network.is_none() || !self.is_round && !(0..self.count()).contains(&next) {
            return -1;
        }
        self.at = self.number(next);
        self.at
    }

    pub fn number_of(&self, waypoint: Waypoint) -> i32 {
        let place = self.network.as_ref().and_then(|n| n.number_of(waypoint));
        place.map_or(-1, |i| self.count() - i as i32 - 1)
    }

    pub fn waypoint(&self, i: i32) -> Waypoint {
        let network = self.network.as_ref()?;
        let i = self.number(i);
        (0..self.count()).contains(&i).then(|| network.nodes[(self.count() - i) as usize - 1].waypoint).flatten()
    }

    /// The ends of the arc that begins at a number.
    fn ends(&self, i: i32) -> Option<(Waypoint, Waypoint)> {
        self.network.as_ref()?;
        let i = self.number(i);
        Some((Some(self.waypoint(i).filter(|_| i >= 0)?), Some(self.waypoint(i + 1)?)))
    }

    pub fn arc(&self, i: i32) -> Option<&Arc> {
        let (from, to) = self.ends(i)?;
        self.network.as_ref()?.arc(from, to)
    }

    pub fn arc_mut(&mut self, i: i32) -> Option<&mut Arc> {
        let (from, to) = self.ends(i)?;
        self.network.as_mut()?.arc_mut(from, to)
    }
}

impl Arc {
    pub fn change_abilities(&mut self, change: Option<Change>, bits: u32) {
        let now = &mut self.abilities.now;
        match change {
            Some(Change::Add) => *now |= bits,
            Some(Change::Replace) => *now = bits,
            Some(Change::Remove) => *now &= !bits,
            Some(Change::Clear) => *now = 0,
            None => {}
        }
    }
}

/// Addresses of a list's elements.
fn elements(image: &Image, at: u32) -> Result<Vec<u32>, LayoutError> {
    let mut all = vec![];
    let mut element = u32::from_image(image, at, &mut Link::new())?;
    while element != 0 {
        all.push(element);
        element = u32::from_image(image, element, &mut Link::new())?;
    }
    Ok(all)
}

const ARCS: u32 = 0x18;

impl OrigLayout for Network {
    const SIZE: u32 = 0xc;
    const FIELDS: &'static [Field] = &[];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let places = elements(image, at)?;
        let mut nodes = vec![];
        for node in &places {
            let waypoint = OrigLayout::from_image(image, node + 0xc, link)?;
            let [now, initial] = <[u32; 2]>::from_image(image, node + 0x10, link)?;
            let arcs = elements(image, u32::from_image(image, node + ARCS, link)?)?;
            let arcs = arcs.into_iter().map(|arc| {
                let [to, abilities, first_abilities, length, first_length] =
                    <[u32; 5]>::from_image(image, arc + 0xc, link)?;
                let to = places.iter().position(|p| *p == to);
                Ok(Arc {
                    to: to.ok_or(LayoutError::BadValue { at: arc + 0xc, what: "node of the network", value: arc })?,
                    abilities: Changing { now: abilities, initial: first_abilities },
                    length: Changing { now: length as i32, initial: first_length as i32 },
                })
            });
            let arcs = arcs.collect::<Result<_, LayoutError>>()?;
            nodes.push(Node { waypoint, kind: Changing { now, initial }, arcs });
        }
        Ok(Self { nodes })
    }

    /// Writes what scripts can change. The network itself stays as it is.
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        for (place, node) in elements(image, at)?.into_iter().zip(&self.nodes) {
            node.kind.now.to_image(image, place + 0x10, link)?;
            let arcs = u32::from_image(image, place + ARCS, &mut Link::new())?;
            for (place, arc) in elements(image, arcs)?.into_iter().zip(&node.arcs) {
                arc.abilities.now.to_image(image, place + 0x10, link)?;
                arc.length.now.to_image(image, place + 0x18, link)?;
            }
        }
        Ok(())
    }
}

impl OrigLayout for Route {
    const SIZE: u32 = 0xc;
    const FIELDS: &'static [Field] = &[
        Field { name: "network", offset: 0, size: 4 },
        Field { name: "at", offset: 4, size: 4 },
        Field { name: "is_round", offset: 8, size: 1 },
    ];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        Ok(Self {
            network: Option::<Box<Network>>::from_image(image, at, link)?.map(|n| *n),
            at: i32::from_image(image, at + 4, link)?,
            is_round: u8::from_image(image, at + 8, link)? != 0,
        })
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        self.network.clone().map(Box::new).to_image(image, at, link)?;
        self.at.to_image(image, at + 4, link)?;
        u8::from(self.is_round).to_image(image, at + 8, link)
    }
}
