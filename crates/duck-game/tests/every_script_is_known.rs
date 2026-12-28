//! Every node of every script of all 27 levels is known to our machine: none gives [`ScriptError::Unknown`]. `DUCK_DATA` names the disc's
//! data folder.
//!
//! The scripts of the models that actors are made from while a level runs are among them. They hang at no node of the scene, so whoever
//! looks for scripts in the scene misses them, the bomb of the boss in the city among them.
//!
//! Each kind of node is tried once in each level: with the arguments that stand behind it in its script, and alone. What else goes wrong
//! does not matter here, as the actor is not the one that the script was written for.
//!
//! The effects that scripts start are looked at in the same way.

use duck_formats::description::Description;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::ai::{Code, Machine, Node, Op, ScriptError, Value};
use osp_engine::sound::Bank;
use osp_engine::steps::Script;
use osp_engine::voice::VoiceReport;
use osp_engine::world::World;
use osp_image::Id;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

/// What our machine has to know by its number. The others are values.
fn number(op: Op) -> Option<(&'static str, u32)> {
    Some(match op {
        Op::Keyword(n) => ("keyword", n),
        Op::Condition(n) => ("condition", n),
        Op::Operator(n) => ("operator", n),
        Op::Function(n) => ("function", n),
        Op::Procedure(n) => ("procedure", n),
        Op::Action(n) => ("action", n),
        Op::Field(n) => ("field", n),
        _ => return None,
    })
}

/// The node at `at` and all that belongs to it.
fn with_arguments(code: &Code, at: usize) -> Vec<Node> {
    let depth = code.nodes[at].depth;
    let rest = code.nodes[at + 1..].iter().take_while(|n| n.depth > depth);
    std::iter::once(&code.nodes[at]).chain(rest).copied().collect()
}

/// The numbers of the effects that a script starts. All scripts name them outright.
fn effects_of(code: &Code) -> impl Iterator<Item = u32> + '_ {
    const START_EFFECT: Op = Op::Procedure(504);
    code.nodes.windows(2).filter(|pair| pair[0].op == START_EFFECT).map(|pair| match pair[1].op {
        Op::Literal(Value::Integer(n)) => n as u32,
        other => panic!("an effect by {other:?}"),
    })
}

/// What our machine does not know of these nodes.
fn unknown(world: &World, nodes: Vec<Node>) -> Option<Op> {
    let me = world.actor_ids().find(|a| world.actors[a.index()].standard.as_ref().is_some_and(|s| s.number == 0))?;
    let mut world = world.clone();
    let here = Id::new(world.minds.codes.len() as u32);
    world.minds.codes.push(Code { nodes: nodes.into_iter().chain([Node { op: Op::End, depth: 0 }]).collect() });
    let ran = catch_unwind(AssertUnwindSafe(|| Machine::new(&mut world, me, Script::Intelligence).eval_in(here, 0)));
    match ran {
        // The end of the script where an argument should be: that comes from asking a node alone.
        Ok(Err(ScriptError::Unknown(Op::End))) => None,
        Ok(Err(ScriptError::Unknown(op))) => Some(op),
        _ => None,
    }
}

#[test]
#[ignore = "needs the disc's files"]
fn every_node_of_every_script_is_known() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    assert_eq!(names.len(), 27);
    let (mut missing, mut all) = (BTreeMap::<String, BTreeSet<String>>::new(), BTreeSet::new());
    let mut scripts = 0;
    let mut effects = BTreeSet::new();
    for name in &names {
        let start = open(name, steady_random(), |path| read_from(&data, path)).unwrap();
        let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap();
        // The program's first statements want a level that is under way.
        (0..3).for_each(|_| _ = stage.step(16, &StepInput::default(), &VoiceReport::default()));
        let world = stage.world();
        scripts += world.minds.codes.len();
        let mut here = BTreeSet::new();
        // An effect by a number that is not known would get a picture that stands in for it, and no script would stop.
        let mut tried = world.clone();
        for number in world.minds.codes.iter().flat_map(effects_of) {
            effects.insert(number);
            tried.start_effect(number, [0.0; 3], [0.5; 3], None, 1.0);
        }
        for (what, number) in tried.minds.unknown.keys() {
            missing.entry(format!("{what} {number}")).or_default().insert(name.clone());
        }
        for code in &world.minds.codes {
            for at in 0..code.nodes.len() {
                let Some(kind) = number(code.nodes[at].op).filter(|kind| here.insert(*kind)) else { continue };
                all.insert(kind);
                for op in [with_arguments(code, at), vec![code.nodes[at]]].into_iter().filter_map(|nodes| unknown(world, nodes)) {
                    missing.entry(format!("{op:?}")).or_default().insert(name.clone());
                }
            }
        }
    }
    println!("effects that scripts start: {effects:?}");
    assert!([9, 33, 46, 47].iter().all(|n| effects.contains(n)), "the scripts of the models are missing");
    println!("{scripts} scripts with {} kinds of nodes; not known: {missing:?}", all.len());
    // Only the model of the bomb uses this one: it says that the models' scripts are among those looked at.
    assert!(all.contains(&("procedure", 270)), "the scripts of the models are missing");
    assert!(missing.is_empty(), "our machine does not know {missing:?}");
}
