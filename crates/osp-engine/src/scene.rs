//! The scene tree: places that carry each other. Children form a list; every node knows its transform within its parent
//! and in the world.

use crate::contacts::Bounds;
use crate::transform::Transform;
use crate::world::{Content, World};
use osp_image::{orig_struct, Id};

orig_struct! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SceneNode: 0x48 {
        0x00 content: Content,
        0x08 first_child: Option<Id<SceneNode>>,
        0x0c last_child: Option<Id<SceneNode>>,
        0x10 child_count: i32,
        0x14 next: Option<Id<SceneNode>>,
        0x18 previous: Option<Id<SceneNode>>,
        0x1c parent: Option<Id<SceneNode>>,
        0x20 to_parent: Option<Id<Transform>>,
        0x24 to_world: Option<Id<Transform>>,
        /// The scene update that last computed `to_world`; [`FIXED`] if it never changes.
        0x28 updated: u32,
        /// How it is drawn; other things use the bits otherwise.
        0x2c drawing: u32,
        0x30 flags: u32,
        /// Around everything it shows.
        0x34 bounds: Option<Id<Bounds>>,
        0x38 opacity: f32,
    }
}

/// Value of [`SceneNode::updated`] for a node that never moves.
pub const FIXED: u32 = u32::MAX;

pub mod flag {
    pub const ACTIVE: u32 = 0x20;
    /// Set and cleared together with `ACTIVE`; other code sets it alone.
    pub const WITH_ACTIVE: u32 = 0x01;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    First,
    Last,
}

impl World {
    pub(crate) fn node(&mut self, id: Id<SceneNode>) -> &mut SceneNode {
        &mut self.nodes[id.index()]
    }

    pub fn children(&self, node: Id<SceneNode>) -> impl Iterator<Item = Id<SceneNode>> + '_ {
        std::iter::successors(self.nodes[node.index()].first_child, |n| self.nodes[n.index()].next)
    }

    /// Takes a node out of its parent's list. It keeps its own children.
    pub fn detach(&mut self, id: Id<SceneNode>) {
        self.unlink(id);
        self.node(id).next = None;
    }

    /// Like [`Self::detach`], but the node still knows its former neighbour, so that a walk over the list can go on.
    pub fn detach_in_walk(&mut self, id: Id<SceneNode>) {
        self.unlink(id);
    }

    fn unlink(&mut self, id: Id<SceneNode>) {
        let SceneNode { next, previous, parent, .. } = *self.node(id);
        if let Some(next) = next {
            self.node(next).previous = previous;
        }
        if let Some(previous) = previous {
            self.node(previous).next = next;
        }
        if let Some(parent) = parent {
            let parent = self.node(parent);
            parent.child_count -= 1;
            if parent.first_child == Some(id) {
                parent.first_child = next;
            }
            if parent.last_child == Some(id) {
                parent.last_child = previous;
            }
        }
        let node = self.node(id);
        node.previous = None;
        node.parent = None;
    }

    /// Moves a node to a new parent. It stays where it is in the world.
    ///
    /// # Panics
    /// If one of the two has no transforms.
    pub fn attach(&mut self, id: Id<SceneNode>, parent: Id<SceneNode>, end: End) {
        self.hang_under(id, parent, end);
        self.keep_place(id);
    }

    /// Moves a node to a new parent and leaves its transforms to the caller.
    pub fn hang_under(&mut self, id: Id<SceneNode>, parent: Id<SceneNode>, end: End) {
        self.detach(id);
        let SceneNode { first_child, last_child, .. } = *self.node(parent);
        let node = self.node(id);
        node.parent = Some(parent);
        let neighbour = match end {
            End::First => {
                node.next = first_child;
                first_child
            }
            End::Last => {
                node.previous = last_child;
                last_child
            }
        };
        match (neighbour, end) {
            (Some(n), End::First) => self.node(n).previous = Some(id),
            (Some(n), End::Last) => self.node(n).next = Some(id),
            (None, _) => {}
        }
        let parent = self.node(parent);
        parent.child_count += 1;
        if end == End::First || neighbour.is_none() {
            parent.first_child = Some(id);
        }
        if end == End::Last || neighbour.is_none() {
            parent.last_child = Some(id);
        }
    }

    /// Computes the transform within the parent from the two world transforms.
    pub fn keep_place(&mut self, id: Id<SceneNode>) {
        let node = *self.node(id);
        let parent = *self.node(node.parent.expect("a parent"));
        let world = |n: &SceneNode| self.transforms[n.to_world.expect("a transform").index()];
        let local = world(&parent).inverse().then_after(&world(&node));
        self.transforms[node.to_parent.expect("a transform").index()] = local;
    }

    /// Marks a node's world transform as out of date.
    pub fn invalidate(&mut self, id: Id<SceneNode>) {
        let before = self.scene_update.checked_sub(1).unwrap_or(FIXED - 1);
        let node = self.node(id);
        if node.updated != FIXED {
            node.updated = before;
        }
    }

    pub fn invalidate_tree(&mut self, id: Id<SceneNode>) {
        self.invalidate(id);
        self.for_each_child(id, Self::invalidate_tree);
    }

    /// Brings a node's world transform up to date, given its parent's.
    pub fn update_node(&mut self, id: Id<SceneNode>, parent: Id<Transform>) {
        let node = *self.node(id);
        if node.updated == self.scene_update || node.updated == FIXED {
            return;
        }
        let local = self.transforms[node.to_parent.expect("a transform").index()];
        self.transforms[node.to_world.expect("a transform").index()] =
            self.transforms[parent.index()].then_after(&local);
        self.node(id).updated = self.scene_update;
    }

    pub fn update_tree(&mut self, id: Id<SceneNode>, parent: Id<Transform>) {
        self.update_node(id, parent);
        let own = self.node(id).to_world.expect("a transform");
        self.for_each_child(id, |world, child| world.update_tree(child, own));
    }

    fn for_each_child(&mut self, id: Id<SceneNode>, mut f: impl FnMut(&mut Self, Id<SceneNode>)) {
        let mut child = self.node(id).first_child;
        while let Some(c) = child {
            f(self, c);
            child = self.node(c).next;
        }
    }

    /// Starts a new update of the scene. The number wraps before it reaches [`FIXED`].
    pub fn begin_scene_update(&mut self) {
        self.scene_update = self.scene_update.wrapping_add(1);
        if self.scene_update == FIXED {
            self.scene_update = 0;
        }
    }

    pub fn activate(&mut self, id: Id<SceneNode>) {
        if self.node(id).flags & flag::ACTIVE != 0 {
            return;
        }
        self.node(id).flags |= flag::ACTIVE | flag::WITH_ACTIVE;
        self.active.push(id);
    }

    pub fn deactivate(&mut self, id: Id<SceneNode>) {
        if self.node(id).flags & flag::ACTIVE == 0 {
            return;
        }
        self.node(id).flags &= !(flag::ACTIVE | flag::WITH_ACTIVE);
        self.active.remove(id);
    }

    /// Puts all active nodes aside, so that a menu begins with none. They keep their flag. A slip of the original: it notes the
    /// level for the first nodes that lie aside instead of the new ones, so a menu in a menu brings back too few or too many.
    pub fn put_active_aside(&mut self) {
        let ActiveNodes { slots, count, aside, aside_levels, level } = &mut self.active;
        aside.extend(slots[..*count].iter().flatten());
        aside_levels[..*count].fill(*level);
        *count = 0;
        *level = level.wrapping_add(1);
    }

    /// Brings back what was put aside last. Actors that are gone since then stay away.
    pub fn bring_active_back(&mut self) {
        let level = self.active.level.wrapping_sub(1);
        self.active.level = level;
        if self.active.aside.is_empty() {
            return;
        }
        self.active.count = 0;
        while let Some(node) = self.active.aside.last().copied() {
            if self.active.aside_levels[self.active.aside.len() - 1] != level {
                break;
            }
            self.active.aside.pop();
            let Content::Actor(actor) = self.nodes[node.index()].content else { continue };
            if self.actors[actor.index()].standard.is_some() {
                self.active.push(node);
            }
        }
    }

    pub fn deactivate_all(&mut self) {
        for i in 0..self.active.count {
            if let Some(id) = self.active.slots[i] {
                self.node(id).flags &= !(flag::ACTIVE | flag::WITH_ACTIVE);
            }
        }
        self.active.count = 0;
    }
}

/// Nodes that are drawn and updated although nothing else asks for them. More than 32 are silently left out, but still
/// carry the flag.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveNodes {
    /// Slots from `count` on may hold old entries. They matter: a flagged node that was left out is "removed" if it is
    /// found there, and then the count is one too small.
    pub slots: [Option<Id<SceneNode>>; Self::SIZE],
    pub count: usize,
    /// Put aside while a menu has nodes of its own.
    pub aside: Vec<Id<SceneNode>>,
    /// In which menu each was put aside.
    pub aside_levels: [i8; Self::MOST_ASIDE],
    /// How many menus are open.
    pub level: i8,
}

impl Default for ActiveNodes {
    fn default() -> Self {
        Self { slots: [None; Self::SIZE], count: 0, aside: vec![], aside_levels: [0; Self::MOST_ASIDE], level: 0 }
    }
}

impl ActiveNodes {
    pub const SIZE: usize = 32;
    pub const MOST_ASIDE: usize = 40;

    pub fn get(&self, i: usize) -> Option<Id<SceneNode>> {
        self.slots[..self.count].get(i).copied().flatten()
    }

    fn push(&mut self, id: Id<SceneNode>) {
        if self.count < Self::SIZE {
            self.slots[self.count] = Some(id);
            self.count += 1;
        }
    }

    fn remove(&mut self, id: Id<SceneNode>) {
        if self.count == 0 {
            return;
        }
        let Some(at) = self.slots.iter().position(|s| *s == Some(id)) else { return };
        self.count -= 1;
        if self.count != 0 {
            self.slots[at] = self.slots[self.count];
        }
        self.slots[self.count] = None;
    }
}
