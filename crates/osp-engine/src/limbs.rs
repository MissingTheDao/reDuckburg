//! The visible parts of a figure: for every channel of its animations a node in the scene that carries an object.

use crate::figure::{Clip, Figure, ListedObject, State};
use crate::scene::{End, SceneNode};
use crate::transform::{Kind, Transform};
use crate::world::{Content, World};
use osp_image::{orig_struct, Field, Id, Image, LayoutError, Link, OrigLayout};
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limb {
    pub node: Option<Id<SceneNode>>,
    /// Carries the object instead if that has a scale of its own.
    pub inner: Option<Id<SceneNode>>,
    /// Limb it hangs at; without, at the actor itself.
    pub parent: Option<u16>,
    /// A script moves it, not the animation.
    pub is_held: bool,
    pub is_shown: bool,
}

impl Limb {
    const NONE: Self = Self { node: None, inner: None, parent: None, is_held: false, is_shown: true };

    fn carrier(&self) -> Option<Id<SceneNode>> {
        self.inner.or(self.node)
    }
}

/// A node that shows its own shape and another one mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mixture {
    pub node: Id<SceneNode>,
    /// Address of the other shape.
    pub shape: u32,
    /// How much of the other one there is; from 100 on nothing else.
    pub percent: u8,
}

/// What of a limb there is to be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct LimbLook {
    /// Address of what it shows, and of another shape that is mixed in, with its percentage.
    pub shape: u32,
    pub mixture: Option<(u32, u8)>,
    /// In the world.
    pub place: Transform,
    pub opacity: f32,
    /// See [`SceneNode::drawing`].
    pub drawing: u32,
}

/// None before the first picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limbs {
    pub all: Vec<Limb>,
    /// Those that the current animation moves, by number.
    pub used: Vec<u16>,
}

orig_struct! {
    /// Which limb hangs at which other: one entry of the lists that the level's animations share.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Joint: 4 {
        0x00 limb: u16,
        0x02 parent: u16,
    }
}

/// The nodes that limbs are made of, a fixed number of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LimbPool {
    pub nodes: Vec<Id<SceneNode>>,
    pub is_used: Vec<bool>,
    /// Where the search for a free one begins.
    pub next: usize,
    pub count: usize,
}

/// Nodes in the pool that can be used. There is one more, which everybody gets when all are used up.
const POOL_SIZE: usize = 0x200;

/// Bits of [`SceneNode::flags`].
mod hidden {
    pub const ALL: u32 = 0x83;
}
/// Bits of [`SceneNode::drawing`].
mod drawing {
    /// As opaque as the actor.
    pub const OPACITY_OF_ACTOR: u32 = 0x8;
    pub const NOT_MIRRORED: u32 = 0x8_0000;
}
/// In [`SceneNode::flags`]: the opacity is somebody else's business.
const OWN_OPACITY: u32 = 0x1_0000;

/// Kinds of objects in frames that show nothing.
const EMPTY_KINDS: [u8; 3] = [2, 3, 5];

impl LimbPool {
    fn take(&mut self) -> Id<SceneNode> {
        self.count += 1;
        if self.count >= POOL_SIZE {
            return self.nodes[POOL_SIZE];
        }
        while self.is_used[self.next] {
            self.next = (self.next + 1) % POOL_SIZE;
        }
        self.is_used[self.next] = true;
        self.nodes[self.next]
    }

    fn give_back(&mut self, node: Id<SceneNode>) {
        let place = self.nodes.iter().position(|n| *n == node).expect("a node of the pool");
        if place != POOL_SIZE {
            self.is_used[place] = false;
        }
        self.count -= 1;
    }
}

impl World {
    fn new_limb_node(&mut self) -> Id<SceneNode> {
        let id = self.limb_pool.take();
        self.detach(id);
        let node = self.node(id);
        node.drawing = u32::MAX;
        node.flags = 0;
        node.content = Content::NOTHING;
        id
    }

    fn drop_limb_node(&mut self, node: Option<Id<SceneNode>>) {
        if let Some(node) = node {
            self.detach(node);
            self.limb_pool.give_back(node);
        }
    }

    fn drop_limb(&mut self, actor: Id<SceneNode>, limb: u16) {
        let own = &mut self.figure_mut(actor).limbs.all[usize::from(limb)];
        let (inner, node) = (own.inner.take(), own.node.take());
        self.drop_limb_node(inner);
        self.drop_limb_node(node);
    }

    fn limb(&self, actor: Id<SceneNode>, limb: u16) -> Limb {
        self.figure(actor).limbs.all[usize::from(limb)]
    }

    fn limb_mut(&mut self, actor: Id<SceneNode>, limb: u16) -> &mut Limb {
        &mut self.figure_mut(actor).limbs.all[usize::from(limb)]
    }

    /// The limb's node, made now if there is none.
    fn limb_node(&mut self, actor: Id<SceneNode>, limb: u16) -> Id<SceneNode> {
        if let Some(node) = self.limb(actor, limb).node {
            return node;
        }
        let node = self.new_limb_node();
        self.limb_mut(actor, limb).node = Some(node);
        node
    }

    fn hang_limb(&mut self, actor: Id<SceneNode>, limb: u16) {
        let node = self.limb_node(actor, limb);
        let parent = match self.limb(actor, limb).parent {
            Some(parent) => self.limb_node(actor, parent),
            None => actor,
        };
        self.hang_under(node, parent, End::Last);
    }

    /// Shows what an animation says for a frame.
    /// Which nodes of an actor show a mixture now. The step never asks: nothing but the picture depends on it.
    pub fn mixtures(&self, actor: Id<SceneNode>) -> Vec<Mixture> {
        const SHAPE: u32 = 0;
        let figure = self.figure(actor);
        let (Some(clip), Some(list)) = (figure.shown_clip, figure.objects) else { return vec![] };
        let animation = self.figures.clips[clip.index()].animation;
        let mut blends = self.figures.bank.blends(animation, figure.shown_frame).peekable();
        if blends.peek().is_none() {
            return vec![];
        }
        let frame = self.figures.bank.frame(animation, figure.shown_frame);
        let listed = &self.figures.object_lists[list.index()].now;
        let shows_shape = |slot: u16| {
            let own = frame.channels.iter().find(|c| u16::from(c.slot) == slot).and_then(|c| c.object);
            own.is_some_and(|o| o.kind == 0 && listed[usize::from(o.list_number())].kind & 0xffff == SHAPE)
        };
        blends
            .filter(|b| shows_shape(b.slot))
            .filter_map(|b| {
                let node = self.limb(actor, b.slot).carrier()?;
                Some(Mixture { node, shape: listed[usize::from(b.object)].shape, percent: b.percent })
            })
            .collect()
    }

    /// How an actor that has no limbs will look as soon as it gets them in `state`: the shapes with their places in the world. It changes nothing.
    ///
    /// What [`World::step_figure`] and [`World::show_limbs`] do for the first picture is only worked out here. Nobody holds or hides a limb that is not there.
    pub fn first_limbs(&self, actor: Id<SceneNode>, state: Id<State>) -> Vec<LimbLook> {
        let own = self.nodes[actor.index()];
        let Some((animation, number, shift)) = self.first_frame(actor, state) else { return vec![] };
        let Some(list) = self.figure(actor).objects else { return vec![] };
        let listed = &self.figures.object_lists[list.index()].now;
        let bank = &self.figures.bank;
        let frame = bank.frame(animation, number);
        let places: HashMap<u16, Transform> = bank.places(animation, number, |_| false).into_iter().collect();
        let joints = &self.figures.joints[frame.links];
        let mut place = self.transforms[own.to_world.expect("a transform").index()];
        if shift != [0.0; 3] {
            // Along the axes of what it hangs at. While that is turned and the figure's origin moves, too, it can be a little off; pickups hang at nothing.
            place.set_position(std::array::from_fn(|i| place.position[i] + shift[i]));
        }
        // From a limb up to the actor. One that hangs at a limb without a part in the picture is nowhere.
        let place_of = |slot: u16| {
            let mut to_actor = *places.get(&slot)?;
            let mut at = slot;
            for _ in 0..joints.len() {
                let Some(joint) = joints.iter().find(|j| j.limb == at) else { break };
                to_actor = places.get(&joint.parent)?.then_after(&to_actor);
                at = joint.parent;
            }
            Some(place.then_after(&to_actor))
        };
        let shape_of = |number: u16| listed.get(usize::from(number)).filter(|o| o.kind & 0xffff == 0 && o.shape != 0);
        let shown = frame.channels.iter().filter(|c| c.slot != 0xff);
        shown
            .filter_map(|c| {
                let slot = u16::from(c.slot);
                let object = c.object.filter(|o| o.kind == 0)?;
                let shape = shape_of(object.list_number())?;
                let (mut place, mut drawing) = (place_of(slot)?, u32::MAX);
                if let Some(scale) = shape.scale {
                    let [x, y, z] = self.figures.scales[scale.index()].axes;
                    if (z * y * x).to_bits() > 0x8000_0000 {
                        drawing &= !drawing::NOT_MIRRORED;
                    }
                    let mut scaled = Transform::default();
                    scaled.set_scale(&[[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]]);
                    place = place.then_after(&scaled);
                }
                let has_own = own.drawing & drawing::OPACITY_OF_ACTOR != 0 && object.opacity != 0xff;
                if has_own {
                    drawing &= !drawing::OPACITY_OF_ACTOR;
                }
                let opacity = if has_own { object.opacity.into() } else { own.opacity };
                let mixture = bank.blends(animation, number).find(|b| b.slot == slot);
                let mixture = mixture.and_then(|b| Some((listed.get(usize::from(b.object))?.shape, b.percent)));
                Some(LimbLook { shape: shape.shape, mixture, place, opacity, drawing })
            })
            .collect()
    }

    pub fn show_limbs(&mut self, actor: Id<SceneNode>) {
        let figure = self.figure(actor);
        let clip = figure.state.and_then(|s| self.figures.state(s).clip).expect("an animation");
        let number = figure.frame;
        let (animation, frame_count) = {
            let clip = &self.figures.clips[clip.index()];
            (clip.animation, clip.frame_count)
        };
        let is_known = figure.shown_clip == Some(clip) && figure.shown_frame == number;
        if number < frame_count && !is_known {
            let figure = self.figure_mut(actor);
            (figure.shown_clip, figure.shown_frame, figure.is_placed) = (Some(clip), number, false);
        }
        let (clip, number) = {
            let figure = self.figure(actor);
            (figure.shown_clip.expect("something was shown"), figure.shown_frame)
        };
        let Clip { animation: shown_animation, .. } = self.figures.clips[clip.index()];
        debug_assert_eq!(animation, shown_animation, "a frame behind the end");
        let frame = self.figures.bank.frame(shown_animation, number);
        let links = Some(frame.links).filter(|l| !l.is_empty());
        self.use_limbs(actor, links, frame.channels.iter().map(|c| c.slot).take_while(|s| *s != 0xff).collect());

        let opacity = self.nodes[actor.index()].opacity;
        for shown in frame.channels.iter().filter(|c| c.slot != 0xff) {
            let slot = shown.slot.into();
            match shown.object {
                Some(object) if !EMPTY_KINDS.contains(&object.kind) => {
                    if object.kind == 0 {
                        let list = self.figure(actor).objects.expect("a list of objects");
                        let listed = self.figures.object_lists[list.index()].now[usize::from(object.list_number())];
                        self.give_object(actor, slot, &listed, object.opacity, opacity);
                    }
                }
                _ => {
                    let inner = self.limb_mut(actor, slot).inner.take();
                    self.drop_limb_node(inner);
                    let node = self.limb(actor, slot).node.expect("a node");
                    self.node(node).content = Content::NOTHING;
                }
            }
            let limb = self.limb(actor, slot);
            let object_opacity = shown.object.map_or(0, |o| o.opacity);
            self.set_limb_opacity(actor, limb.node.expect("a node"), object_opacity, opacity);
            self.hide_or_show(&limb);
        }

        let figure = self.figure_mut(actor);
        if !std::mem::replace(&mut figure.is_placed, true) || figure.must_place {
            figure.is_placed = true;
            let limbs = figure.limbs.all.clone();
            for (slot, place) in self.figures.bank.places(shown_animation, number, |s| limbs[usize::from(s)].is_held) {
                let node = limbs[usize::from(slot)].node.expect("a node");
                let local = self.nodes[node.index()].to_parent.expect("a transform");
                self.transforms[local.index()] = place;
            }
        }
        self.figure_mut(actor).must_place = false;
        self.place_limbs_at_once(actor);
    }

    /// Makes `new` the limbs in use, and hangs them where they belong.
    fn use_limbs(&mut self, actor: Id<SceneNode>, links: Option<std::ops::Range<usize>>, new: Vec<u8>) {
        let count = self.figures.families[self.figure(actor).family.expect("a family").index()].channel_count;
        let id = self.actor_id(actor);
        let figure = self.actors[id.index()].figure.as_mut().expect("a figure");
        if figure.limbs.all.is_empty() {
            figure.limbs = Limbs { all: vec![Limb::NONE; count as usize], used: vec![] };
        }
        let first = links.as_ref().map(|l| Id::new(l.start as u32));
        let hangs_anew = figure.joints != first;
        if hangs_anew {
            let before = figure.joints.map_or(0..0, |j| j.index()..j.index() + usize::from(figure.joint_count));
            let limbs = &mut figure.limbs.all;
            for joint in &self.figures.joints[before] {
                limbs[usize::from(joint.limb)].parent = None;
            }
            let after = links.unwrap_or(0..0);
            (figure.joints, figure.joint_count) = (first, after.len() as u16);
            for joint in &self.figures.joints[after] {
                limbs[usize::from(joint.limb)].parent = Some(joint.parent);
            }
        }

        // Both lists rise.
        let old = std::mem::take(&mut self.figure_mut(actor).limbs.used);
        let used: Vec<u16> = new.into_iter().map(u16::from).collect();
        let (mut olds, mut news) = (old.into_iter().peekable(), used.iter().copied().peekable());
        loop {
            let order = match (news.peek(), olds.peek()) {
                (None, None) => break,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(new), Some(old)) => new.cmp(old),
            };
            let old = if order.is_ge() { olds.next() } else { None };
            let new = if order.is_le() { news.next() } else { None };
            match (new, old) {
                (Some(limb), None) => self.hang_limb(actor, limb),
                (Some(limb), Some(_)) if hangs_anew => self.hang_limb(actor, limb),
                (None, Some(limb)) => self.drop_limb(actor, limb),
                _ => {}
            }
        }
        self.figure_mut(actor).limbs.used = used;
    }

    fn give_object(&mut self, actor: Id<SceneNode>, slot: u16, object: &ListedObject, own_opacity: u8, opacity: f32) {
        const NOTHING: u32 = 0xffff;
        const SHAPE: u32 = 0;
        const EFFECT: u32 = 4;
        let kind = object.kind & 0xffff;
        let node = self.limb(actor, slot).node.expect("a node");
        if kind == NOTHING {
            self.node(node).content = Content::NOTHING;
            return;
        }
        let content = match kind {
            SHAPE => Some(Content::shape(object.shape)),
            EFFECT => Some(Content::effect(object.shape)),
            _ => None,
        };
        let Some(scale) = object.scale else {
            let inner = self.limb_mut(actor, slot).inner.take();
            self.drop_limb_node(inner);
            let node = self.node(node);
            node.content = content.unwrap_or(node.content);
            node.bounds = None;
            return;
        };
        let inner = self.limb(actor, slot).inner.unwrap_or_else(|| {
            self.node(node).content = Content::NOTHING;
            let inner = self.new_limb_node();
            self.hang_under(inner, node, End::Last);
            self.limb_mut(actor, slot).inner = Some(inner);
            inner
        });
        let [x, y, z] = self.figures.scales[scale.index()].axes;
        let carrier = self.node(inner);
        carrier.content = content.unwrap_or(carrier.content);
        carrier.bounds = None;
        let local = carrier.to_parent.expect("a transform");
        // The product's sign as the original finds it: -0 counts as nothing.
        if (z * y * x).to_bits() > 0x8000_0000 {
            carrier.drawing &= !drawing::NOT_MIRRORED;
        }
        let place = &mut self.transforms[local.index()];
        *place = Transform { kind: Kind::Identity, ..Transform::default() };
        place.set_scale(&[[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]]);
        self.set_limb_opacity(actor, inner, own_opacity, opacity);
    }

    /// An object is as opaque as its frame says, or as the actor.
    fn set_limb_opacity(&mut self, actor: Id<SceneNode>, node: Id<SceneNode>, own: u8, of_actor: f32) {
        let has_own = self.nodes[actor.index()].drawing & drawing::OPACITY_OF_ACTOR != 0;
        let node = self.node(node);
        if node.flags & OWN_OPACITY != 0 {
            return;
        }
        node.opacity = if has_own && own != 0xff { own.into() } else { of_actor };
        if has_own {
            node.drawing &= !drawing::OPACITY_OF_ACTOR;
            if own == 0xff {
                node.drawing |= drawing::OPACITY_OF_ACTOR;
            }
        }
    }

    /// Gives all limbs the actor's opacity.
    pub fn pass_on_opacity(&mut self, actor: Id<SceneNode>) {
        let SceneNode { opacity, drawing, .. } = self.nodes[actor.index()];
        for slot in self.figure(actor).limbs.used.clone() {
            let node = self.limb(actor, slot).node.expect("a node");
            let node = self.node(node);
            if node.flags & OWN_OPACITY == 0 {
                node.opacity = opacity;
                node.drawing |= drawing & drawing::OPACITY_OF_ACTOR;
            }
        }
    }

    fn hide_or_show(&mut self, limb: &Limb) {
        if let Some(node) = limb.carrier() {
            let flags = &mut self.node(node).flags;
            *flags = if limb.is_shown { *flags & !hidden::ALL } else { *flags | hidden::ALL };
        }
    }

    /// Shows or hides one limb, or all for `None`, until told otherwise.
    pub fn set_limb_shown(&mut self, actor: Id<SceneNode>, limb: Option<u16>, is_shown: bool) {
        let limbs = &mut self.figure_mut(actor).limbs.all;
        let limbs = match limb {
            Some(limb) if !limbs.is_empty() => &mut limbs[usize::from(limb)..][..1],
            _ => &mut limbs[..],
        };
        limbs.iter_mut().for_each(|l| l.is_shown = is_shown);
        for limb in limbs.to_vec() {
            self.hide_or_show(&limb);
        }
    }

    /// Computes the limbs' places in the world now and not with the scene, for actors whose scripts ask for them.
    pub fn place_limbs_at_once(&mut self, actor: Id<SceneNode>) {
        if self.standard(actor).custom & crate::world::custom::LEADS_CHILDREN != 0 {
            self.place_children(actor);
        }
    }

    pub(crate) fn place_children(&mut self, node: Id<SceneNode>) {
        let own = self.nodes[node.index()].to_world.expect("a transform");
        let mut child = self.nodes[node.index()].first_child;
        while let Some(id) = child {
            let node = self.nodes[id.index()];
            if node.content.is_of_figure() {
                let [local, world] = [node.to_parent, node.to_world].map(|t| t.expect("a transform").index());
                self.transforms[world] = self.transforms[own.index()].then_after(&self.transforms[local]);
                self.place_children(id);
            }
            child = node.next;
        }
    }

    /// Takes all limbs away. The figure shows itself again with its next step.
    pub fn drop_limbs(&mut self, actor: Id<SceneNode>) {
        for limb in self.figure(actor).limbs.used.clone() {
            self.drop_limb(actor, limb);
        }
        let id = self.actor_id(actor);
        let figure = self.actors[id.index()].figure.as_mut().expect("a figure");
        figure.stop_events(&self.figures, None);
        figure.limbs = Limbs::default();
        figure.shown_clip = None;
        (figure.joints, figure.joint_count) = (None, 0);
        figure.is_switched = true;
        figure.stays = false;
    }
}

impl Figure {
    /// The animation moves one limb, or all for `None`, or leaves them to a script.
    pub fn hold_limb(&mut self, limb: Option<u16>, is_held: bool) {
        let limbs = &mut self.limbs.all;
        match limb {
            Some(limb) if !limbs.is_empty() => limbs[usize::from(limb)].is_held = is_held,
            Some(_) => {}
            None => limbs.iter_mut().for_each(|l| l.is_held = is_held),
        }
    }
}

const LIMB_SIZE: u32 = 0x14;

impl OrigLayout for Limbs {
    const SIZE: u32 = 0xc;
    const FIELDS: &'static [Field] = &[];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [first, count, mut next] = <[u32; 3]>::from_image(image, at, link)?;
        if first == 0 {
            return Ok(Self::default());
        }
        let number = |at: u32| (at != 0).then(|| ((at - first) / LIMB_SIZE) as u16);
        let mut all = vec![];
        for at in (0..count).map(|i| first + i * LIMB_SIZE) {
            all.push(Limb {
                node: OrigLayout::from_image(image, at, link)?,
                inner: OrigLayout::from_image(image, at + 4, link)?,
                parent: number(u32::from_image(image, at + 0xc, link)?),
                is_held: OrigLayout::from_image(image, at + 0x10, link)?,
                is_shown: OrigLayout::from_image(image, at + 0x11, link)?,
            });
        }
        let mut used = vec![];
        while let Some(limb) = number(next) {
            used.push(limb);
            next = u32::from_image(image, next + 8, link)?;
        }
        Ok(Self { all, used })
    }

    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        let first = u32::from_image(image, at, &mut Link::new())?;
        if self.all.is_empty() {
            0u32.to_image(image, at, link)?;
            return 0u32.to_image(image, at + 8, link);
        }
        if first == 0 {
            return Err(LayoutError::BadValue { at, what: "room for the limbs", value: 0 });
        }
        let place = |limb: Option<u16>| limb.map_or(0, |l| first + LIMB_SIZE * u32::from(l));
        place(self.used.first().copied()).to_image(image, at + 8, link)?;
        for (at, limb) in (0..).map(|i| first + i * LIMB_SIZE).zip(&self.all) {
            limb.node.to_image(image, at, link)?;
            limb.inner.to_image(image, at + 4, link)?;
            place(limb.parent).to_image(image, at + 0xc, link)?;
            limb.is_held.to_image(image, at + 0x10, link)?;
            limb.is_shown.to_image(image, at + 0x11, link)?;
        }
        for (i, limb) in self.used.iter().enumerate() {
            place(self.used.get(i + 1).copied()).to_image(image, place(Some(*limb)) + 8, link)?;
        }
        Ok(())
    }
}
