//! A level as its files give it, before its first step.

use crate::animations::Tables;
use crate::figures::fill_limb_pool;
use crate::sounds::bank_file;
use crate::stage::Shot;
use duck_formats::bytes;
use duck_formats::description::{section, Description, Value};
use duck_formats::level::{Level, Moves, Source};
use duck_formats::level_files::{sound_slots, Globals};
use duck_formats::level_tables::{Kind, LevelTables};
use duck_formats::pointers::PointerTable;
use duck_formats::snapshot::Snapshot;
use osp_engine::controls::Controls;
use osp_engine::effects::read_alphabets;
use osp_engine::progress::Passage;
use osp_engine::random::Random;
use osp_engine::scene::SceneNode;
use osp_engine::session::Session;
use osp_engine::sound::{Dice, EventId};
use osp_engine::transform::Transform;
use osp_engine::world::{Actor, Clock, World};
use osp_image::{Id, Image, ImageError, LayoutError, Link, OrigLayout, Region, RegionKind};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum StartError {
    /// The host could not give this file.
    File(String),
    /// The file is damaged or of an unknown kind.
    Content(String, bytes::Error),
    Layout(LayoutError),
    UnknownLevel(String),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(why) => f.write_str(why),
            Self::Content(file, why) => write!(f, "{file}: {why}"),
            Self::Layout(why) => write!(f, "the level's image: {why}"),
            Self::UnknownLevel(name) => write!(f, "the game has no level {name}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<LayoutError> for StartError {
    fn from(why: LayoutError) -> Self {
        Self::Layout(why)
    }
}

impl From<ImageError> for StartError {
    fn from(why: ImageError) -> Self {
        Self::Layout(why.into())
    }
}

/// The engine's variables in a file, one after the other.
pub struct Variables<'a> {
    path: String,
    cursor: Globals<'a>,
}

impl<'a> Variables<'a> {
    fn new(path: String, data: &'a [u8], pointers: &'a PointerTable, moves: &'a Moves) -> Result<Self, StartError> {
        match Globals::new(data, pointers, moves) {
            Ok(cursor) => Ok(Self { path, cursor }),
            Err(why) => Err(StartError::Content(path, why)),
        }
    }

    /// An error at this place of the file.
    pub fn fail(&self, what: &str) -> StartError {
        StartError::Content(self.path.clone(), bytes::Error::new(self.cursor.position(), what))
    }

    pub fn value(&mut self) -> Result<u32, StartError> {
        let value = self.cursor.value().map_err(|why| StartError::Content(self.path.clone(), why))?;
        Ok(value.bits)
    }

    pub fn skip(&mut self, count: usize) -> Result<(), StartError> {
        (0..count).try_for_each(|_| self.value().map(drop))
    }

    pub fn plain(&mut self, size: usize) -> Result<&'a [u8], StartError> {
        self.cursor.plain(size).map_err(|why| StartError::Content(self.path.clone(), why))
    }

    /// Fails unless everything was read.
    pub fn finish(&self) -> Result<(), StartError> {
        self.cursor.finish().map_err(|why| StartError::Content(self.path.clone(), why))
    }
}

/// A level as its files have it. [`Stage`](crate::stage::Stage) makes it run.
pub struct LevelStart {
    /// As the game's own list writes it.
    pub name: String,
    pub world: World,
    pub image: Image,
    pub link: Link,
    /// Actors that go from level to level, and the scene node of each that is in this one.
    pub shared: Vec<Option<Id<SceneNode>>>,
    /// Where they enter this level.
    pub entries: Vec<(Id<SceneNode>, Transform)>,
    /// The scene node of the actor that the player moves.
    pub hero: Option<Id<SceneNode>>,
    /// The root of the scene, and what it stands at.
    pub scene: Option<(Id<SceneNode>, Id<Transform>)>,
    /// Address of the surface behind everything; 0 if the level has none.
    pub backdrop: u32,
    /// All sound events that the level can ask for.
    pub events: Vec<EventId>,
    /// The music it begins with.
    pub music: Option<EventId>,
}

/// The names of all levels, in the order of the game's list.
pub fn level_names(game: &Description) -> Vec<String> {
    let names = game.find(section::LEVELS, 0x1F).filter_map(|values| match values {
        [Value::Text(name)] => Some(name.clone()),
        _ => None,
    });
    names.collect()
}

/// What the authors, too, left where no sound is.
const NO_EVENT: u32 = u32::MAX;

pub fn bank_of(event: EventId) -> u32 {
    event.0 >> 16
}

/// The banks of sounds that the settings of the game or of a level load.
pub fn loaded_banks(settings: &Description) -> BTreeSet<u32> {
    const SEVERAL: u32 = 0x5D;
    const ONE: u32 = 0x5E;
    let values = [SEVERAL, ONE].into_iter().flat_map(|code| settings.find(section::SOUND_BANKS, code)).flatten();
    let number = |value: &Value| match value {
        Value::Number(n) => Some(*n),
        _ => None,
    };
    values.filter_map(number).collect()
}

/// The large files that a level and, if it is wanted, the picture before it are made of, in the order in which they are read. Not the single
/// streams of its sounds: only its events know them. What is not there is left out.
pub fn files_of(folder: &Path, level: &str, with_picture: bool) -> Vec<PathBuf> {
    let own = |end: &str| format!("World/Levels/{level}/{level}.{end}");
    let banks = |path: &str| read_from(folder, path).ok().and_then(|data| Some(loaded_banks(&Description::parse(&data).ok()?))).unwrap_or_default();
    let banks: BTreeSet<_> = banks("Game.dsb").into_iter().chain(banks(&own("dsb"))).collect();
    let picture = with_picture.then_some("Vignette.cnt");
    let shared = picture.into_iter().chain(["World/Levels/Fix.sna", "World/Levels/LEVELS0.DAT"]).map(String::from);
    let names = shared.chain(["sna", "gpt", "snd"].map(own)).chain(banks.into_iter().map(bank_file));
    names.filter_map(|path| find_in(folder, &path).ok()).collect()
}

/// A file of the game's data folder by its path below it, without regard to upper and lower case.
pub fn read_from(folder: &Path, path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(find_in(folder, path)?).map_err(|e| format!("{path}: {e}"))
}

/// Where [`read_from`] finds it.
pub fn find_in(folder: &Path, path: &str) -> Result<PathBuf, String> {
    let mut at = folder.to_path_buf();
    for name in path.split('/') {
        let entries = std::fs::read_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        let mut paths = entries.filter_map(|e| Some(e.ok()?.path()));
        let same = |p: &PathBuf| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name));
        at = paths.find(same).ok_or_else(|| format!("{path} not found"))?;
    }
    Ok(at)
}

/// Reads a level. `read` gives a file by its path below the game's data folder, without regard to upper and lower case.
pub fn open(
    level: &str,
    random: Random,
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<LevelStart, StartError> {
    let mut file = |path: String| -> Result<(String, Vec<u8>), StartError> {
        let data = read(&path).map_err(StartError::File)?;
        Ok((path, data))
    };
    fn parsed<T>(path: &str, result: bytes::Result<T>) -> Result<T, StartError> {
        result.map_err(|why| StartError::Content(path.into(), why))
    }

    let (path, data) = file("Game.dsb".into())?;
    let game = parsed(&path, Description::parse(&data))?;
    let shared_banks = loaded_banks(&game);
    let names = level_names(&game);
    let number = names.iter().position(|n| n.eq_ignore_ascii_case(level));
    let name = number.map(|n| names[n].clone()).unwrap_or_default();
    let number = number.and_then(|n| u8::try_from(n).ok()).ok_or_else(|| StartError::UnknownLevel(level.into()))?;

    let (path, data) = file("World/Levels/Fix.sna".into())?;
    let shared = parsed(&path, Snapshot::parse(&data))?;
    let (path, data) = file("World/Levels/FIX.rtb".into())?;
    let shared_pointers = parsed(&path, PointerTable::parse(&data))?;
    let (tables_path, data) = file("World/Levels/LEVELS0.DAT".into())?;
    let tables = parsed(&tables_path, LevelTables::parse(&data))?;
    let pointers = parsed(&tables_path, tables.table(number, Kind::Image))?;
    let global_pointers = parsed(&tables_path, tables.table(number, Kind::Globals))?;
    let sound_pointers = parsed(&tables_path, tables.table(number, Kind::Sounds))?;
    let (image_path, data) = file(format!("World/Levels/{level}/{level}.sna"))?;
    let own = parsed(&image_path, Snapshot::parse(&data))?;
    let shared = Source { snapshot: &shared, pointers: &shared_pointers };
    let mut built = parsed(&image_path, Level::build(shared, Some(Source { snapshot: &own, pointers: &pointers })))?;

    let (path, data) = file("World/Levels/FIX.rtp".into())?;
    let shared_global_pointers = parsed(&path, PointerTable::parse(&data))?;
    let (path, data) = file("World/Levels/Fix.gpt".into())?;
    let mut tables = Tables::read(&mut Variables::new(path, &data, &shared_global_pointers, &built.shared_moves)?)?;

    let (path, data) = file(format!("World/Levels/{level}/{level}.dsb"))?;
    let mut level_banks = loaded_banks(&parsed(&path, Description::parse(&data))?);
    level_banks.extend(&shared_banks);

    // The game writes the addresses of loaded sound events to these places; here they get the events' numbers. The files
    // have addresses there from the game that saved the level. What is in no loaded bank stays silent. The shared events are
    // looked up when the program starts, before any level brings its banks, and never again.
    let (path, data) = file("World/Levels/FIX.rts".into())?;
    let shared_sound_pointers = parsed(&path, PointerTable::parse(&data))?;
    let mut events = vec![];
    for (path, pointers, moves, banks) in [
        ("World/Levels/Fix.snd".to_string(), &shared_sound_pointers, &built.shared_moves, &shared_banks),
        (format!("World/Levels/{level}/{level}.snd"), &sound_pointers, &built.level_moves, &level_banks),
    ] {
        let (path, data) = file(path)?;
        for slot in parsed(&path, sound_slots(&data, pointers, moves))? {
            let event = EventId(slot.event);
            let is_loaded = banks.contains(&bank_of(event));
            let there = if is_loaded { slot.event } else { NO_EVENT };
            built.image.write(slot.address, there.to_le_bytes())?;
            events.extend(is_loaded.then_some(event));
        }
    }

    let (path, data) = file(format!("World/Levels/{level}/{level}.gpt"))?;
    let mut globals = Variables::new(path, &data, &global_pointers, &built.level_moves)?;
    let mut world = World::empty(Clock::default(), random);
    let image = &mut built.image;
    // Blocks that the game fills while it runs. No file has them, but figures point to counters in there, which are set
    // when the figure begins.
    for room in &built.missing {
        let size = (room.last - room.base) as usize + 1;
        let region = Region { base: room.base, kind: RegionKind::LevelBlock, name: format!("empty {}", room.block), bytes: vec![0; size] };
        image.add_region(region)?;
    }
    let shared_nodes = bring_shared_actors(image, || globals.value())?;
    let [everything, loose, asleep, sectors] = [(); 4].map(|()| globals.value());
    // One more root, then the table of actors: how many can be made while the level runs, and their nodes.
    globals.skip(1)?;
    let pool_size = globals.value()?;
    globals.skip(3)?;
    let pool = globals.value()?;
    globals.skip(2)?;
    let has_backdrop = globals.value()? != 0;
    // The actors that others are made from, as the end of their list; then families and other lists.
    globals.skip(1)?;
    let last_model = globals.value()?;
    globals.skip(4 + 0x24 / 4)?;
    // The engine's own state has the list of actors that are always awake.
    globals.skip(0x1ec / 4)?;
    let companion = globals.value()?;
    globals.skip((0xc34 - 0x1ec) / 4 - 1 + 1)?;
    let hero = globals.value()?;
    let listener = globals.value()?;
    let backdrop = globals.value()?;
    let backdrop = if has_backdrop { u32::from_le_bytes(image.read(backdrop)?) } else { 0 };
    // Something of the shadows: five values and ten pairs.
    globals.skip(5 + 2 * 10 + 1)?;
    tables.add(image, &mut globals)?;
    // The figure whose parts are the letters, and something of the menus.
    let letters = globals.value()?;
    globals.skip(1)?;
    let has_music = globals.value()? as u8 != 0;
    let music = Some(EventId(globals.value()?)).filter(|e| has_music && level_banks.contains(&bank_of(*e)));
    events.extend(music);
    globals.finish()?;
    world.figures.bank = tables.bank(image)?;

    let mut link = Link::new();
    tables.link_joints(&mut link);
    let everything = link.id::<SceneNode>(everything?);
    world.loose = link.id(loose?);
    world.asleep = link.id(asleep?);
    world.sector_root = link.id(sectors?);
    let mut element = companion;
    while element != 0 {
        let [node, next] = <[u32; 2]>::from_image(&built.image, element, &mut link)?;
        world.companions.extend(link.id::<SceneNode>(node));
        element = next;
    }
    element = last_model;
    while element != 0 {
        let [_, before, _, _, model] = <[u32; 5]>::from_image(&built.image, element, &mut link)?;
        world.models.extend(link.id::<Actor>(model));
        element = before;
    }
    world.models.reverse();
    for i in 0..pool_size {
        world.pool.extend(link.id::<SceneNode>(pool + SceneNode::SIZE * i));
        world.makers.push(None);
    }
    world.play.listener = link.id(listener);
    let mut entries = vec![];
    for (at, entry) in shared_nodes.iter().flatten() {
        entries.extend(link.id::<SceneNode>(*at).map(|node| (node, *entry)));
    }
    let shared = shared_nodes.iter().map(|s| link.id(s.as_ref()?.0)).collect::<Vec<_>>();
    let hero = link.id(hero);
    world.load(&built.image, &mut link)?;
    world.read_texts(&built.image, tables.languages, tables.common_texts, &mut link)?;
    world.effects.alphabets = read_alphabets(&built.image, letters, &mut link)?;
    world.bindings = Controls::read(&built.image, tables.controls, world.controls.len(), &mut link)?;
    world.load(&built.image, &mut link)?;
    world.restart_controls();
    for (node, entry) in &entries {
        if let Some(place) = world.nodes[node.index()].to_parent {
            world.transforms[place.index()] = *entry;
        }
    }
    fill_limb_pool(&mut world);
    let origin = Id::new(world.transforms.len() as u32);
    world.transforms.push(Transform::default());
    if let Some(root) = everything {
        world.begin_scene_update();
        world.update_tree(root, origin);
    }
    let scene = everything.map(|root| (root, origin));
    Ok(LevelStart { name, world, image: built.image, link, shared, entries, hero, backdrop, scene, events, music })
}

impl LevelStart {
    /// What a player brings along who begins with this level and its numbers of chance: nothing, and all sounds at their loudest.
    pub fn first_passage(&self) -> Passage {
        let random = self.world.random.clone();
        // The original's random sounds begin with whatever the menus left behind.
        Passage { to: None, session: Session::default(), random, dice: Dice(1), volumes: [u8::MAX; 2], stick: Default::default(), held: Default::default(), smoothed: [0.0; 2] }
    }

    /// The first place of the camera that feeds the main view. Scripts often change its angle in the first step.
    pub fn first_shot(&self) -> Option<Shot> {
        const MAIN_VIEW: u32 = 1;
        self.entries.iter().find_map(|(node, place)| {
            let camera = self.world.actors[self.world.actor_id(*node).index()].camera.as_ref()?;
            let feeds = camera.initial.on != 0 && camera.initial.view == MAIN_VIEW;
            feeds.then_some(Shot { place: *place, opening: camera.initial.focal_length })
        })
    }
}

/// The shared actors stand somewhere else in every level. The level brings their places and their neighbours in the scene,
/// which are written into the image. Gives the address of each one's node and its place; `None` for one that this level does not
/// use.
fn bring_shared_actors(
    image: &mut Image,
    mut next: impl FnMut() -> Result<u32, StartError>,
) -> Result<Vec<Option<(u32, Transform)>>, StartError> {
    const FIGURE: u32 = 0x00;
    const FIGURE_ENTRY: u32 = 0x18;
    const STANDARD: u32 = 0x04;
    const STANDARD_NODE: u32 = 0x0c;
    const FIGURE_PLACE: u32 = 0x70;
    const NODE_CONTENT: u32 = 0x04;
    const NODE_TO_WORLD: u32 = 0x24;
    /// Flags, opacity, next, previous, parent: in the order of the file.
    const NODE_FIELDS: [u32; 5] = [0x30, 0x38, 0x14, 0x18, 0x1c];

    let word = |image: &Image, at: u32| image.read(at).map(u32::from_le_bytes);
    let count = next()?;
    let mut nodes = vec![];
    for _ in 0..count {
        let actor = next()?;
        let standard = word(image, actor + STANDARD)?;
        if standard == 0 || word(image, standard + STANDARD_NODE)? == 0 {
            nodes.push(None);
            continue;
        }
        let node = next()?;
        let actor = word(image, node + NODE_CONTENT)?;
        let [figure, standard] = [word(image, actor + FIGURE)?, word(image, actor + STANDARD)?];
        image.write(standard + STANDARD_NODE, node.to_le_bytes())?;
        let place: [u8; 4] = image.read(node + NODE_TO_WORLD)?;
        image.write(figure + FIGURE_PLACE, place)?;
        for offset in (0..Transform::SIZE).step_by(4) {
            image.write(figure + FIGURE_ENTRY + offset, next()?.to_le_bytes())?;
        }
        for field in NODE_FIELDS {
            image.write(node + field, next()?.to_le_bytes())?;
        }
        nodes.push(Some((node, Transform::from_image(image, figure + FIGURE_ENTRY, &mut Link::new())?)));
    }
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_actor_gets_its_place_from_the_level() {
        const BASE: u32 = 0x1000;
        let [actor, unused, figure, standard, node, place] = [0x0, 0x40, 0x100, 0x300, 0x400, 0x500].map(|x| BASE + x);
        let mut image = Image::new();
        let bytes = vec![0; 0x600];
        image.add_region(Region { base: BASE, kind: RegionKind::Other, name: String::new(), bytes }).unwrap();
        let mut put = |at: u32, v: u32| image.write(at, v.to_le_bytes()).unwrap();
        put(actor, figure);
        put(actor + 4, standard);
        // The node it had when the shared data was saved.
        put(standard + 0xc, 0xdead);
        put(node, 2);
        put(node + 4, actor);
        put(node + 0x24, place);

        let mut file = vec![2, actor, node];
        let place_words = |i: u32| if i == 0 { 3 } else { 1000 + i };
        file.extend((0..Transform::SIZE / 4).map(place_words));
        file.extend([0x14, 255f32.to_bits(), 71, 72, 73]);
        file.push(unused);
        let mut file = file.into_iter();
        let nodes = bring_shared_actors(&mut image, || Ok(file.next().expect("not read past the end"))).unwrap();
        assert_eq!(file.next(), None);
        assert_eq!(nodes.iter().map(|n| n.map(|(at, _)| at)).collect::<Vec<_>>(), [Some(node), None]);
        assert_eq!(nodes[0].unwrap().1.position[0].to_bits(), 1001);
        let word = |at: u32| u32::from_le_bytes(image.read(at).unwrap());
        assert_eq!([word(standard + 0xc), word(figure + 0x70)], [node, place]);
        assert_eq!([word(figure + 0x18), word(figure + 0x18 + Transform::SIZE - 4)], [3, 1021]);
        assert_eq!([0x30, 0x38, 0x14, 0x18, 0x1c].map(|o| word(node + o)), [0x14, 255f32.to_bits(), 71, 72, 73]);
    }
}
