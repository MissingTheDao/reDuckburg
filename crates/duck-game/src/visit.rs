//! A level that runs, seen by its own camera while the player steers Donald, or by a visitor who flies around, for looking at levels.

use crate::extra_lines::plates::{self, PlatesPage};
use crate::extra_lines::{self, ExtraLines, Heard};
use crate::own_saves::Sign;
use crate::looked_at;
use crate::pickups;
use crate::button_hint::ButtonHint;
use crate::own_suns::own_sun;
use crate::prompts;
use crate::screen_page;
use crate::level_start::{LevelStart, StartError};
use crate::stage::{Shot, Stage};
use crate::textures::{signs, textures};
use crate::sounds::LevelSounds;
use crate::between::{cover, draw_backcloth, shade};
use duck_seam::{Assets, Game, MenuWish, OwnMenu, ScreenWish, StepCause, StepInput, Stepped, Texture};
use osp_engine::cast::Cast;
use osp_engine::draw::{DrawList, Fills, TextureId};
use osp_engine::effects::backcloth::Backcloth;
use osp_engine::effects::{Looks, OwnLine, Picture, Prompts, Wish};
use osp_engine::figure_shadows::FigureLights;
use osp_engine::look::{Elapsed, Reader, SurfaceId, Surfaces, TextureName};
use osp_engine::progress::Passage;
use osp_engine::math::{asin, atan2, cross, normalized, sin_cos, Vec3};
use osp_engine::scene::SceneNode;
use osp_engine::seen::Sight;
use osp_engine::session::Moment;
use osp_engine::sides::{sight_to_spare, widest_sight, Sides};
use osp_engine::sound::EventId;
use osp_engine::scenery::{camera, Scenery};
use osp_engine::transform::Transform;
use osp_engine::voice::VoiceCommand;
use osp_engine::world::World;
use osp_image::Id;

/// Where the visitor is and looks: `turn` around the vertical, `lift` above the horizon.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Eye {
    at: Vec3,
    turn: f32,
    lift: f32,
}

impl Eye {
    fn of(place: &Transform) -> Self {
        // A camera looks against its y axis.
        let ahead = place.rotation[1].map(|c| -c);
        Self { at: place.position, turn: atan2(ahead[1].into(), ahead[0].into()) as f32, lift: asin(ahead[2].clamp(-1.0, 1.0).into()) as f32 }
    }

    fn ahead(&self) -> Vec3 {
        let (up, flat) = sin_cos(self.lift.into());
        let (y, x) = sin_cos(self.turn.into());
        [x * flat, y * flat, up]
    }

    fn place(&self) -> Transform {
        let back = self.ahead().map(|c| -c);
        let left = normalized(cross(back, [0.0, 0.0, 1.0]));
        let mut place = Transform::default();
        place.set_rotation([left, back, cross(left, back)]);
        place.set_position(self.at);
        place
    }

    /// The moment between two, `t` of the way.
    fn between(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            at: std::array::from_fn(|i| mix(self.at[i], to.at[i])),
            turn: mix(self.turn, to.turn),
            lift: mix(self.lift, to.lift),
        }
    }
}

pub struct Visit {
    stage: Stage,
    root: Id<SceneNode>,
    scenery: Scenery,
    cast: Cast,
    surfaces: Surfaces,
    /// Where the light on the figures comes from.
    figure_lights: FigureLights,
    /// Which of them are the pictures of effects.
    pictures: Vec<SurfaceId>,
    /// Where its texts name keys.
    prompts: Prompts,
    button_hint: ButtonHint,
    /// The picture of Donald's thoughts.
    cloud: Option<TextureId>,
    /// Until the first step hands them over.
    /// Texture of the picture behind a menu, and the name of that picture.
    cover: TextureId,
    covered_by: Vec<u8>,
    /// Seen behind the menu of a level.
    backcloth: Backcloth,
    /// All that can be heard here.
    events: Vec<EventId>,
    assets: Option<Assets>,
    opening: f32,
    period: f32,
    before: Eye,
    now: Eye,
    /// Turns around by itself, for tests without a player.
    pub tour: bool,
    /// Looks through the level's camera.
    pub own_camera: bool,
    /// What is held all the time for Donald, for tests without a player.
    pub held: Option<StepInput>,
    camera_key_was_down: bool,
    /// Nobody can leave the level's camera.
    follows_only: bool,
    /// Ours in the menu of the game.
    extra_lines: ExtraLines,
    /// Ours on the map.
    plates_page: PlatesPage,
    /// Rooms that only a wide picture shows.
    sides: Sides,
    /// The level, in the game's list.
    name: String,
    /// How many voices have begun.
    pub voices_begun: usize,
}

/// Keys: the arrows and W, A, S, D go; Page up and down rise and sink; Q and E turn, R and F look up and down; Shift is fast;
/// C changes between the visitor's camera and the level's.
mod key {
    pub const AHEAD: [u8; 2] = [200, 17];
    pub const BACK: [u8; 2] = [208, 31];
    pub const LEFT: [u8; 2] = [203, 30];
    pub const RIGHT: [u8; 2] = [205, 32];
    pub const RISE: [u8; 2] = [201, 201];
    pub const SINK: [u8; 2] = [209, 209];
    pub const TURN: [u8; 2] = [16, 18];
    pub const LOOK: [u8; 2] = [33, 19];
    pub const FAST: u8 = 42;
    pub const CAMERA: u8 = 46;
    pub const ESCAPE: u8 = 1;
}

/// Of the first alphabet, up to the last capital letter.
const LETTERS: usize = 0x3b;

impl Visit {
    /// From now on there is only the level's own camera, and all keys but Escape are Donald's.
    pub fn follow_only(&mut self) {
        (self.own_camera, self.follows_only) = (true, true);
    }

    /// The names of all textures, in the order of their numbers in the draw list.
    pub fn textures(&self) -> impl ExactSizeIterator<Item = &TextureName> {
        self.surfaces.textures()
    }

    /// See [`Stage::leave`].
    pub fn leave(&mut self) -> Passage {
        self.stage.leave()
    }

    /// For whoever does not leave it to the first step to hand them over.
    pub fn take_assets(&mut self) -> Option<Assets> {
        self.assets.take()
    }

    /// Name of the picture that a script wants behind its menu, once for each new one: [`Self::cover_with`] takes it.
    pub fn take_cover(&mut self) -> Option<String> {
        let name = self.stage.world().effects.picture_behind.as_ref().filter(|n| **n != self.covered_by)?;
        self.covered_by.clone_from(name);
        Some(String::from_utf8_lossy(name).into_owned())
    }

    /// What a step has to give the host for it.
    pub fn cover_with(&self, picture: Texture) -> (TextureId, Texture) {
        (self.cover, picture)
    }

    /// What has to be loaded again when the player chooses another language.
    pub fn events(&self) -> &[EventId] {
        &self.events
    }

    /// See [`Stage::world_mut`].
    pub fn world_mut(&mut self) -> &mut World {
        self.stage.world_mut()
    }

    /// See [`Stage::set_clock`].
    pub fn set_clock(&mut self, now: Moment, can_write: bool) {
        self.stage.set_clock(now, can_write);
    }

    /// See [`Stage::take_screen_wish`].
    pub fn take_screen_wish(&mut self, input: &StepInput) -> Option<ScreenWish> {
        self.stage.take_screen_wish(input)
    }

    /// Our lines in the menu, as they are drawn over the game's.
    pub fn own_lines(&self) -> Vec<OwnLine> {
        self.extra_lines.shown(self.stage.world()).map(|(_, own)| own).unwrap_or_default()
    }

    /// A word in the corner.
    pub fn draw_sign(&self, sign: Sign, list: &mut DrawList) {
        let looks = Looks { surfaces: &self.surfaces, of_pictures: &self.pictures };
        let world = self.stage.world();
        world.effects.draw_own_lines(&[extra_lines::sign(sign, world.session.language)], looks, list);
    }

    /// The room of a menu for a page of ours: only what is seen in it, none of the game's words.
    pub fn draw_room(&mut self, blend: f32, list: &mut DrawList) {
        self.draw_scene(blend, list);
    }

    /// Words of ours in the game's letters, over all that the list has so far.
    pub fn draw_words(&self, lines: &[OwnLine], list: &mut DrawList) {
        let looks = Looks { surfaces: &self.surfaces, of_pictures: &self.pictures };
        self.stage.world().effects.draw_own_lines(lines, looks, list);
    }

    /// Whether the game's first alphabet has a picture for each of these letters.
    pub fn has_letters(&self, text: &[u8]) -> bool {
        self.stage.world().effects.has_letters(text)
    }

    /// See [`Game::hear_menu`].
    pub fn hear_menu(&mut self, input: &mut StepInput, menu: &OwnMenu) -> (Option<MenuWish>, Vec<VoiceCommand>) {
        let Heard { wish, moved } = self.extra_lines.hear(self.stage.world(), input, menu);
        (wish, if moved { vec![extra_lines::CURSOR] } else { vec![] })
    }

    /// The same on the map, where the game has no menu but in the house. `can_leave`: nothing is half done there.
    pub fn hear_plates(&mut self, input: &mut StepInput, menu: &OwnMenu, can_leave: bool) -> (Option<MenuWish>, Vec<VoiceCommand>) {
        // The world is only looked at when somebody wants something.
        let can_open = !self.plates_page.is_open() && plates::can_open(self.stage.world());
        let Heard { wish, moved } = self.plates_page.hear(can_open, can_leave, input, menu);
        (wish, if moved { vec![extra_lines::CURSOR] } else { vec![] })
    }

    /// The page on the plates is open: no step is to be made.
    pub fn is_held(&self) -> bool {
        self.plates_page.is_open()
    }

    /// See [`Stage::hear_jump`].
    pub fn hear_jump(&mut self, input: &mut StepInput) {
        self.stage.hear_jump(input);
    }

    /// See [`Stage::take_wanted_screen`].
    pub fn take_wanted_screen(&mut self) -> Option<usize> {
        self.stage.take_wanted_screen()
    }

    /// See [`Stage::go_back_to`].
    pub fn go_back_to(&mut self, then: &World) {
        self.stage.go_back_to(then);
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// `archive` is the content of `Textures.cnt`, `period` the length of one picture of the display in seconds.
    pub fn new(start: LevelStart, archive: &[u8], sounds: LevelSounds, period: f32) -> Result<Self, StartError> {
        let passage = start.first_passage();
        Self::arrive(start, archive, sounds, period, passage, &StepInput::default())
    }

    /// The same for a player who comes from another level.
    pub fn arrive(
        start: LevelStart,
        archive: &[u8],
        sounds: LevelSounds,
        period: f32,
        passage: Passage,
        devices: &StepInput,
    ) -> Result<Self, StartError> {
        let missing = |what: &str| StartError::File(format!("the level has no {what}"));
        let Shot { place, opening } = start.first_shot().ok_or_else(|| missing("camera"))?;
        let mut start = start;
        let root = start.world.sector_root.ok_or_else(|| missing("sectors"))?;
        let mut reader = Reader::new(&start.image, &mut start.link);
        let mut scenery = Scenery::load(&start.world, &mut reader)?;
        if start.backdrop != 0 {
            scenery.backdrop = Some(reader.surface(start.backdrop)?);
        }
        let mut cast = Cast::load(&start.world, &mut reader)?;
        let pictures = (0..start.world.effects.pictures.len() as u32)
            .map(|i| {
                let at = reader.link.addr(Some(Id::<Picture>::new(i)))?;
                reader.surface(at)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let surfaces = reader.surfaces;
        let mut textures = textures(archive, &surfaces)?;
        // A place for the picture behind a menu, which comes when a script asks for it.
        let cover = TextureId(textures.len() as u32);
        textures.push((cover, Texture { width: 1, height: 1, rgba: vec![0, 0, 0, 0xff], key: None }));
        let effects = &start.world.effects;
        let letters = effects.alphabets.iter().take(LETTERS).map(|p| surfaces.texture_of(pictures[(*p)?.index()])).collect();
        let prompts = prompts::of_the_texts(&start.world);
        let assets = Some(Assets { textures, sounds: sounds.samples, letters, signs: signs(&surfaces) });
        let events = start.events.clone();
        let eye = Eye::of(&place);
        let cloud = surfaces.textures().position(|t| t.path.to_ascii_lowercase().ends_with("donald\\prop_cloud.tga")).map(|i| TextureId(i as u32));
        let figure_lights = FigureLights::new(Some(own_sun(&start.name)));
        let name = start.name.clone();
        let stage = Stage::arrive(start, sounds.bank, period, passage, devices).ok_or_else(|| missing("hero"))?;
        cast.show_early(stage.world(), &surfaces, pickups::is_of_one);
        Ok(Self {
            stage,
            root,
            scenery,
            cast,
            surfaces,
            figure_lights,
            pictures,
            prompts,
            cover,
            covered_by: vec![],
            events,
            backcloth: Backcloth::default(),
            assets,
            opening,
            period,
            before: eye,
            now: eye,
            tour: false,
            own_camera: false,
            held: None,
            camera_key_was_down: false,
            follows_only: false,
            voices_begun: 0,
            extra_lines: ExtraLines::default(),
            plates_page: PlatesPage::default(),
            button_hint: ButtonHint::default(),
            cloud,
            sides: Sides::default(),
            name,
        })
    }

    fn follow_figure_lights(&mut self, seconds: f32) {
        let world = self.stage.world();
        let eye = self.stage.shot().map(|shot| shot.place.position);
        if let Some(sector) = eye.and_then(|eye| world.sector_of_view(self.root, eye)) {
            self.figure_lights.step(world, self.scenery.in_sight(sector), seconds);
        }
    }

    /// What the camera sees. Gives the number of its view, or `None` if the camera is nowhere.
    fn draw_scene(&mut self, blend: f32, list: &mut DrawList) -> Option<usize> {
        list.screen = [640.0, 480.0];
        self.stage.show_moment(blend);
        let own = Shot { place: self.before.between(&self.now, blend).place(), opening: self.opening };
        let of_the_game = self.stage.shot().filter(|_| self.own_camera);
        let is_of_the_game = of_the_game.is_some();
        let shot = of_the_game.unwrap_or(own);
        let world = self.stage.world();
        let eye = shot.place.position;
        let sector = if is_of_the_game { world.sector_of_view(self.root, eye) } else { world.find_sector(self.root, eye) }?;
        let camera = camera(&shot.place, shot.opening, list.screen);
        if world.effects.hides_scene {
            draw_backcloth(list, &self.backcloth);
        }
        // The game leaves out what its own camera does not see.
        list.sight = world.view.filter(|_| is_of_the_game && !list.whole_figures).map(|view| Sight::new(&view, &world.window));
        let first = list.views.len();
        let sight = widest_sight(&shot.place, shot.opening);
        let mut besides = vec![];
        if list.filled_sides && is_of_the_game && !world.effects.hides_scene {
            let fills = |room: Id<SceneNode>| looked_at::fills(&self.name, sector.index(), room.index());
            let is_there = |room| fills(room) != Fills::No && self.scenery.reaches_into(world, room, &sight);
            besides.extend(self.sides.look(&self.scenery, sector, eye, is_there).iter().map(|room| (*room, fills(*room))));
        }
        let early = (list.filled_sides && is_of_the_game && !world.effects.hides_scene).then(|| sight_to_spare(&shot.place, shot.opening));
        if let Some(sight) = &early {
            let new = self.cast.newly_waiting(world, self.scenery.in_sight_with(sector, &besides).map(|room| room.sector), sight);
            if !new.is_empty() {
                let looks = self.stage.rehearse(&new);
                self.cast.learn(new.into_iter().zip(looks));
            }
        }
        self.scenery.draw_with(world, &self.surfaces, sector, camera, Some((&besides, &sight)), list);
        let moment = self.stage.moment();
        self.cast.draw_at(world, &self.surfaces, self.scenery.in_sight_with(sector, &besides), Some((&self.figure_lights, moment)), early.as_ref(), list);
        let looks = Looks { surfaces: &self.surfaces, of_pictures: &self.pictures };
        world.effects.draw_particles(looks, 1.0 / self.period, list);
        if let Some(buttons) = list.buttons.filter(|_| list.button_hints && is_of_the_game) {
            self.button_hint.draw(world, buttons.0[Wish::Hit as usize], self.cloud, moment, list);
        }
        // The renderer begins with a black screen, so what lies outside the picture's window is black.
        let window = world.window.rect(list.screen);
        list.views[first..].iter_mut().for_each(|view| view.rect = window);
        Some(first)
    }

    fn go(&mut self, input: &StepInput, seconds: f32) {
        const SPEED: f32 = 8.0;
        const TURN: f32 = 1.6;
        const STEEPEST: f32 = 1.5;
        let any = |keys: [u8; 2]| f32::from(u8::from(keys.iter().any(|k| input.key(*k))));
        let stick = |v: i16| f32::from(v) / 32767.0;
        let mut ahead = any(key::AHEAD) - any(key::BACK);
        let mut aside = any(key::RIGHT) - any(key::LEFT);
        if let Some(pad) = input.pad {
            ahead -= stick(pad.axes[1]);
            aside += stick(pad.axes[0]);
        }
        let [left, right] = key::TURN.map(|k| f32::from(u8::from(input.key(k))));
        let [down, up] = key::LOOK.map(|k| f32::from(u8::from(input.key(k))));
        let turn = left - right - stick(input.camera[0]) + if self.tour { 0.5 } else { 0.0 };
        let lift = up - down - stick(input.camera[1]);

        let way = SPEED * seconds * if input.key(key::FAST) { 4.0 } else { 1.0 };
        let forward = self.now.ahead();
        let (sin, cos) = sin_cos(self.now.turn.into());
        let right = [sin, -cos, 0.0];
        let rise = any(key::RISE) - any(key::SINK);
        for i in 0..3 {
            self.now.at[i] += (forward[i] * ahead + right[i] * aside) * way;
        }
        self.now.at[2] += rise * way;
        self.now.turn += turn * TURN * seconds;
        self.now.lift = (self.now.lift + lift * TURN * seconds).clamp(-STEEPEST, STEEPEST);
    }
}

impl Game for Visit {
    /// Only a journey knows.
    fn is_in_hand(&self) -> bool {
        true
    }

    fn vibration(&self) -> [f32; 2] {
        [0.0; 2]
    }

    fn felt(&self) -> Vec<duck_seam::Felt> {
        vec![]
    }

    fn step(&mut self, cause: &StepCause) -> Stepped {
        self.before = self.now;
        self.period = cause.picture;
        self.stage.note_picture_length(cause.picture);
        // The devices belong to the visitor or to Donald.
        let mut for_donald = StepInput::default();
        if self.own_camera {
            for_donald = self.held.unwrap_or(cause.input);
        } else {
            self.go(&cause.input, cause.step_ms as f32 / 1000.0);
        }
        self.stage.turn_camera(if self.own_camera { f32::from(cause.input.camera[0]) / 32767.0 } else { 0.0 });
        let voices = self.stage.step(cause.step_ms, &for_donald, &cause.voices);
        self.follow_figure_lights(cause.step_ms as f32 / 1000.0);
        let looks = Looks { surfaces: &self.surfaces, of_pictures: &self.pictures };
        let world = self.stage.world();
        let is_told = !world.minds.offers.is_empty() && world.effects.shows_key_to_hit(looks, &self.prompts);
        self.button_hint.step(world, is_told, cause.step_ms as f32 / 1000.0);
        for (picture, slide) in self.stage.take_slides() {
            self.surfaces.slide(self.pictures[picture.index()], slide);
        }
        self.surfaces.advance(Elapsed::new(cause.step_ms, self.period));
        if self.stage.world().effects.hides_scene {
            self.backcloth.advance();
        }
        self.voices_begun += voices.iter().filter(|c| matches!(c, VoiceCommand::Start { .. })).count();
        let is_down = cause.input.key(key::CAMERA);
        self.own_camera ^= is_down && !self.camera_key_was_down && !self.follows_only;
        self.camera_key_was_down = is_down;
        Stepped { voices, assets: self.assets.take(), notes: self.stage.take_notes(), end: cause.input.key(key::ESCAPE), ..Stepped::default() }
    }

    fn draw(&mut self, blend: f32, list: &mut DrawList) {
        if self.draw_scene(blend, list).is_none() {
            return;
        }
        let world = self.stage.world();
        let looks = Looks { surfaces: &self.surfaces, of_pictures: &self.pictures };
        if world.effects.picture_behind.is_some() {
            cover(list, self.cover);
        }
        self.cast.draw_display(world, &self.surfaces, |node| self.stage.sticks(node), list);
        let exchanged = list.screen_state.map(|state| screen_page::exchanged(world, &state)).unwrap_or_default();
        let (gone, own) = self.extra_lines.shown(world).unwrap_or_default();
        let exchanged = [exchanged, gone].concat();
        world.effects.draw_overlay(world.play.is_paused, &exchanged, looks, &self.prompts, list);
        world.effects.draw_own_lines(&own, looks, list);
        if self.plates_page.is_open() {
            shade(list);
            world.effects.draw_own_lines(&self.plates_page.shown(world.session.language), looks, list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eye_stands_like_the_camera_it_came_from() {
        let mut place = Transform::default();
        place.set_position([1.0, 2.0, 3.0]);
        // A camera without a tilt to the side: turned about z, then leaned.
        place.rotate_own([0.0, 0.0, 1.0], 2.0);
        place.rotate_own([1.0, 0.0, 0.0], 0.3);
        let again = Eye::of(&place).place();
        for (a, b) in place.rotation.iter().flatten().zip(again.rotation.iter().flatten()) {
            assert!((a - b).abs() < 1e-5, "{:?} {:?}", place.rotation, again.rotation);
        }
        assert_eq!(again.position, place.position);
    }

    #[test]
    fn half_way_is_in_the_middle() {
        let a = Eye { at: [0.0; 3], turn: 0.0, lift: 0.0 };
        let b = Eye { at: [2.0, 4.0, 6.0], turn: 1.0, lift: -1.0 };
        assert_eq!(a.between(&b, 0.5), Eye { at: [1.0, 2.0, 3.0], turn: 0.5, lift: -0.5 });
        assert_eq!(a.between(&b, 1.0), b);
    }
}
