//! Small pictures on the real GPU, compared by numbers. They need a graphics card, so they run only when asked for:
//! `cargo test -p duck-render --test pixels -- --ignored`

use duck_render::GameRenderer;
use duck_seam::Texture;
use duck_settings::{Limit, Preset, Settings};
use osp_engine::draw::*;
use retro_wgpu::{readback, wgpu, Backend, Gpu, Image};

const SIZE: (u32, u32) = (640, 480);

struct Bench {
    gpu: Gpu,
    renderer: GameRenderer,
    settings: Settings,
}

impl Bench {
    fn new(preset: Preset) -> Self {
        let gpu = Gpu::headless(Backend::Vulkan).expect("these tests need a graphics card");
        // Hard edges and whole pixels, so that a pixel has one exact value.
        let settings = Settings { shifted_pixels: false, edge_samples: 1, ..Settings::new(preset) };
        let renderer = GameRenderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &settings).unwrap();
        Self { gpu, renderer, settings }
    }

    /// A texture of one colour, or of two halves (left, right).
    fn texture(&mut self, id: u32, left: [u8; 4], right: [u8; 4], key: Option<[u8; 3]>) -> Option<TextureId> {
        let row = [left.repeat(8), right.repeat(8)].concat();
        let texture = Texture { width: 16, height: 16, rgba: row.repeat(16), key };
        self.renderer.load(&self.gpu, TextureId(id), &texture).unwrap();
        Some(TextureId(id))
    }

    fn picture(&mut self, list: &DrawList, size: (u32, u32)) -> Image {
        self.renderer.change_settings(&self.settings);
        self.renderer.draw(&self.gpu, list, size);
        let out = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.renderer.inner.encode(&self.gpu, &mut encoder, &out.create_view(&Default::default()), size);
        self.renderer.inner.end_frame();
        let back = readback::readback_start(&self.gpu, &mut encoder, &out);
        self.gpu.queue.submit([encoder.finish()]);
        readback::readback_finish(&self.gpu, back).unwrap()
    }
}

fn list(clear: [u8; 4]) -> DrawList {
    let camera = Camera { world_to_view: IDENTITY, scale: [400.0; 2], center: [320.0, 240.0], near: 0.5 };
    let view = View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: Some(Rgba8(clear)), items: vec![] };
    DrawList { screen: [640.0, 480.0], views: vec![view], ..Default::default() }
}

/// A square across the middle of the picture at depth `z`, seen at the same size whatever the depth.
fn square(list: &mut DrawList, material: Material, z: f32, color: [u8; 4]) {
    let corner = |x: f32, y: f32| Vertex { pos: [x * z, y * z, z], uv: [x + 0.5, y + 0.5], color: Rgba8(color) };
    let vertices = [corner(-0.5, -0.5), corner(0.5, -0.5), corner(0.5, 0.5), corner(-0.5, 0.5)];
    list.push(Space::World { object_to_world: IDENTITY }, material, &vertices, &[[0, 1, 2], [0, 2, 3]]);
}

#[track_caller]
fn expect(image: &Image, at: (u32, u32), want: [u8; 3]) {
    let got = image.pixel(at.0, at.1);
    assert!(got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 1), "pixel {at:?}: {got:?}, not {want:?}");
}

const LEFT: (u32, u32) = (200, 240);
const RIGHT: (u32, u32) = (440, 240);
const OUTSIDE: (u32, u32) = (20, 20);

#[test]
#[ignore = "needs a graphics card"]
fn blending_follows_the_driver() {
    let mut b = Bench::new(Preset::Original);
    let texture = b.texture(1, [200, 100, 50, 128], [200, 100, 50, 255], None);
    let with = |blend| Material { texture, blend, ..Default::default() };

    let mut l = list([40, 40, 40, 255]);
    square(&mut l, with(Blend::Opaque), 2.0, [128, 255, 255, 10]);
    let p = b.picture(&l, SIZE);
    expect(&p, OUTSIDE, [40; 3]);
    expect(&p, LEFT, [100, 100, 50]); // lit, opacity ignored

    let mut l = list([40, 40, 40, 255]);
    square(&mut l, with(Blend::Alpha), 2.0, [255, 255, 255, 128]);
    let p = b.picture(&l, SIZE);
    // Opacity is 128/255 of the texel's: 0.252 on the left, 0.502 on the right.
    expect(&p, LEFT, [80, 55, 43]);
    expect(&p, RIGHT, [120, 70, 45]);

    let mut l = list([40, 40, 40, 255]);
    square(&mut l, with(Blend::Add), 2.0, [0, 0, 0, 0]);
    let p = b.picture(&l, SIZE);
    // The colour of the corners does not count when adding.
    expect(&p, LEFT, [140, 90, 65]);
    expect(&p, RIGHT, [240, 140, 90]);

    let mut l = list([40, 40, 40, 255]);
    square(&mut l, with(Blend::Cutout), 2.0, [255; 4]);
    let p = b.picture(&l, SIZE);
    expect(&p, LEFT, [40; 3]);
    expect(&p, RIGHT, [200, 100, 50]);
}

#[test]
#[ignore = "needs a graphics card"]
fn key_colour_is_a_hole() {
    let mut b = Bench::new(Preset::Original);
    let texture = b.texture(1, [255, 0, 255, 255], [0, 200, 0, 255], Some([255, 0, 255]));
    let mut l = list([9, 9, 9, 255]);
    square(&mut l, Material { texture, color_key: true, ..Default::default() }, 2.0, [255; 4]);
    let p = b.picture(&l, SIZE);
    expect(&p, LEFT, [9; 3]);
    expect(&p, RIGHT, [0, 200, 0]);
    // The way the game uses it: the holes are in the texture, the material cuts by alpha.
    let mut l = list([9, 9, 9, 255]);
    square(&mut l, Material { texture, blend: Blend::Cutout, ..Default::default() }, 2.0, [255; 4]);
    let p = b.picture(&l, SIZE);
    expect(&p, LEFT, [9; 3]);
    expect(&p, RIGHT, [0, 200, 0]);
}

#[test]
#[ignore = "needs a graphics card"]
fn depth_and_order() {
    let mut b = Bench::new(Preset::Original);
    let plain = Material::default();
    let glass = Material { blend: Blend::Alpha, ..plain };
    let mut l = list([0, 0, 0, 255]);
    square(&mut l, glass, 2.0, [255, 0, 0, 128]);
    square(&mut l, plain, 3.0, [0, 0, 200, 255]);
    square(&mut l, plain, 4.0, [0, 200, 0, 255]); // behind the blue one, drawn after it
    square(&mut l, glass, 5.0, [255, 255, 255, 255]); // hidden by both
    let p = b.picture(&l, SIZE);
    expect(&p, LEFT, [128, 0, 100]);

    // Without a depth test the later one wins.
    let mut l = list([0, 0, 0, 255]);
    square(&mut l, plain, 3.0, [0, 0, 200, 255]);
    square(&mut l, Material { depth_test: false, ..plain }, 4.0, [0, 200, 0, 255]);
    expect(&b.picture(&l, SIZE), LEFT, [0, 200, 0]);

    // Red glass far, green glass near: far one first, whatever the order in the list.
    let mut l = list([0, 0, 0, 255]);
    square(&mut l, glass, 2.0, [0, 255, 0, 128]);
    square(&mut l, glass, 9.0, [255, 0, 0, 128]);
    let p = b.picture(&l, SIZE);
    expect(&p, LEFT, [64, 128, 0]);
    // With room for two triangles only the first square is left.
    b.settings.sorted_triangles = Limit::At(2);
    expect(&b.picture(&l, SIZE), LEFT, [0, 128, 0]);
}

#[test]
#[ignore = "needs a graphics card"]
fn culling_by_the_turn_on_the_picture() {
    let mut b = Bench::new(Preset::Original);
    // `square` goes round clockwise on the picture.
    for (cull, want) in [(Cull::None, 255), (Cull::Clockwise, 0), (Cull::CounterClockwise, 255)] {
        let mut l = list([0, 0, 0, 255]);
        square(&mut l, Material { cull, ..Default::default() }, 2.0, [255; 4]);
        expect(&b.picture(&l, SIZE), LEFT, [want; 3]);
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn fog_from_corners_and_per_pixel_agree_on_a_flat_wall() {
    let mut b = Bench::new(Preset::Original);
    for smooth in [false, true] {
        b.settings.smooth_fog = smooth;
        for (z, want) in [(5.0, 200), (20.0, 160), (40.0, 120)] {
            let mut l = list([0, 0, 0, 255]);
            let fog = Some(l.add_fog(Fog { near: 10.0, far: 30.0, density: [0.0, 0.8], color: [100.0 / 255.0; 3] }));
            square(&mut l, Material { fog, ..Default::default() }, z, [200, 200, 200, 255]);
            expect(&b.picture(&l, SIZE), LEFT, [want; 3]);
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn views_and_shapes() {
    let mut b = Bench::new(Preset::Modern);
    b.settings.edge_samples = 1;
    let mut l = list([10, 20, 30, 255]);
    let mut inset = l.views[0].clone();
    inset.rect = [0.0, 0.0, 100.0, 100.0];
    inset.clear = Some(Rgba8([200, 0, 0, 255]));
    square(&mut l, Material::default(), 2.0, [0, 0, 99, 255]);
    l.views.push(inset);
    // 21:9: the main view fills it, the square keeps its shape, the small view stays beside the middle.
    let p = b.picture(&l, (1120, 480));
    expect(&p, (5, 470), [10, 20, 30]);
    expect(&p, (1115, 470), [10, 20, 30]);
    expect(&p, (560, 240), [0, 0, 99]);
    expect(&p, (560 - 195, 240), [0, 0, 99]);
    expect(&p, (560 - 205, 240), [10, 20, 30]);
    expect(&p, (240 + 50, 50), [200, 0, 0]);
    expect(&p, (240 + 105, 50), [10, 20, 30]);
    expect(&p, (235, 50), [10, 20, 30]);

    // The original's shape in the same window: bars at the sides.
    b.settings = Settings::new(Preset::Original);
    let p = b.picture(&l, (1120, 480));
    expect(&p, (100, 240), [0; 3]);
    expect(&p, (245, 470), [10, 20, 30]);
}

/// The display with the stars and the lives: it has no colour of its own, and nothing of the picture below may stand before it.
#[test]
#[ignore = "needs a graphics card"]
fn what_lies_over_the_picture_begins_with_a_depth_of_its_own() {
    let mut b = Bench::new(Preset::Modern);
    let mut l = list([10, 20, 30, 255]);
    square(&mut l, Material::default(), 1.0, [0, 0, 99, 255]);
    l.views.push(View { clear: None, items: vec![], ..l.views[0].clone() });
    // Farther than the square below, and in the order in which the nearer one has to win.
    square(&mut l, Material::default(), 3.0, [0, 150, 0, 255]);
    l.views[1].items[0].indices.end -= 3;
    square(&mut l, Material::default(), 4.0, [200, 0, 0, 255]);
    for empties_in_a_pass in [true, false] {
        b.renderer.empties_in_a_pass = empties_in_a_pass;
        let p = b.picture(&l, SIZE);
        expect(&p, OUTSIDE, [10, 20, 30]);
        // One triangle of the nearer one is left: above on the right. Below on the left the farther one is seen.
        expect(&p, (420, 140), [0, 150, 0]);
        expect(&p, (220, 340), [200, 0, 0]);
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn what_fills_never_hides_anything_solid_however_near_it_is() {
    let mut b = Bench::new(Preset::Original);
    let halves = b.texture(1, [0; 4], [255; 4], Some([0; 3]));
    let mut l = list([40, 40, 40, 255]);
    // Added first and nearest of all; of the two the nearer one counts.
    l.fills = Fills::Everywhere;
    square(&mut l, Material::default(), 2.0, [255, 0, 0, 255]);
    square(&mut l, Material::default(), 3.0, [0, 0, 255, 255]);
    l.fills = Fills::No;
    // The game's own: solid on the right, a hole on the left.
    square(&mut l, Material { texture: halves, blend: Blend::Cutout, color_key: true, ..Default::default() }, 8.0, [0, 255, 0, 255]);
    let p = b.picture(&l, SIZE);
    expect(&p, RIGHT, [0, 255, 0]);
    expect(&p, LEFT, [255, 0, 0]);
    expect(&p, OUTSIDE, [40; 3]);
}

#[test]
#[ignore = "needs a graphics card"]
fn some_of_what_fills_keeps_out_of_the_middle() {
    let mut b = Bench::new(Preset::Modern);
    b.settings.aspect = duck_settings::Aspect::Window;
    b.settings.edge_samples = 1;
    let mut l = list([40, 40, 40, 255]);
    let wide = [[-3.0, -1.0], [3.0, -1.0], [3.0, 1.0], [-3.0, 1.0]].map(|[x, y]| Vertex { pos: [x, y, 1.0], uv: [0.0; 2], color: Rgba8([0, 255, 0, 255]) });
    l.fills = Fills::Beside;
    l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &wide, &[[0, 1, 2], [0, 2, 3]]);
    // 4:3 in the middle of 8:3.
    let p = b.picture(&l, (1280, 480));
    for (x, want) in [(10, [0, 255, 0]), (318, [0, 255, 0]), (321, [40; 3]), (640, [40; 3]), (958, [40; 3]), (961, [0, 255, 0])] {
        expect(&p, (x, 240), want);
    }
    // In the original's own shape there is nothing but the middle.
    expect(&b.picture(&l, SIZE), LEFT, [40; 3]);
}

#[test]
#[ignore = "needs a graphics card"]
fn what_the_game_does_not_show_yet_is_whole_in_a_wide_picture_only() {
    let mut b = Bench::new(Preset::Modern);
    b.settings.aspect = duck_settings::Aspect::Window;
    b.settings.edge_samples = 1;
    let mut l = list([40, 40, 40, 255]);
    let band = |low: f32, high: f32, away: f32, color: [u8; 4]| {
        [[-3.0, low], [3.0, low], [3.0, high], [-3.0, high]].map(|[x, y]| Vertex { pos: [x * away, y * away, away], uv: [0.0; 2], color: Rgba8(color) })
    };
    let mut add = |fills: Fills, corners: [Vertex; 4]| {
        l.fills = fills;
        l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &corners, &[[0, 1, 2], [0, 2, 3]]);
    };
    // A room at the side, nearest of all; what waits; walls of the game's own behind it (above) and before it (below).
    add(Fills::Beside, band(-1.0, 1.0, 1.0, [255, 0, 0, 255]));
    add(Fills::OwnIfWide, band(-1.0, 1.0, 3.0, [0, 255, 0, 255]));
    add(Fills::No, band(0.2, 1.0, 4.0, [0, 0, 255, 255]));
    add(Fills::No, band(-1.0, -0.2, 2.0, [0, 0, 150, 255]));
    let p = b.picture(&l, (1280, 480));
    let rows_of = |p: &retro_wgpu::Image, x: u32| [120, 240, 360].map(|y| p.pixel(x, y)[..3].to_vec());
    let rows = |x: u32| rows_of(&p, x);
    let sides = [[0, 255, 0], [0, 255, 0], [0, 0, 150]].map(Vec::from);
    let without = [[0, 0, 255], [40; 3], [0, 0, 150]].map(Vec::from);
    let turned = |of: &[Vec<u8>; 3]| [of[2].clone(), of[1].clone(), of[0].clone()];
    // Whichever way up the picture is.
    let is = |x: u32, of: &[Vec<u8>; 3]| rows(x) == *of || rows(x) == turned(of);
    assert!([10, 318, 961, 1270].iter().all(|x| is(*x, &sides)), "{:?}", rows(10));
    assert!([318, 321, 640, 958].iter().all(|x| is(*x, &sides)), "{:?}", rows(640));
    let p = b.picture(&l, SIZE);
    let narrow = rows_of(&p, SIZE.0 / 2);
    assert!(narrow == without || narrow == turned(&without), "{narrow:?}");
}

#[test]
#[ignore = "needs a graphics card"]
#[should_panic(expected = "never loaded")]
fn a_missing_texture_is_not_silent() {
    let mut b = Bench::new(Preset::Original);
    let mut l = list([0; 4]);
    square(&mut l, Material { texture: Some(TextureId(7)), ..Default::default() }, 2.0, [255; 4]);
    b.picture(&l, SIZE);
}

/// A shape with holes in front of a wall that is drawn after it, as leaves are in front of what stands farther away.
#[test]
#[ignore = "needs a graphics card"]
fn a_smooth_edge_leaves_no_hole_in_what_is_behind() {
    let mut b = Bench::new(Preset::Modern);
    assert!(b.settings.smooth_cutouts);
    let texture = b.texture(1, [255, 0, 255, 255], [0, 200, 0, 255], Some([255, 0, 255]));
    let mut l = list([255, 0, 0, 255]);
    square(&mut l, Material { texture, blend: Blend::Cutout, ..Default::default() }, 2.0, [255; 4]);
    // A little farther away and as large as the picture.
    let corner = |x: f32, y: f32| Vertex { pos: [x * 6.0, y * 6.0, 3.0], uv: [0.0; 2], color: Rgba8([0, 0, 200, 255]) };
    let wall = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &wall, &[[0, 1, 2], [0, 2, 3]]);
    let p = b.picture(&l, SIZE);
    expect(&p, LEFT, [0, 0, 200]);
    expect(&p, RIGHT, [0, 200, 0]);
    // From left to right the wall goes over into the shape. The red behind both must not come through anywhere.
    let row: Vec<[u8; 4]> = (121..519).map(|x| p.pixel(x, 240)).collect();
    assert!(row.iter().all(|t| t[0] <= 1 && (195..=202).contains(&(u32::from(t[1]) + u32::from(t[2])))), "a hole: {row:?}");
    let between = row.iter().filter(|t| t[1] > 5 && t[2] > 5).count();
    assert!((1..=4).contains(&between), "{between} pixels of edge");

    b.settings.smooth_cutouts = false;
    let p = b.picture(&l, SIZE);
    assert!((121..519).all(|x| { let t = p.pixel(x, 240); t[1] <= 1 || t[2] <= 1 }), "hard without the setting");
}
