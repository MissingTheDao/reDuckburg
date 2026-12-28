//! The way into the four chases, by keys alone: from the house through the machine to a world, to the nephew who stands on the fifth plate, and past
//! him into the level once all twelve toys are there. Without them he stays. `DUCK_DATA` names the disc's data folder.

use duck_game::level_start::{open, read_from};
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::ai::mind::Mind;
use osp_engine::ai::variables::Variable;
use osp_engine::math::Vec3;
use osp_engine::session::Destination;
use osp_engine::sound::Bank;
use osp_engine::voice::VoiceReport;
use osp_engine::world::{Actor, World};
use osp_image::Id;
use std::ops::RangeInclusive;
use std::path::PathBuf;

/// Who keeps what was reached, in every level: a list of numbers, each with 32 marks; and which clothes Donald has.
const KEEPER: u32 = 2;
const MARKS: usize = 4;
const CLOTHES: usize = 11;
/// The space bar.
const ACTION: u8 = 57;
const WAYS: [&[u8]; 8] = [&[200], &[208], &[203], &[205], &[200, 203], &[200, 205], &[208, 203], &[208, 205]];
/// As the map is told of a player who has loaded a game.
const LOADED: [u8; 2] = [17, 7];

struct World_ {
    chase: &'static str,
    /// Numbers of actors: the machine in the house, the plate, the nephew on it.
    machine: u32,
    plate: u32,
    nephew: u32,
    /// Marks: the world is open, its toys, and the nephew has gone for good.
    open: Option<usize>,
    toys: RangeInclusive<usize>,
    /// What the levels set besides: all three toys of each of the four, and all of the four.
    all_of_a_level: RangeInclusive<usize>,
    all: usize,
    gone: usize,
}

const WORLDS: [World_; 4] = [
    World_ { chase: "forest_chase", machine: 14, plate: 26, nephew: 45, open: None, toys: 49..=60, all_of_a_level: 97..=100, all: 114, gone: 144 },
    World_ { chase: "city_chase", machine: 15, plate: 31, nephew: 56, open: Some(6), toys: 61..=72, all_of_a_level: 101..=104, all: 115, gone: 145 },
    World_ { chase: "Haunted_3_4", machine: 16, plate: 36, nephew: 54, open: Some(12), toys: 73..=84, all_of_a_level: 105..=108, all: 116, gone: 146 },
    World_ { chase: "inca_4_4", machine: 17, plate: 41, nephew: 55, open: Some(18), toys: 85..=96, all_of_a_level: 109..=112, all: 117, gone: 147 },
];

fn of_number(w: &World, number: u32) -> Id<Actor> {
    let is_it = |a: &Actor| a.standard.as_ref().is_some_and(|s| s.number == number);
    Id::new(w.actors.iter().position(is_it).expect("an actor of this number") as u32)
}

fn mind_mut(w: &mut World, number: u32) -> &mut Mind {
    let id = of_number(w, number);
    w.actors[id.index()].brain.as_mut().unwrap().mind.as_mut().unwrap()
}

fn has_mark(w: &World, n: usize) -> bool {
    let mind = w.actors[of_number(w, KEEPER).index()].brain.as_ref().unwrap().mind.as_ref().unwrap();
    let Variable::Array(all) = &mind.variables[MARKS] else { panic!("no list of marks") };
    let Variable::Integer(word) = all[(n - 1) / 32] else { panic!("other marks") };
    word as u32 >> ((n - 1) % 32) & 1 != 0
}

fn set_mark(w: &mut World, n: usize) {
    let Variable::Array(all) = &mut mind_mut(w, KEEPER).variables[MARKS] else { panic!("no list of marks") };
    let Variable::Integer(word) = &mut all[(n - 1) / 32] else { panic!("other marks") };
    *word |= 1 << ((n - 1) % 32);
}

fn beside(a: Vec3, b: Vec3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

struct Map {
    stage: Stage,
    said: Vec<String>,
}

impl Map {
    fn begin(marks: impl IntoIterator<Item = usize>) -> Self {
        let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
        let start = open("MapMonde", steady_random(), |path| read_from(&data, path)).unwrap();
        let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap();
        let w = stage.world_mut();
        w.session.notes = LOADED;
        marks.into_iter().for_each(|m| set_mark(w, m));
        mind_mut(w, KEEPER).variables[CLOTHES] = Variable::Integer(1);
        Self { stage, said: vec![] }
    }

    fn world(&self) -> &World {
        self.stage.world()
    }

    fn step(&mut self, keys: &[u8]) {
        let mut input = StepInput::default();
        keys.iter().for_each(|k| input.press_key(*k));
        self.stage.step(16, &input, &VoiceReport::default());
        let w = self.stage.world();
        for line in w.effects.lines.iter().filter(|l| l.opacity > 0).filter_map(|l| l.text) {
            let text = String::from_utf8_lossy(&w.effects.texts[line.index()].0).into_owned();
            if !self.said.contains(&text) {
                self.said.push(text);
            }
        }
    }

    fn place(&self, number: u32) -> Vec3 {
        let w = self.world();
        let node = w.actors[of_number(w, number).index()].standard.as_ref().unwrap().node.unwrap();
        w.transforms[w.nodes[node.index()].to_world.unwrap().index()].position
    }

    fn donald(&self) -> Vec3 {
        let w = self.world();
        w.transforms[w.nodes[w.play.hero.unwrap().index()].to_world.unwrap().index()].position
    }

    /// Runs there: at every turn of a quarter second the way that leads nearest is taken. Says how near he got.
    fn run_to(&mut self, to: Vec3, near: f32) -> f32 {
        for _ in 0..240 {
            let now = beside(self.donald(), to);
            if now < near || self.left_for().is_some() {
                break;
            }
            let before = self.stage.world().clone();
            let said = self.said.clone();
            let short = if now < 3.0 { 5 } else { 15 };
            let after = |map: &mut Self, way: usize| {
                (0..short).for_each(|_| map.step(WAYS[way]));
                let far = beside(map.donald(), to);
                map.stage.go_back_to(&before);
                far
            };
            let all: Vec<f32> = (0..WAYS.len()).map(|w| after(self, w)).collect();
            self.said = said;
            let best = (0..WAYS.len()).min_by(|a, b| all[*a].total_cmp(&all[*b])).unwrap();
            (0..short).for_each(|_| self.step(WAYS[best]));
        }
        beside(self.donald(), to)
    }

    fn press(&mut self) {
        (0..12).for_each(|_| self.step(&[]));
        (0..3).for_each(|_| self.step(&[ACTION]));
    }

    /// Somebody reads what is said, and goes on with the key.
    fn read_on(&mut self, steps: usize) {
        (0..steps).for_each(|step| self.step(if step % 90 < 3 && step > 90 { &[ACTION] } else { &[] }));
    }

    fn left_for(&self) -> Option<String> {
        match &self.world().session.departure.as_ref()?.to {
            Destination::Level(name) => Some(String::from_utf8_lossy(name).into_owned()),
            other => Some(format!("{other:?}")),
        }
    }

    /// From the house to the plates of a world.
    fn into_the_world(&mut self, world: &World_) {
        (0..400).for_each(|_| self.step(&[]));
        let machine = self.place(world.machine);
        let near = self.run_to(machine, 1.0);
        println!("  before machine {}: {near:.1} from it, at {:.1?}", world.machine, self.donald());
        self.press();
        let plate = self.place(world.plate);
        for _ in 0..1500 {
            self.step(&[]);
            if beside(self.donald(), plate) < 40.0 {
                break;
            }
        }
        // He falls out of the machine there.
        (0..300).for_each(|_| self.step(&[]));
        assert!(beside(self.donald(), plate) < 40.0, "{}: the machine did not take him: {:?}", world.chase, self.donald());
    }
}

/// The marks of so many toys.
fn marks_of(world: &World_, toys: usize) -> Vec<usize> {
    let mut all: Vec<usize> = world.toys.clone().take(toys).collect();
    all.extend(world.all_of_a_level.clone().take(toys / 3));
    all.extend((toys == 12).then_some(world.all));
    all
}

/// Everything before this world is done, the toys of the earlier ones, too.
fn marks_before(n: usize) -> Vec<usize> {
    let mut all: Vec<usize> = (1..=6 * n).collect();
    all.extend([113, 118, 139]);
    all.extend(WORLDS[..n].iter().flat_map(|w| marks_of(w, 12).into_iter().chain([w.gone])));
    all.extend(WORLDS[n].open);
    all.sort_unstable();
    all.dedup();
    all
}

#[test]
#[ignore = "needs the disc"]
fn the_nephew_lets_donald_pass_with_all_toys_and_not_without() {
    let mut failed = vec![];
    for (n, world) in WORLDS.iter().enumerate() {
        for toys in [0, 11, 12] {
            println!("{} with {toys} toys", world.chase);
            let mut map = Map::begin(marks_before(n).into_iter().chain(marks_of(world, toys)));
            map.into_the_world(world);
            map.said.clear();
            let nephew = map.place(world.nephew);
            let plate = map.place(world.plate);
            let near = map.run_to(nephew, 1.6);
            println!("  at the nephew: {near:.1} from him");
            map.press();
            map.read_on(1500);
            println!("  said first: {:?}", map.said);
            // The first time in all he explains the lights. Then one can speak to him again.
            map.said.clear();
            map.press();
            map.read_on(1500);
            println!("  said then: {:?}", map.said);
            let gone = map.place(world.nephew);
            let near = map.run_to(plate, 0.6);
            map.press();
            (0..400).any(|_| {
                map.step(&[]);
                map.left_for().is_some()
            });
            let left = map.left_for();
            println!("  on the plate: {near:.1} from its middle, leaves for {left:?}; the nephew went {:.1}; mark {}: {}; stopped {:?}", beside(nephew, gone), world.gone, has_mark(map.world(), world.gone), map.stage.stopped());
            let is_right = match toys {
                12 => left.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(world.chase)) && has_mark(map.world(), world.gone),
                _ => left.is_none() && !has_mark(map.world(), world.gone),
            };
            if !is_right || !map.stage.stopped().is_empty() || map.said.is_empty() {
                failed.push((world.chase, toys));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
