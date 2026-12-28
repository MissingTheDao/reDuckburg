//! The nodes that the limbs of a level's figures are made of.

use osp_engine::limbs::LimbPool;
use osp_engine::scene::SceneNode;
use osp_engine::transform::Transform;
use osp_engine::world::{Content, World};
use osp_image::Id;

/// Limbs of all awake actors together, and one more node for when they are used up.
const LIMBS: usize = 0x200;

/// Makes the nodes for limbs. Nothing hangs at them yet.
pub fn fill_limb_pool(world: &mut World) {
    let nodes = (0..=LIMBS).map(|_| {
        let [to_parent, to_world] = [(); 2].map(|()| {
            world.transforms.push(Transform::default());
            Some(Id::new(world.transforms.len() as u32 - 1))
        });
        world.nodes.push(SceneNode {
            content: Content::NOTHING,
            first_child: None,
            last_child: None,
            child_count: 0,
            next: None,
            previous: None,
            parent: None,
            to_parent,
            to_world,
            updated: u32::MAX - 1,
            drawing: u32::MAX,
            flags: 0,
            bounds: None,
            opacity: 255.0,
        });
        Id::new(world.nodes.len() as u32 - 1)
    });
    let nodes = nodes.collect();
    world.limb_pool = LimbPool { nodes, is_used: vec![false; LIMBS], next: 0, count: 0 };
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::random::Random;
    use osp_engine::world::Clock;

    #[test]
    fn every_limb_has_places_of_its_own() {
        let mut world = World::empty(Clock::default(), Random::new(vec![0]));
        world.transforms.push(Transform::default());
        fill_limb_pool(&mut world);
        assert_eq!((world.limb_pool.nodes.len(), world.limb_pool.is_used.len()), (LIMBS + 1, LIMBS));
        let places = world.nodes.iter().flat_map(|n| [n.to_parent, n.to_world]).map(|t| t.unwrap().index());
        assert!(places.eq(1..=2 * (LIMBS + 1)));
        assert!(world.limb_pool.nodes.iter().enumerate().all(|(i, n)| n.index() == i));
    }
}
