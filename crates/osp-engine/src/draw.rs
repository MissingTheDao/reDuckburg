//! What the engine hands to the renderer: one [`DrawList`] per picture.
//!
//! The engine animates and lights; the renderer transforms, clips and blends. World geometry stays in object space, so
//! resolution, aspect and picture rate are the renderer's choice. Blending between two steps happens before the list is
//! built: a list always describes one moment.

use crate::math::Vec3;
use crate::scene::SceneNode;
use crate::seen::Sight;
use osp_image::Id;

/// Row-major 3x4 matrix: `out[r] = m[r][0]*x + m[r][1]*y + m[r][2]*z + m[r][3]`.
pub type Mat34 = [[f32; 4]; 3];

pub const IDENTITY: Mat34 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

pub fn transform(m: &Mat34, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// A texture of the loaded level, as numbered by the level loader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub u32);

/// Colours are straight (not premultiplied) and in the original's output space: no gamma step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba8(pub [u8; 4]);

impl Rgba8 {
    pub const WHITE: Self = Self([255; 4]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Object space for [`Space::World`], viewport pixels of the original in x and y for [`Space::Screen`].
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    /// Lit colour; alpha is the opacity.
    pub color: Rgba8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// x right, y down the picture after projection, z into the picture.
    pub world_to_view: Mat34,
    /// Pixels per unit at view depth 1 in the original's viewport: `px = x / z * scale[0] + center[0]`.
    pub scale: [f32; 2],
    pub center: [f32; 2],
    pub near: f32,
}

/// Fog by view depth. The density goes in a straight line through its values at `near` and `far`: on below `near` until it
/// reaches 0, and not beyond `far`, where it stays at `density[1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub near: f32,
    pub far: f32,
    /// 0 = clear, 1 = only fog, at `near` and at `far`.
    pub density: [f32; 2],
    pub color: [f32; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Drawn at once, in list order.
    #[default]
    Opaque,
    /// Drawn at once; texels under the alpha limit are left out.
    Cutout,
    /// `src * a + dst * (1 - a)`, sorted.
    Alpha,
    /// `texel * texel's alpha + dst`: neither light nor opacity counts. Sorted, never fogged.
    Add,
}

impl Blend {
    pub fn is_sorted(self) -> bool {
        matches!(self, Self::Alpha | Self::Add)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cull {
    #[default]
    None,
    /// Leave out triangles that turn clockwise on the picture.
    Clockwise,
    CounterClockwise,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Material {
    pub texture: Option<TextureId>,
    pub blend: Blend,
    pub cull: Cull,
    pub wrap: [Wrap; 2],
    /// Texels in the texture's key colour are left out.
    pub color_key: bool,
    pub depth_test: bool,
    pub depth_write: bool,
    /// Number in [`DrawList::fogs`]: every room has its own, and one picture can show several.
    pub fog: Option<u8>,
    /// Pulled towards the eye so that it wins against the surface it lies on (shadows, decals).
    pub decal: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            texture: None,
            blend: Blend::Opaque,
            cull: Cull::None,
            wrap: [Wrap::Repeat; 2],
            color_key: false,
            depth_test: true,
            depth_write: true,
            fog: None,
            decal: false,
        }
    }
}

/// How something on the display goes along with the edges of a wide picture, see [`DrawList::edge`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sticks {
    /// As a whole, by so much.
    Whole(f32),
    /// Each of its parts by where that part is: up to this place, in hundredths of the original's screen, along with the left edge, at the
    /// right end of that screen and beyond along with the right one, and evenly between them.
    ByPart { left_until: f32 },
}

impl Sticks {
    /// For a part whose middle is at a place, in hundredths from the left.
    pub fn at(self, place: f32) -> f32 {
        match self {
            Self::Whole(edge) => edge,
            Self::ByPart { left_until } => ((place - left_until) / (100.0 - left_until)).clamp(0.0, 1.0) * 2.0 - 1.0,
        }
    }
}

/// How the picture is shown now, for the page of the menu that says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenState {
    /// Width and height that are drawn.
    pub size: [u32; 2],
    /// By itself as large as the window.
    pub is_automatic: bool,
    pub is_fullscreen: bool,
    /// In the shape of the window, not in the original's.
    pub is_wide: bool,
}

/// Which edge a screen item keeps its distance from when the picture is wider than the original's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Anchor {
    Left,
    #[default]
    Center,
    Right,
    /// Covers the whole picture (fades, backdrops).
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    World { object_to_world: Mat34 },
    /// Faces the viewer: `pos.xy` is an offset in view space from `center`, a point in the world.
    Billboard { center: [f32; 3] },
    /// `depth` is a view depth; 0 lies in front of everything.
    Screen { anchor: Anchor, depth: f32 },
}

/// A picture that stands for a button in a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonPicture {
    pub texture: TextureId,
    /// As a part of its height.
    pub width: f32,
}

/// In the order of [`crate::effects::Wish::ALL`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buttons(pub [ButtonPicture; 4]);

/// What fills a view shows only where the rest leaves it empty, and never hides anything solid of that, however near it is. So the game's own picture
/// stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fills {
    /// It is of the game's own picture.
    #[default]
    No,
    Everywhere,
    /// Not in the middle of a wide picture, as wide as the original's.
    Beside,
    /// Does not fill at all: it hides others and is hidden like everything of the game's own picture. But the game does not show it yet, so it is there in a
    /// picture wider than the original's only. There it is whole: kept out of the middle, it would be cut off at the edge of that and vanish behind it.
    OwnIfWide,
}

impl Fills {
    /// Stands among what the game shows, and not behind all of it.
    pub fn is_own(self) -> bool {
        matches!(self, Self::No | Self::OwnIfWide)
    }
}

/// Parts of the plates that take one from place to place, below their glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatePart {
    /// The dark ground. It is always there.
    Ground,
    /// It turns while the plate is open. What stands over it stands over a hole.
    Vortex,
}

/// One run of triangles with one material.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub space: Space,
    pub material: Material,
    /// Range in [`DrawList::indices`]; a multiple of 3.
    pub indices: std::ops::Range<u32>,
    /// See [`DrawList::edge`].
    pub edge: f32,
    /// Shadows of figures fall on it.
    pub takes_shadows: bool,
    /// The round spots of figures can lie on it, see [`crate::spots`].
    pub is_ground: bool,
    /// What of a plate it is, if any: see [`crate::spots`].
    pub plate: Option<PlatePart>,
    /// If it is sorted: after everything whose farthest corner is at this view depth or beyond it, wherever its own corners are.
    pub sorts_after: Option<f32>,
    /// Whether it only shows where nothing solid of the others is.
    pub fills: Fills,
}

/// Somebody who throws a shadow in their own shape.
#[derive(Clone, Debug, PartialEq)]
pub struct FigureShadow {
    pub view: usize,
    /// The items of that view that the figure is made of.
    pub items: std::ops::Range<usize>,
    /// The way to the light, of length 1.
    pub to_light: Vec3,
    /// How much light the shadow takes away: 1 is all.
    pub dark: f32,
    /// Drawn finer than those of the others.
    pub is_main: bool,
}

/// One camera's picture in one rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// Left, top, width, height in the original's screen pixels.
    pub rect: [f32; 4],
    pub camera: Camera,
    /// Colour to clear to; `None` keeps what earlier views drew. Depth is cleared for every view.
    pub clear: Option<Rgba8>,
    /// Order matters: opaque items are drawn in this order, and it breaks ties between sorted ones.
    pub items: Vec<Item>,
}

/// The renderer draws `views` in order. Within a view it draws the unsorted items first, then the triangles of the sorted
/// ones from far to near; triangles of equal depth step are drawn last-added first, like the original. What fills comes after
/// the rest in both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    /// Size of the original's screen that `rect` and screen items refer to.
    pub screen: [f32; 2],
    pub views: Vec<View>,
    pub fogs: Vec<Fog>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// For what is pushed from now on: how far it goes along with the edge when the picture is wider than the original's. 0: it stays in
    /// the middle, -1: it keeps its distance from the left edge, 1: from the right one.
    pub edge: f32,
    /// What the host has to say on the page of the graphics; `None` leaves the game's own words there.
    pub screen_state: Option<ScreenState>,
    /// The widest shape (width by height) that there is something to see in, where that is less than any window may have.
    pub widest: Option<f32>,
    /// A wish of the host: things of which only a part reaches into the picture are drawn even if the game leaves them out.
    pub whole_figures: bool,
    /// How far the bar before a level has grown, as a share of 1. `None`: as far as the level is read.
    pub loading: Option<f32>,
    /// How dark the picture before a level is, from 0, as it is, to 1, black.
    pub loading_darkness: f32,
    /// Another one: particles from the first picture of a level on. The game only notes the time for them there, and shows none.
    pub early_particles: bool,
    /// Another one: rooms at the sides that the game does not draw, because only a wide picture shows them.
    pub filled_sides: bool,
    /// Another one: figures throw shadows in their own shapes. Then [`Self::figure_shadows`] says who.
    pub wants_figure_shadows: bool,
    pub figure_shadows: Vec<FigureShadow>,
    /// For what is pushed from now on: shadows of figures fall on it.
    pub takes_shadows: bool,
    /// For what is pushed from now on: see [`Item::is_ground`].
    pub is_ground: bool,
    /// For what is pushed from now on: see [`Item::plate`].
    pub plate: Option<PlatePart>,
    /// For what is pushed from now on: see [`Item::sorts_after`].
    pub sorts_after: Option<f32>,
    /// A wish of the host: the round spots of figures are laid on what is drawn there, and fade towards their edge.
    pub fitted_spots: bool,
    /// Filled while drawing, and laid at the end of a view.
    pub spots: Vec<crate::spots::Spot>,
    /// For what is pushed from now on.
    pub fills: Fills,
    /// Another one: these are shown where a text names a button. `None`: texts are as the game has them.
    pub buttons: Option<Buttons>,
    /// A wish of the host: where the player can talk to somebody or use something, the button for it stands above Donald.
    pub button_hints: bool,
    /// What the game goes by when it leaves something out; `None`: everything is drawn. Set anew for each picture.
    pub sight: Option<Sight>,
    /// For checks: what of the level the items show. The renderer does not look at it.
    pub shown: Vec<Shown>,
}

/// Something of the level that is in a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub what: What,
    pub opacity: f32,
    pub view: usize,
    /// Its items in that view. There are none if it has no triangles.
    pub items: std::ops::Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// The shape of a node, or another one in its place, and which of its versions for the distance.
    Shape { node: Id<SceneNode>, other: Option<u32>, version: usize },
    /// Under an actor.
    Shadow(Id<SceneNode>),
    /// Left, top, right and bottom in hundredths of the screen.
    Flat([f32; 4]),
    /// Where its middle is.
    Particle(Vec3),
}

impl DrawList {
    pub fn clear(&mut self) {
        self.views.clear();
        self.fogs.clear();
        self.vertices.clear();
        self.indices.clear();
        self.shown.clear();
        self.figure_shadows.clear();
        self.takes_shadows = false;
        self.is_ground = false;
        self.plate = None;
        self.sorts_after = None;
        self.spots.clear();
        self.fills = Fills::default();
        self.sight = None;
        self.edge = 0.0;
        self.screen_state = None;
        self.widest = None;
    }

    /// Items in the last view.
    pub(crate) fn item_count(&self) -> usize {
        self.views.last().map_or(0, |v| v.items.len())
    }

    /// Notes what the items from `first` on show.
    pub(crate) fn note(&mut self, what: What, opacity: f32, first: usize) {
        self.shown.push(Shown { what, opacity, view: self.views.len() - 1, items: first..self.item_count() });
    }

    /// Adds a fog for materials to name.
    ///
    /// # Panics
    /// With more than 256 in one picture.
    pub fn add_fog(&mut self, fog: Fog) -> u8 {
        let number = self.fogs.iter().position(|f| *f == fog).unwrap_or_else(|| {
            self.fogs.push(fog);
            self.fogs.len() - 1
        });
        number.try_into().expect("at most 256 fogs in a picture")
    }

    /// Adds triangles to the last view. `triangles` index into `vertices` of this call.
    ///
    /// # Panics
    /// Without a view, or with an index outside `vertices`: both are mistakes of the caller.
    pub fn push(&mut self, space: Space, material: Material, vertices: &[Vertex], triangles: &[[u16; 3]]) {
        assert!(triangles.iter().flatten().all(|&i| usize::from(i) < vertices.len()), "index outside the vertices");
        let view = self.views.last_mut().expect("a view before the first item");
        if triangles.is_empty() {
            return;
        }
        let base = self.vertices.len() as u32;
        let start = self.indices.len() as u32;
        self.vertices.extend_from_slice(vertices);
        self.indices.extend(triangles.iter().flatten().map(|&i| base + u32::from(i)));
        view.items.push(Item { space, material, indices: start..self.indices.len() as u32, edge: self.edge, takes_shadows: self.takes_shadows, is_ground: self.is_ground, plate: self.plate, sorts_after: self.sorts_after, fills: self.fills });
    }
}

/// The original's depth step of a sorted triangle: the top bits of the reciprocal depth of its farthest vertex. Smaller
/// is farther. `None` for a point on or behind the eye.
pub fn sort_step(view_depth: f32) -> Option<u16> {
    let r = 0.25 / view_depth;
    (r > 0.0 && r.is_finite()).then(|| (((r.to_bits() >> 16).wrapping_sub(0x2c8)) & 0xfff) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        let camera = Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
        View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }
    }

    #[test]
    fn second_item_is_rebased() {
        let v = Vertex { pos: [0.0; 3], uv: [0.0; 2], color: Rgba8::WHITE };
        let mut list = DrawList { views: vec![view()], ..Default::default() };
        let space = Space::Screen { anchor: Anchor::Center, depth: 0.0 };
        list.push(space, Material::default(), &[v; 3], &[[0, 1, 2]]);
        list.push(space, Material::default(), &[v; 4], &[[0, 1, 2], [0, 2, 3]]);
        assert_eq!(list.indices, [0, 1, 2, 3, 4, 5, 3, 5, 6]);
        assert_eq!(list.views[0].items[1].indices, 3..9);
        list.push(space, Material::default(), &[v; 3], &[]);
        assert_eq!(list.views[0].items.len(), 2);
    }

    #[test]
    #[should_panic(expected = "index outside")]
    fn wrong_index_is_refused() {
        let mut list = DrawList { views: vec![view()], ..Default::default() };
        list.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[], &[[0, 0, 0]]);
    }

    #[test]
    fn far_sorts_before_near() {
        let steps: Vec<_> = [500.0, 100.0, 20.0, 5.0, 1.0].map(|z| sort_step(z).unwrap()).to_vec();
        assert!(steps.windows(2).all(|w| w[0] < w[1]), "{steps:?}");
        assert_eq!(sort_step(0.0), None);
        assert_eq!(sort_step(-3.0), None);
    }
}
