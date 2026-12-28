//! Fills a [`World`] from an original image.

use crate::dynamics::response::{Memory, Touched};
use crate::again::Kept;
use crate::ai::mind::Minds;
use crate::collide::Mesh;
use crate::contacts::Solids;
use crate::controls::Controls;
use crate::effects::{Effects, Text};
use crate::figure::Figures;
use crate::limbs::LimbPool;
use crate::random::Random;
use crate::scene::{ActiveNodes, SceneNode};
use crate::session::Session;
use crate::world::{Actor, Clock, Dynamics, Loading, World};
use crate::sound::Sounds;
use crate::view::{View, Window};
use crate::steps::Play;
use osp_image::{Id, Image, LayoutError, Link, OrigLayout, Pending};
use std::any::TypeId;
use std::collections::BTreeSet;
use std::sync::Arc;

impl World {
    pub fn empty(clock: Clock, random: Random) -> Self {
        Self {
            clock,
            random,
            nodes: vec![],
            scene_update: 0,
            active: ActiveNodes::default(),
            transforms: vec![],
            actors: vec![],
            materials: vec![],
            figures: Figures::default(),
            limb_pool: LimbPool::default(),
            zone_choices: vec![],
            zone_selections: vec![],
            solids: Solids::default(),
            sounds: vec![],
            // The size that the scripts' places on the screen are meant for.
            display: View::of_display([640, 480]),
            slid: vec![],
            languages: vec![],
            common_texts: vec![],
            view: None,
            window: Window::WHOLE,
            sound: Sounds::default(),
            effects: Effects::default(),
            dynamics: Dynamics {
                kinds: vec![],
                memory: Memory::default(),
                touched: Touched::NOTHING,
                parts_per_meter: [0.0; 2],
            },
            play: Play::default(),
            points: vec![],
            networks: vec![],
            controls: vec![],
            bindings: Controls::default(),
            minds: Minds::default(),
            first_places: vec![],
            kept: Kept::default(),
            cameras: vec![],
            camera_target: None,
            camera_habits: 0,
            players_turn: Default::default(),
            sectors: vec![],
            flashing: vec![],
            companions: vec![],
            pool: vec![],
            makers: vec![],
            models: vec![],
            loose: None,
            asleep: None,
            sector_root: None,
            hero_sector: None,
            loading: Loading::default(),
            session: Session::default(),
        }
    }

    /// Reads everything that `link` waits for, and all it leads to.
    pub fn load(&mut self, image: &Image, link: &mut Link) -> Result<(), LayoutError> {
        self.load_pending(image, link)?;
        // A limb that nobody uses keeps the shape it had, even one of an earlier level whose memory holds something else by now.
        let limbs = self.limb_pool.nodes.iter().zip(&self.limb_pool.is_used);
        let free: BTreeSet<usize> = limbs.filter(|(_, is_used)| !**is_used).map(|(n, _)| n.index()).collect();
        let nodes = self.nodes.iter().enumerate().filter(|(i, _)| !free.contains(i)).map(|(_, n)| n);
        self.solids.connect(nodes, &self.figures.object_lists, image, link)?;
        self.load_pending(image, link)
    }

    fn load_pending(&mut self, image: &Image, link: &mut Link) -> Result<(), LayoutError> {
        while let Some(p) = link.next_pending() {
            let known = take(&mut self.nodes, &p, image, link)?
                || take(&mut self.transforms, &p, image, link)?
                || take(&mut self.actors, &p, image, link)?
                || take(&mut self.sectors, &p, image, link)?
                || take(&mut self.materials, &p, image, link)?
                || take(&mut self.figures.families, &p, image, link)?
                || take(&mut self.figures.states, &p, image, link)?
                || take(&mut self.figures.clips, &p, image, link)?
                || take(&mut self.figures.object_lists, &p, image, link)?
                || take(&mut self.figures.scales, &p, image, link)?
                || take(&mut self.figures.joints, &p, image, link)?
                || take(&mut self.zone_choices, &p, image, link)?
                || take(&mut self.zone_selections, &p, image, link)?
                || take_mesh(&mut self.solids.meshes, &p, image, link)?
                || take(&mut self.solids.bounds, &p, image, link)?
                || take(&mut self.solids.zone_shapes, &p, image, link)?
                || take(&mut self.networks, &p, image, link)?
                || take(&mut self.points, &p, image, link)?
                || take(&mut self.effects.pictures, &p, image, link)?
                || take(&mut self.effects.texts, &p, image, link)?
                || take(&mut self.controls, &p, image, link)?
                || take(&mut self.minds.models, &p, image, link)?
                || take(&mut self.minds.behaviours, &p, image, link)?
                || take(&mut self.minds.codes, &p, image, link)?
                || take(&mut self.minds.subroutines, &p, image, link)?
                || take(&mut self.dynamics.kinds, &p, image, link)?;
            assert!(known, "no place for {}", p.type_name);
        }
        Ok(())
    }

    /// Number of the first of [`Self::common_texts`].
    pub const FIRST_COMMON_TEXT: i32 = 20_000;

    /// Reads the texts of all languages. `languages` is the original's list of them and how long it is; `common` leads to the
    /// texts that are the same everywhere.
    pub fn read_texts(&mut self, image: &Image, languages: (u32, u32), common: u32, link: &mut Link) -> Result<(), LayoutError> {
        const ENTRY: u32 = 8;
        let mut read = |entry: u32| -> Result<Vec<Option<Id<Text>>>, LayoutError> {
            let list = u32::from_image(image, entry, link)?;
            let count = u16::from_image(image, entry + 4, link)?;
            (0..u32::from(count)).map(|i| OrigLayout::from_image(image, list + 4 * i, link)).collect()
        };
        let (first, count) = languages;
        self.languages = (0..count).map(|i| read(first + ENTRY * i)).collect::<Result<_, _>>()?;
        self.common_texts = read(common)?;
        self.load(image, link)
    }

    /// A text by the number that scripts have for it. The outer `None`: there is no such number.
    pub fn text(&self, number: i32) -> Option<Option<Id<Text>>> {
        let is_common = number >= Self::FIRST_COMMON_TEXT;
        let list = if is_common { &self.common_texts } else { self.languages.get(usize::from(self.session.language))? };
        let number = if is_common { number - Self::FIRST_COMMON_TEXT } else { number };
        list.get(usize::try_from(number).ok()?).copied()
    }

    pub fn actor_ids(&self) -> impl Iterator<Item = Id<Actor>> {
        (0..self.actors.len() as u32).map(Id::new)
    }

    pub fn scene_node_of(&self, actor: Id<Actor>) -> Option<Id<SceneNode>> {
        self.actors[actor.index()].standard.as_ref()?.node
    }
}

/// Meshes never change: those that the world has already, from an earlier state of the same run, are not read again.
fn take_mesh(arena: &mut Vec<Arc<Mesh>>, p: &Pending, image: &Image, link: &mut Link) -> Result<bool, LayoutError> {
    if p.type_id != TypeId::of::<Mesh>() {
        return Ok(false);
    }
    if p.index as usize >= arena.len() {
        arena.push(Arc::new(Mesh::from_image(image, p.at, link).map_err(|e| of::<Mesh>(p, e))?));
    }
    Ok(true)
}

fn take<T: OrigLayout>(arena: &mut Vec<T>, p: &Pending, image: &Image, link: &mut Link) -> Result<bool, LayoutError> {
    if p.type_id != TypeId::of::<T>() {
        return Ok(false);
    }
    debug_assert_eq!(p.index as usize, arena.len());
    arena.push(T::from_image(image, p.at, link).map_err(|e| of::<T>(p, e))?);
    Ok(true)
}

/// The error with the object that was being read.
fn of<T>(p: &Pending, why: LayoutError) -> LayoutError {
    LayoutError::Object { type_name: std::any::type_name::<T>(), at: p.at, why: Box::new(why) }
}
