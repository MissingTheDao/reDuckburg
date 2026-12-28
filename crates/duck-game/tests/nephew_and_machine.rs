//! What waits on the map for who comes back: the nephew with new clothes, once every second goal of the first world is reached, and
//! the machine that leads to the world. Made together with the original's own course of it.

use duck_game::level_start::{open, read_from};
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::ai::mind::Mind;
use osp_engine::ai::variables::Variable;
use osp_engine::math::Vec3;
use osp_engine::sound::Bank;
use osp_engine::voice::VoiceReport;
use osp_engine::world::{Actor, World};
use osp_image::Id;
use std::path::PathBuf;

/// Who keeps what was reached, in every level: a list of numbers, each with 32 marks; and which clothes Donald has.
const KEEPER: u32 = 2;
const MARKS: usize = 4;
const CLOTHES: usize = 11;
const NEPHEW: u32 = 57;
/// Set by the map when all second goals are reached, and when the clothes were given.
const ALL_REACHED: usize = 140;
const CLOTHES_GIVEN: usize = 148;
/// The machine to the first world, and which of its variables says where Donald stands for it.
const MACHINE: u32 = 14;
const STAND: usize = 1;
/// Where he is once it has him.
const INSIDE: Vec3 = [-32.5, 27.9, 0.0];
/// The space bar, and the arrow up.
const ACTION: u8 = 57;
const AHEAD: u8 = 200;

/// The places the player may come from, as the map is told.
const FROM_TRAIL: [u8; 2] = [1, 1];
const LOADED: [u8; 2] = [17, 7];
/// The first world with its first goals; and with the second ones, too.
const FIRST_GOALS: [usize; 7] = [1, 2, 3, 4, 113, 118, 139];
const SECOND_GOALS: [usize; 11] = [1, 2, 3, 4, 113, 118, 139, 123, 124, 125, 126];
/// The chase is done and the toys are given.
const AFTER_THE_CHASE: [usize; 9] = [1, 2, 3, 4, 5, 113, 118, 139, 144];

fn of_number(w: &World, number: u32) -> Id<Actor> {
    let is_it = |a: &Actor| a.standard.as_ref().is_some_and(|s| s.number == number);
    Id::new(w.actors.iter().position(is_it).expect("an actor of this number") as u32)
}

fn mind(w: &World, number: u32) -> &Mind {
    w.actors[of_number(w, number).index()].brain.as_ref().unwrap().mind.as_ref().unwrap()
}

fn mind_mut(w: &mut World, number: u32) -> &mut Mind {
    let id = of_number(w, number);
    w.actors[id.index()].brain.as_mut().unwrap().mind.as_mut().unwrap()
}

fn has_mark(w: &World, n: usize) -> bool {
    let Variable::Array(all) = &mind(w, KEEPER).variables[MARKS] else { panic!("no list of marks") };
    let Variable::Integer(word) = all[(n - 1) / 32] else { panic!("other marks") };
    word as u32 >> ((n - 1) % 32) & 1 != 0
}

fn set_mark(w: &mut World, n: usize) {
    let Variable::Array(all) = &mut mind_mut(w, KEEPER).variables[MARKS] else { panic!("no list of marks") };
    let Variable::Integer(word) = &mut all[(n - 1) / 32] else { panic!("other marks") };
    *word |= 1 << ((n - 1) % 32);
}

fn far(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

struct Map(Stage);

impl Map {
    fn begin(marks: &[usize], from: [u8; 2]) -> Self {
        let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
        let start = open("MapMonde", steady_random(), |path| read_from(&data, path)).unwrap();
        let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap();
        let w = stage.world_mut();
        w.session.notes = from;
        marks.iter().for_each(|m| set_mark(w, *m));
        mind_mut(w, KEEPER).variables[CLOTHES] = Variable::Integer(1);
        Self(stage)
    }

    fn world(&self) -> &World {
        self.0.world()
    }

    fn step(&mut self, key: Option<u8>) {
        let mut input = StepInput::default();
        key.into_iter().for_each(|k| input.press_key(k));
        self.0.step(16, &input, &VoiceReport::default());
    }

    /// Somebody reads what is said, and goes on with the key. Whether the nephew was seen.
    fn read_on(&mut self, steps: usize) -> bool {
        (0..steps).fold(false, |seen, step| {
            self.step((step > 200 && step % 60 < 3).then_some(ACTION));
            seen | self.nephew_is_there()
        })
    }

    fn nephew_is_there(&self) -> bool {
        const SHOWN: u8 = 4;
        let w = self.world();
        let node = w.actors[of_number(w, NEPHEW).index()].standard.as_ref().unwrap().node;
        node.is_some_and(|n| w.nodes[n.index()].parent != w.asleep && w.standard(n).flags & SHOWN != 0)
    }

    fn clothes(&self) -> &Variable {
        &mind(self.world(), KEEPER).variables[CLOTHES]
    }

    fn donald(&self) -> Vec3 {
        let w = self.world();
        w.transforms[w.nodes[w.play.hero.unwrap().index()].to_world.unwrap().index()].position
    }

    /// Onto the machine's plate, and the key. Whether the nephew was seen on the way.
    fn into_the_machine(&mut self) -> bool {
        let w = self.0.world_mut();
        let Variable::Point(Some(plate)) = mind(w, MACHINE).variables[STAND] else { panic!("no place for the machine") };
        let [x, y, z] = w.position_of(plate);
        w.place_body(w.play.hero.unwrap(), [x, y, z + 0.5]);
        (0..1500).fold(false, |seen, step| {
            self.step((120..123).contains(&step).then_some(ACTION));
            seen | self.nephew_is_there()
        })
    }

    fn end(self) {
        let stopped = self.0.stopped();
        assert!(stopped.is_empty(), "{stopped:?}");
    }
}

#[test]
#[ignore = "needs the disc"]
fn the_nephew_brings_clothes_when_all_second_goals_are_reached() {
    let mut map = Map::begin(&SECOND_GOALS, FROM_TRAIL);
    assert!(map.read_on(4000), "he comes");
    assert!(has_mark(map.world(), ALL_REACHED) && has_mark(map.world(), CLOTHES_GIVEN));
    assert_eq!(map.clothes(), &Variable::Integer(2));
    assert!(!map.nephew_is_there(), "he has gone again");
    let before = map.donald();
    (0..120).for_each(|_| map.step(Some(AHEAD)));
    assert!(far(before, map.donald()) > 2.0, "Donald is held after the scene: {before:?} {:?}", map.donald());
    map.into_the_machine();
    assert!(far(map.donald(), INSIDE) < 1.0, "{:?}", map.donald());
    assert_eq!(map.clothes(), &Variable::Integer(2), "they stay on");
    map.end();
}

#[test]
#[ignore = "needs the disc"]
fn without_them_he_does_not_come_and_the_machine_works() {
    for (marks, from, is_all) in [(&FIRST_GOALS[..], FROM_TRAIL, false), (&SECOND_GOALS, LOADED, true)] {
        let mut map = Map::begin(marks, from);
        assert!(!map.read_on(4000), "{marks:?} {from:?}");
        assert_eq!((has_mark(map.world(), ALL_REACHED), has_mark(map.world(), CLOTHES_GIVEN)), (is_all, false), "{marks:?} {from:?}");
        assert!(!map.into_the_machine());
        assert!(far(map.donald(), INSIDE) < 1.0, "{:?}", map.donald());
        assert_eq!(map.clothes(), &Variable::Integer(1));
        map.end();
    }
}

#[test]
#[ignore = "needs the disc"]
fn after_the_chase_he_waits_at_the_machine() {
    let mut map = Map::begin(&AFTER_THE_CHASE, LOADED);
    assert!(!map.read_on(4000));
    assert!(map.into_the_machine());
    assert!(far(map.donald(), INSIDE) < 1.0, "{:?}", map.donald());
    map.end();
}
