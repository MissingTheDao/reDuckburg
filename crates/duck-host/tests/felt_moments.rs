//! Over all recorded plays: every blow that the game's own scripts count is felt, none is felt that they do not count, and the same for whatever
//! throws Donald up and for whoever hits him. And how often each moment is felt in each level, against the numbers that were kept: whoever repairs one
//! kind of moment sees here whether another one was lost by it.
//!
//! `DUCK_FELT=<a folder with plays.txt and expected.txt> cargo test --release -p duck-host --test felt_moments -- --ignored --nocapture`
//!
//! A line of `plays.txt` is `<name> <the disc's Data folder> <a recorded play>`. If the new numbers are right, `DUCK_FELT_KEEP=1` keeps them.

use duck_game::between::Sources;
use duck_game::journey::{first_passage, Journey};
use duck_game::level_start::read_from;
use duck_game::recorded_start;
use duck_game::shocks::Moment;
use duck_host::record::Play;
use duck_seam::Game;
use osp_engine::ai::mind::What;
use osp_engine::world::World;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// By play, level and moment.
type Counts = BTreeMap<String, usize>;

/// What the game counts, against what is felt. Written apart from `shocks`, from the scripts: variable 31 of Donald is 0 while he strikes, 3 is how he
/// shall go up (a head -36, trampolines more), and 34 becomes 1 when a hit makes him angry.
#[derive(Default)]
struct Columns {
    struck: BTreeMap<usize, usize>,
    last_blow: Option<usize>,
    last_bounce: Option<usize>,
    /// He goes up in the same step, or in the next one.
    throw: Option<(usize, i32)>,
    last_hit: Option<usize>,
    temper: i32,
    /// Counted by the game and felt; blows, throws, hits.
    both: [usize; 3],
    wrong: Vec<String>,
}

impl Columns {
    fn look(&mut self, place: &str, step: usize, world: &World, felt: &[Moment]) {
        let is_recent = move |last: Option<usize>, steps: usize| last.is_some_and(|l| step - l <= steps);
        let number = |at: usize| {
            let hero = world.actor_id(world.play.hero?);
            world.actors[hero.index()].brain.as_ref()?.mind.as_ref()?.variables.get(at)?.value(world).ok()?.as_integer().ok()
        };
        let (Some(strikes), Some(temper)) = (number(31).map(|n| n == 0), number(34)) else { return };
        let is_blow = felt.iter().any(|m| matches!(m, Moment::Blow | Moment::HeavyBlow | Moment::Breaks));
        let is_bounce = felt.contains(&Moment::Bounce);
        if is_bounce {
            self.last_bounce = Some(step);
        }
        if let Some((at, to)) = self.throw.take_if(|t| t.0 < step) {
            if self.last_bounce.is_none_or(|bounce| bounce + 2 < at) {
                self.wrong.push(format!("{place}, step {at}: thrown up by {to}, and not felt"));
            }
        }
        for deed in &world.minds.deeds {
            match deed.what {
                What::Finds { variable: 31, is: 0 } => {
                    let before = self.struck.insert(deed.by.index(), step);
                    if before.is_none_or(|before| step - before > 11) {
                        self.last_blow = Some(step);
                        self.both[0] += 1;
                        if !is_blow && !is_bounce {
                            self.wrong.push(format!("{place}, step {step}: a blow that is not felt"));
                        }
                    }
                }
                What::Sets { variable: 3, to } if to <= -36 => {
                    self.both[1] += 1;
                    self.throw = Some((step, to));
                }
                _ => {}
            }
        }
        if felt.iter().any(|m| matches!(m, Moment::Blow | Moment::HeavyBlow)) && strikes && temper == 0 && !is_recent(self.last_blow, 30) {
            self.wrong.push(format!("{place}, step {step}: a blow into the air is felt"));
        }
        if felt.contains(&Moment::Hit) {
            self.last_hit = Some(step);
        }
        // Whoever is thrown by a hit gets angry as he lands.
        if temper == 1 && self.temper != 1 {
            self.both[2] += 1;
            if !is_recent(self.last_hit, 180) {
                self.wrong.push(format!("{place}, step {step}: he is hit, and it is not felt"));
            }
        }
        self.temper = temper;
    }
}

fn felt_in(name: &str, data: &Path, play: &Path) -> (Counts, Columns) {
    let play = Play::parse(&std::fs::read_to_string(play).unwrap()).unwrap();
    let (data, films) = (data.to_path_buf(), data.parent().unwrap().join("Donald"));
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let sources = Sources {
        data: Box::new(move |path| read_from(&data, path)),
        films: Box::new(move |path| read_from(&films, path)),
        textures,
        speech: "english".into(),
    };
    let start = recorded_start::read(&play.head).expect("how the play started");
    let seed = play.value("seed").expect("a seed").parse().unwrap();
    let mut game = Journey::begin(play.value("level").expect("a level"), first_passage(seed), start, sources).unwrap();
    let (mut counts, mut before, mut columns) = (Counts::new(), vec![], Columns::default());
    for (step, cause) in play.steps.iter().enumerate() {
        let ends = game.step(cause).end;
        let now = game.moments().to_vec();
        // What goes on for several steps counts as one.
        for moment in now.iter().filter(|m| !before.contains(*m)) {
            *counts.entry(format!("{name} {} {moment:?}", game.name())).or_default() += 1;
        }
        if let Some(level) = game.level() {
            columns.look(&format!("{name} {}", game.name()), step + 1, level.stage().world(), &now);
        } else {
            // Somebody else has the number then.
            columns.struck.clear();
        }
        before = now;
        if ends {
            break;
        }
    }
    (counts, columns)
}

#[test]
#[ignore = "needs the disc and recorded plays"]
fn no_kind_of_moment_is_lost() {
    let folder = PathBuf::from(std::env::var("DUCK_FELT").expect("DUCK_FELT"));
    let plays = std::fs::read_to_string(folder.join("plays.txt")).unwrap();
    let plays: Vec<Vec<&str>> = plays.lines().filter(|l| !l.is_empty()).map(|l| l.split(' ').collect()).collect();
    assert!(!plays.is_empty(), "no play");
    let (mut now, mut both, mut wrong) = (Counts::new(), [0; 3], vec![]);
    // The processor is not only for this.
    for some in plays.chunks(5) {
        std::thread::scope(|scope| {
            let all: Vec<_> = some.iter().map(|p| scope.spawn(|| felt_in(p[0], Path::new(p[1]), Path::new(p[2])))).collect();
            for one in all {
                let (counts, columns) = one.join().expect("a play that runs to its end");
                now.extend(counts);
                wrong.extend(columns.wrong);
                both.iter_mut().zip(columns.both).for_each(|(all, more)| *all += more);
            }
        });
    }
    println!("the game counts {} blows, {} throws and {} hits", both[0], both[1], both[2]);
    wrong.iter().for_each(|w| println!("{w}"));
    assert!(both.iter().all(|&n| n > 0), "nothing was counted");
    assert!(wrong.is_empty(), "{} times the game and the hand disagree", wrong.len());
    let kept = folder.join("expected.txt");
    if std::env::var_os("DUCK_FELT_KEEP").is_some() {
        let text: String = now.iter().map(|(what, count)| format!("{what} {count}\n")).collect();
        std::fs::write(&kept, text).unwrap();
        return println!("kept: {} kinds, {} moments", now.len(), now.values().sum::<usize>());
    }
    let expected: Counts = std::fs::read_to_string(&kept).unwrap().lines().filter_map(|l| l.rsplit_once(' ')).map(|(what, count)| (what.into(), count.parse().unwrap())).collect();
    assert!(!expected.is_empty(), "nothing was kept to compare with");
    let of = |counts: &Counts, what: &String| counts.get(what).copied().unwrap_or(0);
    let mut all: Vec<_> = now.keys().chain(expected.keys()).collect();
    all.sort();
    all.dedup();
    let other: Vec<_> = all.into_iter().filter(|w| of(&now, w) != of(&expected, w)).collect();
    other.iter().for_each(|w| println!("{w}: {} before, {} now", of(&expected, w), of(&now, w)));
    println!("{} moments in {} plays", now.values().sum::<usize>(), plays.len());
    assert!(other.is_empty(), "{} kinds are felt more or less often than before", other.len());
}
