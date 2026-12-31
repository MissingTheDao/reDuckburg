//! When a pad vibrates. The PC game has nothing for it. On the Dreamcast, with these very levels, a pad vibrates as long as Donald steams with rage; the
//! PlayStation's game of the same name also has hits, blasts and heavy blows near him, and from it come the strengths and times of these. The rest is
//! ours: what his own blows, landings and finds feel like, and a pursuer that comes nearer. Steps, jumps and toys are left out, so that the hand does
//! not go numb.
//!
//! Whom he strikes and what throws him up are told by the game's own scripts: see [`What`]. Sounds only tell what else happens around him.
//!
//! Nothing here changes the game: it only looks at the world and at the sounds that begin, after each step.

use osp_engine::ai::mind::What;
use osp_engine::ai::variables::Variable;
use osp_engine::effects::Impact;
use osp_engine::math::Vec3;
use duck_seam::Stepped;
use osp_engine::voice::{Place, SoundId, VoiceCommand};
use osp_engine::world::{Actor, World};
use osp_image::Id;
use retro_pads::shock::{self, Motors, Shock};

/// Everything that can be felt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Moment {
    /// Somebody hits Donald, or takes a try from him.
    Hit,
    /// He falls into the depths.
    Lost,
    Rage,
    /// His blow lands on somebody.
    Blow,
    /// It does while he rages or nothing can hurt him, or it hits a boss.
    HeavyBlow,
    /// He breaks something.
    Breaks,
    /// Something throws him up: the head of an opponent, a trampoline, an awning.
    Bounce,
    /// It goes on pushing him, as only a trampoline does: the higher, the longer.
    Push,
    /// After a high fall.
    Landing,
    Blast,
    Splinters,
    Stomp,
    /// A magic book, or something he looked for.
    Find,
    /// The pursuer is near.
    Pursuer,
    /// Each of its steps.
    PursuersStep,
    /// It smashes something, or strikes.
    PursuersBlow,
}

/// THE TABLE. Heavy motor, light motor, how many steps it lasts (60 are a second), and how much it fades in each after that.
/// Hit, rage, blast, splinters and stomp are the PlayStation's, and the player found them right: the others go by them.
pub const fn feel(moment: Moment) -> Shock {
    const fn shock(heavy: f32, light: f32, lasts: u32, fades: f32) -> Shock {
        Shock { motors: [heavy, light], lasts, fades }
    }
    match moment {
        Moment::Hit => shock(0.98, 0.0, 30, 1.0),
        Moment::Lost => shock(0.9, 0.3, 40, 0.03),
        Moment::Rage => shock(0.78, 0.0, 1, 1.0),
        Moment::Blow => shock(0.4, 0.8, 6, 0.2),
        Moment::HeavyBlow => shock(0.95, 0.95, 14, 0.1),
        Moment::Breaks => shock(0.35, 0.65, 5, 0.2),
        // Both motors, so that it is felt in the middle of the rage, too.
        Moment::Bounce => shock(0.98, 0.8, 8, 0.25),
        Moment::Push => shock(0.85, 0.0, 2, 0.12),
        // As strong as this from HIGHEST on, and LEAST_LANDING of it from HIGH.
        Moment::Landing => shock(1.0, 0.2, 7, 0.08),
        Moment::Blast => shock(0.98, 0.0, 10, 0.04),
        Moment::Splinters => shock(0.78, 0.0, 10, 0.04),
        Moment::Stomp => shock(0.94, 0.0, 16, 0.04),
        Moment::Find => shock(0.0, 0.5, 5, 0.25),
        // When it is as near as it comes.
        Moment::Pursuer => shock(0.35, 0.0, 1, 0.05),
        Moment::PursuersStep => shock(0.6, 0.0, 5, 0.1),
        Moment::PursuersBlow => shock(0.9, 0.5, 12, 0.06),
    }
}

/// Falls that are felt, in metres. A jump comes down by less than 8.
const HIGH: f32 = 8.5;
const HIGHEST: f32 = 18.0;
const LEAST_LANDING: f32 = 0.4;
/// What is farther away than this is not felt: an estimate of the PlayStation's 5000 in metres.
const REACH: f32 = 25.0;
/// Donald himself is meant, or somebody within his arm's length.
const AT_HIM: f32 = 4.0;

/// What a sound tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Noise {
    SomebodyIsHit,
    SomethingIsHit,
    /// A bomb of the ghost boss, or fire in the temple.
    Bursts,
    /// Something heavy breaks or falls.
    Crash,
    /// Of the one who hunts Donald through the forest.
    HeavyStep,
}

/// How the sounds are recognised: by how many samples they have, and a sum over these. Their numbers differ between the editions of the game.
/// Among all sounds of their levels those below the first two begin at once, low and loud.
const NOISES: [(usize, u64, Noise); 8] = [
    (43108, 0x274c_e74b_038f_3c15, Noise::SomebodyIsHit),
    // A machine.
    (41161, 0xaf9f_0126_5045_f8c0, Noise::SomethingIsHit),
    (20985, 0x8082_1c06_20ee_816c, Noise::SomethingIsHit),
    (5856, 0x53e8_4644_e275_b0f3, Noise::Bursts),
    (8288, 0x9f75_8067_6e5f_d432, Noise::Crash),
    (5434, 0x41c8_4ea5_129e_66ec, Noise::Crash),
    (16579, 0xf8dc_f5d5_bbd6_0bc3, Noise::Crash),
    (8705, 0xa9be_59de_0c3c_3340, Noise::HeavyStep),
];

/// One of those above, if it is one.
fn noise(samples: &[i16]) -> Option<Noise> {
    if !NOISES.iter().any(|n| n.0 == samples.len()) {
        return None;
    }
    let sum = samples.iter().fold(0xcbf2_9ce4_8422_2325, |sum: u64, s| (sum ^ u64::from(*s as u16)).wrapping_mul(0x100_0000_01b3));
    NOISES.iter().find(|n| (n.0, n.1) == (samples.len(), sum)).map(|n| n.2)
}

/// Who hunts Donald in the level of a chase.
struct Pursuer {
    level: &'static str,
    /// Its number there.
    number: u32,
    /// As near as it comes to a player who gets away, and from where on it is felt; both from its middle.
    near: f32,
    far: f32,
}

const PURSUERS: [Pursuer; 4] = [
    Pursuer { level: "forest_chase", number: 55, near: 9.0, far: 17.0 },
    Pursuer { level: "city_chase", number: 90, near: 11.0, far: 14.5 },
    Pursuer { level: "Haunted_3_4", number: 67, near: 13.6, far: 17.0 },
    Pursuer { level: "inca_4_4", number: 90, near: 9.0, far: 16.5 },
];

/// Numbers among Donald's variables. How he shall go up next, written by whoever throws him, too: a head -36 and a trampoline more, upwards negative.
const UPWARDS: usize = 3;
/// 0 as long as his fist, or he himself, would strike somebody.
const STRIKES: usize = 31;
/// What he is about, and his temper.
const DOES: usize = 33;
const TEMPER: usize = 34;
/// Milliseconds since he began to punch; stands still when he is done.
const PUNCH: usize = 66;
const JUMPS: i32 = 11;
const FALLS: i32 = 13;
const HITS_IN_THE_AIR: i32 = 15;
/// A hit has thrown him into the air.
const IS_THROWN: i32 = 29;
/// He has lost a try. He does not steam then, however angry he is.
const IS_OUT: i32 = 30;
const RAGES: i32 = 1;
const CANNOT_BE_HIT: i32 = 3;

/// Written by something he bumps into from below, too, and that is no throw.
const LEAST_THROW: i32 = -36;
/// Whoever was not struck for so many steps is struck again, also without a new punch: the key can be held, and who rages needs none.
const LEAVES: u32 = 10;
/// Whoever is run into by an angry Donald is as near as this. A boss that is struck may be farther away.
const RUNS_INTO: f32 = 6.0;
/// The number, in every level, of the one who keeps its accounts. It looks at Donald's temper for the steam that it draws.
const KEEPER: u32 = 2;
/// The glass before a boss bursts by so many steps later than the blow, at most.
const BURSTS_LATER: u32 = 30;

/// Metres in one step, upwards. Who jumps in the moment he lands does not come down any more; who still does was thrown up by something.
const COMES_DOWN: f32 = -0.05;
/// While he is pushed he goes on as fast as at the beginning, 0.37. A jump of his own, or one from a head, pushes him for 8 or 9 steps, a trampoline for
/// 15 and more: it is known by that.
const IS_PUSHED: f32 = 0.35;
const LONGEST_JUMP: u32 = 9;

/// Donald as he is after a step.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Donald {
    does: i32,
    temper: i32,
    place: Vec3,
    /// Upwards, in the last step.
    speed: f32,
    /// The highest place since he left the ground.
    top: f32,
    /// Something has been throwing him up, and it is no jump of his own.
    thrown: bool,
    /// For how many steps he has gone up as fast as at the beginning of a jump.
    pushed: u32,
    strikes: bool,
    punch: i32,
}

impl Donald {
    fn is_in_the_air(&self) -> bool {
        matches!(self.does, JUMPS | FALLS | HITS_IN_THE_AIR)
    }

    fn steams(&self) -> bool {
        self.temper == RAGES && self.does != IS_OUT
    }

    /// The key was pressed since the step before.
    fn punches_anew(&self, before: &Self) -> bool {
        self.strikes && (!before.strikes || self.punch < before.punch)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Shocks {
    before: Option<Donald>,
    under_way: shock::Shocks<Moment>,
    /// What there was in the last step, and in the one before.
    new: Vec<Moment>,
    old: Vec<Moment>,
    /// Those of the level that say something.
    noises: Vec<(SoundId, Noise)>,
    /// Whom he has struck with this punch, and how many steps ago the game last said so.
    struck: Vec<(Id<Actor>, u32)>,
}

impl Shocks {
    /// After each step of a level.
    pub fn step(&mut self, world: &World, level: &str, stepped: &Stepped) {
        self.old = std::mem::take(&mut self.new);
        if let Some(assets) = &stepped.assets {
            self.noises = assets.sounds.iter().filter_map(|(id, sound)| Some((*id, noise(&sound.samples)?))).collect();
        }
        let play = &world.play;
        let Some(mut now) = donald(world, self.before).filter(|_| !play.is_paused && !play.is_away && !play.begins_again) else {
            *self = Self { noises: std::mem::take(&mut self.noises), ..Self::default() };
            return;
        };
        self.under_way.step();
        let known = |id: SoundId| self.noises.iter().find(|n| n.0 == id).map(|n| n.1);
        let sounds: Vec<(Noise, Vec3)> = stepped.voices.iter().filter_map(begun).filter_map(|(id, at)| Some((known(id)?, at))).collect();
        // Also in the middle of his second jump.
        now.thrown |= now.does == JUMPS && world.minds.deeds.iter().any(|d| matches!(d.what, What::Sets { variable, to } if usize::from(variable) == UPWARDS && to <= LEAST_THROW));
        let before = self.before.replace(now);
        let own = before.map(|before| of_himself(&before, &now)).unwrap_or_default();
        own.into_iter().for_each(|(moment, part)| self.begin(moment, part));
        for (impact, at) in world.impacts() {
            let away = apart(at, now.place);
            match impact {
                Impact::Blast => self.begin_at(Moment::Blast, away),
                Impact::Splinters => self.begin_at(Moment::Splinters, away),
                Impact::Stomp => self.begin_at(Moment::Stomp, away),
                Impact::Shards | Impact::Light if away < AT_HIM => self.begin(Moment::Find, 1.0),
                Impact::Shards | Impact::Brawl | Impact::Light => {}
            }
        }
        let near: Vec<Noise> = sounds.iter().filter(|s| apart(s.1, now.place) < AT_HIM).map(|s| s.0).collect();
        let strikes = self.strikes(world, before.as_ref(), &now);
        // Only a boss is struck from farther away, behind his glass, or with a cloud of dust.
        let is_boss = self.struck.iter().any(|s| s.1 <= BURSTS_LATER) && world.impacts().any(|(impact, at)| match impact {
            Impact::Shards => apart(at, now.place) >= AT_HIM,
            Impact::Brawl => apart(at, now.place) < AT_HIM,
            _ => false,
        });
        if let Some(moment) = of_a_blow(&near, &now, strikes, is_boss) {
            self.begin(moment, 1.0);
        }
        let pursuer = PURSUERS.iter().find(|p| p.level.eq_ignore_ascii_case(level));
        for (noise, at) in &sounds {
            let away = apart(*at, now.place);
            match noise {
                Noise::Bursts => self.begin_at(Moment::Blast, away),
                Noise::Crash => self.begin_at(if pursuer.is_some() { Moment::PursuersBlow } else { Moment::Stomp }, away),
                Noise::SomebodyIsHit | Noise::SomethingIsHit | Noise::HeavyStep => {}
            }
        }
        if let Some(who) = pursuer {
            self.pursue(world, who, now.place, sounds.iter().any(|s| s.0 == Noise::HeavyStep));
        }
    }

    /// Whether somebody was struck in this step, and not only still is. The game has no word for a blow: whoever can be struck asks for himself in
    /// every step whether Donald is near him and strikes, or rages, or cannot be hurt, and does something about it. That is what counts here, whatever he
    /// does.
    fn strikes(&mut self, world: &World, before: Option<&Donald>, now: &Donald) -> bool {
        self.struck.iter_mut().for_each(|s| s.1 += 1);
        if before.is_some_and(|before| now.punches_anew(before)) {
            self.struck.clear();
        }
        let mut is_new = false;
        for deed in &world.minds.deeds {
            let What::Finds { variable, is } = deed.what else { continue };
            let how = (usize::from(variable), is);
            if how != (STRIKES, 0) && !matches!(how, (TEMPER, RAGES | CANNOT_BE_HIT)) {
                continue;
            }
            // Whoever is struck may take himself away at once: then there is only his number among all.
            let standard = world.actors[deed.by.index()].standard.as_ref();
            let place = || Some(world.transforms[world.nodes[standard?.node?.index()].to_world?.index()].position);
            if standard.is_some_and(|s| s.number == KEEPER) || how.0 == TEMPER && !place().is_some_and(|p| apart(p, now.place) < RUNS_INTO) {
                continue;
            }
            match self.struck.iter_mut().find(|s| s.0 == deed.by) {
                Some(known) => {
                    is_new |= known.1 > LEAVES;
                    known.1 = 0;
                }
                None => {
                    self.struck.push((deed.by, 0));
                    is_new = true;
                }
            }
        }
        is_new
    }

    fn pursue(&mut self, world: &World, who: &Pursuer, donald: Vec3, steps: bool) {
        let standard = world.actors.iter().filter_map(|a| a.standard.as_deref()).find(|s| s.number == who.number);
        let place = standard.and_then(|s| world.nodes[s.node?.index()].to_world).map(|t| world.transforms[t.index()].position);
        let Some(place) = place else { return };
        let away = apart(place, donald);
        let nearness = ((who.far - away) / (who.far - who.near)).clamp(0.0, 1.0);
        self.begin(Moment::Pursuer, nearness);
        if steps {
            self.begin(Moment::PursuersStep, nearness);
        }
    }

    fn begin(&mut self, moment: Moment, part: f32) {
        if part > 0.0 {
            self.put(moment, feel(moment).times(part));
        }
    }

    fn begin_at(&mut self, moment: Moment, away: f32) {
        if away < REACH {
            self.put(moment, feel(moment).felt(away, REACH));
        }
    }

    /// What was there in the step before only goes on, and so does the second of many particles of one effect.
    fn put(&mut self, moment: Moment, shock: Shock) {
        let goes_on = matches!(moment, Moment::Rage | Moment::Push | Moment::Pursuer);
        if goes_on || self.new.contains(&moment) || self.old.contains(&moment) {
            self.under_way.begin(moment, shock);
        } else {
            self.under_way.punch(moment, shock);
        }
        if !self.new.contains(&moment) {
            self.new.push(moment);
        }
    }

    pub fn motors(&self) -> Motors {
        self.under_way.motors()
    }

    /// What began in the last step, for whoever counts.
    pub fn new(&self) -> &[Moment] {
        &self.new
    }
}

fn apart(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

fn begun(voice: &VoiceCommand) -> Option<(SoundId, Vec3)> {
    match voice {
        VoiceCommand::Start { sound, params, .. } => match params.place {
            Place::World { pos } => Some((*sound, pos.map(|p| p.to_f32()))),
            Place::Flat { .. } => None,
        },
        _ => None,
    }
}

fn donald(world: &World, before: Option<Donald>) -> Option<Donald> {
    let hero = world.play.hero?;
    let place = world.transforms[world.nodes[hero.index()].to_world?.index()].position;
    let mind = world.actors[world.actor_id(hero).index()].brain.as_ref()?.mind.as_ref()?;
    let number = |at: usize| Variable::value(mind.variables.get(at)?, world).ok()?.as_integer().ok();
    let height = place[2];
    let top = before.filter(Donald::is_in_the_air).map_or(height, |b| b.top.max(height));
    let mut now = Donald { does: number(DOES)?, temper: number(TEMPER)?, place, speed: before.map_or(0.0, |b| height - b.place[2]), top, thrown: false, pushed: 0, strikes: number(STRIKES)? == 0, punch: number(PUNCH)? };
    if let Some(before) = before {
        (now.thrown, now.pushed) = (is_thrown(&before, &now), pushed(&before, &now));
    }
    Some(now)
}

/// His own second jump is another state, so nobody but something below him makes a jump of a fall. Some trampolines let him land first and throw him
/// up from rest: these are known by their sound.
fn is_thrown(before: &Donald, now: &Donald) -> bool {
    let begins = before.does == FALLS && before.speed < COMES_DOWN;
    now.does == JUMPS && (begins || before.thrown && now.speed > IS_PUSHED)
}

fn pushed(before: &Donald, now: &Donald) -> u32 {
    if now.does == JUMPS && now.speed > IS_PUSHED { before.pushed + 1 } else { 0 }
}

/// What can be seen of Donald alone, each with how much of its strength it has.
fn of_himself(before: &Donald, now: &Donald) -> Vec<(Moment, f32)> {
    let begins = |does| now.does == does && before.does != does;
    let mut all = vec![];
    // Some hits do not throw him: then the rage is the first that is seen of them. After a throw it comes as he lands.
    let is_struck = now.steams() && !before.steams() && before.does != IS_THROWN;
    if begins(IS_THROWN) || is_struck || begins(IS_OUT) && before.does != FALLS {
        all.push((Moment::Hit, 1.0));
    } else if begins(IS_OUT) {
        all.push((Moment::Lost, 1.0));
    } else if before.is_in_the_air() && !now.is_in_the_air() {
        let fall = before.top - now.place[2];
        if fall >= HIGH {
            all.push((Moment::Landing, LEAST_LANDING + (1.0 - LEAST_LANDING) * ((fall - HIGH) / (HIGHEST - HIGH)).min(1.0)));
        }
    }
    if now.thrown && !before.thrown {
        all.push((Moment::Bounce, 1.0));
    } else if now.pushed > LONGEST_JUMP {
        all.push((Moment::Push, 1.0));
    }
    if now.steams() {
        all.push((Moment::Rage, 1.0));
    }
    all
}

/// What a blow feels like. Sounds beside him tell what breaks, also without a blow: when he jumps on it.
fn of_a_blow(near: &[Noise], now: &Donald, strikes: bool, is_boss: bool) -> Option<Moment> {
    let hears = |noise| near.contains(&noise);
    // While he strikes only the game says whether he has met somebody.
    let is_somebody = if strikes { !hears(Noise::SomethingIsHit) || hears(Noise::SomebodyIsHit) } else { !now.strikes && hears(Noise::SomebodyIsHit) };
    match () {
        // From somebody's head: that is felt as what throws him up.
        _ if now.thrown => None,
        _ if is_boss => Some(Moment::HeavyBlow),
        _ if is_somebody && (now.steams() || now.temper == CANNOT_BE_HIT) => Some(Moment::HeavyBlow),
        _ if is_somebody => Some(Moment::Blow),
        _ if hears(Noise::SomethingIsHit) => Some(Moment::Breaks),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNS: Donald = Donald { does: 2, temper: 0, place: [0.0; 3], speed: 0.0, top: 0.0, thrown: false, pushed: 0, strikes: false, punch: 0 };

    fn seen(before: &Donald, now: &Donald) -> Vec<Moment> {
        of_himself(before, now).into_iter().map(|m| m.0).collect()
    }

    #[test]
    fn a_hit_is_felt_once() {
        let thrown = Donald { does: IS_THROWN, ..RUNS };
        let lands = Donald { does: 28, temper: RAGES, ..RUNS };
        assert_eq!(seen(&RUNS, &thrown), [Moment::Hit]);
        assert_eq!(seen(&thrown, &thrown), []);
        assert_eq!(seen(&thrown, &lands), [Moment::Rage], "it is still the same hit");
        assert_eq!(seen(&RUNS, &lands), [Moment::Hit, Moment::Rage], "one that did not throw him");
        assert_eq!(seen(&RUNS, &Donald { does: IS_OUT, ..RUNS }), [Moment::Hit]);
        assert_eq!(seen(&Donald { does: FALLS, top: 30.0, ..RUNS }, &Donald { does: IS_OUT, ..RUNS }), [Moment::Lost]);
    }

    #[test]
    fn only_high_falls_are_felt_and_higher_ones_more() {
        let part = |top: f32| of_himself(&Donald { does: FALLS, top, ..RUNS }, &RUNS).first().map(|m| m.1);
        assert_eq!([part(7.9), part(HIGH), part(HIGHEST), part(99.0)], [None, Some(LEAST_LANDING), Some(1.0), Some(1.0)]);
        assert!(part(12.0) > part(10.0));
    }

    /// What is felt of a jump that begins after a fall with this speed, and then goes up with 0.37 for so many steps.
    fn felt_of(fall: f32, steps: u32) -> Vec<Moment> {
        let mut before = Donald { does: FALLS, speed: fall, ..RUNS };
        let mut all = vec![];
        for step in 0..30 {
            let mut now = Donald { does: JUMPS, speed: if step < steps { 0.367 } else { 0.3 }, ..RUNS };
            (now.thrown, now.pushed) = (is_thrown(&before, &now), pushed(&before, &now));
            all.extend(seen(&before, &now));
            before = now;
        }
        all
    }

    #[test]
    fn whatever_throws_him_up_is_felt_and_a_trampoline_longer() {
        assert_eq!([felt_of(-0.35, 8), felt_of(-0.35, 9)], [[Moment::Bounce]; 2], "heads");
        assert_eq!(felt_of(-0.25, 17), [vec![Moment::Bounce], vec![Moment::Push; 8]].concat());
        assert_eq!(felt_of(0.0, 8), [], "he jumps himself in the moment he lands");
        assert_eq!(felt_of(0.0, 12), [Moment::Push; 3], "nobody jumps like that: something unknown pushes him");
    }

    #[test]
    fn a_blow_is_what_the_game_counts_and_sounds_tell_what_breaks() {
        let both = [Noise::SomethingIsHit, Noise::SomebodyIsHit];
        let punches = Donald { strikes: true, ..RUNS };
        let angry = Donald { temper: CANNOT_BE_HIT, ..punches };
        assert_eq!(of_a_blow(&[], &punches, true, false), Some(Moment::Blow), "also without any sound");
        assert_eq!(of_a_blow(&both, &punches, true, false), Some(Moment::Blow));
        assert_eq!(of_a_blow(&both[..1], &punches, true, false), Some(Moment::Breaks));
        assert_eq!(of_a_blow(&[], &punches, true, true), Some(Moment::HeavyBlow));
        assert_eq!(of_a_blow(&both, &angry, true, false), Some(Moment::HeavyBlow));
        assert_eq!(of_a_blow(&both[1..], &punches, false, false), None, "into the air, and somebody else is heard");
        assert_eq!(of_a_blow(&both, &Donald { does: JUMPS, thrown: true, ..punches }, true, false), None);
        assert_eq!(of_a_blow(&both, &RUNS, false, false), Some(Moment::Blow), "he jumps on it");
        assert_eq!(of_a_blow(&[Noise::Bursts], &RUNS, false, false), None);
    }
}
