use std::path::PathBuf;
use std::sync::OnceLock;

use topxui_render::{
    Affine, ChildLayer, Color, Corners, Fill, Gpu, Image, Instance, Point, Rect, Renderer,
    RoundedRect, Scene, SceneLayer, Size, wgpu,
};

const BG: Color = Color::rgb8(0xfa, 0xf9, 0xf6);
const INK: Color = Color::rgb8(0x1f, 0x1d, 0x1a);
const ACCENT: Color = Color::rgb8(0xa2, 0x77, 0xff);

fn gpu() -> &'static Gpu {
    static GPU: OnceLock<Gpu> = OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("a GPU for tests"))
}

fn renderer() -> Renderer {
    let g = gpu();
    Renderer::new(&g.device, &g.queue, wgpu::TextureFormat::Rgba8Unorm)
}

fn scene(w: u32, h: u32, root: SceneLayer, rest: Vec<SceneLayer>) -> Scene {
    let mut layers = vec![root];
    layers.extend(rest);
    Scene {
        width: w,
        height: h,
        clear: BG,
        layers,
        uploads: Vec::new(),
    }
}

fn root(w: f32, h: f32, instances: Vec<Instance>) -> SceneLayer {
    let mut l = SceneLayer::new(0, Point::ZERO, Size::new(w, h));
    l.instances = instances;
    l
}

fn draw(name: &str, s: &Scene) -> Image {
    let mut r = renderer();
    r.render(s, None);
    let image = r.read_frame();
    save(name, &image);
    image
}

fn save(name: &str, image: &Image) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("snapshots");
    image
        .write_png(&dir.join(format!("{name}.png")))
        .expect("snapshot written");
}

fn rgb(c: Color) -> [u8; 3] {
    [
        (c.r * 255.0).round() as u8,
        (c.g * 255.0).round() as u8,
        (c.b * 255.0).round() as u8,
    ]
}

fn assert_near(image: &Image, x: u32, y: u32, want: [u8; 3], tol: u8) {
    let px = image.pixel(x, y);
    let ok = px[..3].iter().zip(want).all(|(a, b)| a.abs_diff(b) <= tol);
    assert!(ok, "pixel ({x}, {y}) is {px:?}, wanted about {want:?}");
}

#[test]
fn rounded_rect_fills_inside_and_leaves_its_corners() {
    let s = scene(
        100,
        100,
        root(
            100.0,
            100.0,
            vec![Instance::quad(
                Rect::new(10.0, 10.0, 80.0, 80.0),
                Corners::all(20.0),
                Fill::Solid(ACCENT),
            )],
        ),
        vec![],
    );
    let image = draw("rounded_rect", &s);
    assert_near(&image, 50, 50, rgb(ACCENT), 1);
    assert_near(&image, 11, 11, rgb(BG), 1);
    assert_near(&image, 5, 50, rgb(BG), 0);
    assert_near(&image, 12, 50, rgb(ACCENT), 1);
}

#[test]
fn border_is_drawn_inside_the_edge_over_the_fill() {
    let s = scene(
        60,
        60,
        root(
            60.0,
            60.0,
            vec![
                Instance::quad(
                    Rect::new(10.0, 10.0, 40.0, 40.0),
                    Corners::ZERO,
                    Fill::Solid(Color::WHITE),
                )
                .with_border([4.0; 4], INK),
            ],
        ),
        vec![],
    );
    let image = draw("border", &s);
    assert_near(&image, 11, 30, rgb(INK), 1);
    assert_near(&image, 30, 12, rgb(INK), 1);
    assert_near(&image, 30, 30, [255, 255, 255], 1);
    assert_near(&image, 15, 30, [255, 255, 255], 1);
}

#[test]
fn shadow_fades_outward_and_stays_out_from_under_its_element() {
    let shape = Rect::new(30.0, 30.0, 60.0, 40.0);
    let element = RoundedRect::new(shape, Corners::all(8.0));
    let s = scene(
        120,
        110,
        root(
            120.0,
            110.0,
            vec![Instance::shadow(
                shape.offset(0.0, 6.0),
                Corners::all(8.0),
                Color::BLACK.with_alpha(0.5),
                6.0,
                Some(element),
            )],
        ),
        vec![],
    );
    let image = draw("shadow", &s);
    let below_near = image.pixel(60, 72)[0];
    let below_far = image.pixel(60, 90)[0];
    assert!(
        below_near < below_far,
        "{below_near} should be darker than {below_far}"
    );
    assert!(
        below_near < 200,
        "the shadow shows under the element: {below_near}"
    );
    assert_near(&image, 60, 105, rgb(BG), 1);
    assert_near(&image, 60, 50, rgb(BG), 0);
}

#[test]
fn linear_gradient_runs_from_left_to_right_at_ninety_degrees() {
    let s = scene(
        100,
        20,
        root(
            100.0,
            20.0,
            vec![Instance::quad(
                Rect::new(0.0, 0.0, 100.0, 20.0),
                Corners::ZERO,
                Fill::Linear {
                    angle: std::f32::consts::FRAC_PI_2,
                    from: Color::BLACK,
                    to: Color::WHITE,
                },
            )],
        ),
        vec![],
    );
    let image = draw("gradient", &s);
    assert!(image.pixel(2, 10)[0] < 10);
    assert!(image.pixel(97, 10)[0] > 245);
    let mid = image.pixel(50, 10)[0];
    assert!((120..=135).contains(&mid), "middle is {mid}");
}

#[test]
fn rounded_clip_cuts_what_it_holds() {
    let clip = RoundedRect::new(Rect::new(20.0, 20.0, 60.0, 60.0), Corners::all(30.0));
    let s = scene(
        100,
        100,
        root(
            100.0,
            100.0,
            vec![
                Instance::quad(
                    Rect::new(0.0, 0.0, 100.0, 100.0),
                    Corners::ZERO,
                    Fill::Solid(INK),
                )
                .clipped(Some(clip)),
            ],
        ),
        vec![],
    );
    let image = draw("clip", &s);
    assert_near(&image, 50, 50, rgb(INK), 1);
    assert_near(&image, 22, 22, rgb(BG), 1);
    assert_near(&image, 10, 50, rgb(BG), 0);
}

fn card(id: u64, origin: Point) -> SceneLayer {
    let mut l = SceneLayer::new(id, origin, Size::new(40.0, 40.0));
    l.instances = vec![
        Instance::quad(
            Rect::new(0.0, 0.0, 40.0, 40.0),
            Corners::ZERO,
            Fill::Solid(INK),
        ),
        Instance::quad(
            Rect::new(10.0, 10.0, 20.0, 20.0),
            Corners::ZERO,
            Fill::Solid(Color::WHITE),
        ),
    ];
    l
}

#[test]
fn group_opacity_fades_overlapping_children_as_one_image() {
    let mut layer = card(1, Point::new(10.0, 10.0));
    layer.opacity = 0.5;
    let mut r = root(60.0, 60.0, vec![]);
    r.children = vec![ChildLayer { index: 1, after: 0 }];
    let s = scene(60, 60, r, vec![layer]);
    let image = draw("group_opacity", &s);
    let half = |a: u8, b: u8| ((a as f32 + b as f32) / 2.0).round() as u8;
    let [br, bgc, bb] = rgb(BG);
    assert_near(
        &image,
        15,
        15,
        [half(0x1f, br), half(0x1d, bgc), half(0x1a, bb)],
        2,
    );
    assert_near(
        &image,
        30,
        30,
        [half(255, br), half(255, bgc), half(255, bb)],
        2,
    );
}

#[test]
fn transformed_layer_scales_about_its_origin() {
    let mut layer = card(1, Point::new(10.0, 10.0));
    layer.transform = Affine::scale(2.0, 2.0);
    let mut r = root(100.0, 100.0, vec![]);
    r.children = vec![ChildLayer { index: 1, after: 0 }];
    let s = scene(100, 100, r, vec![layer]);
    let image = draw("transform", &s);
    assert_near(&image, 12, 12, rgb(INK), 2);
    assert_near(&image, 85, 85, rgb(INK), 2);
    assert_near(&image, 50, 50, [255, 255, 255], 2);
    assert_near(&image, 95, 95, rgb(BG), 1);
}

#[test]
fn unchanged_isolated_layers_are_not_drawn_again() {
    let mut layer = card(7, Point::new(10.0, 10.0));
    layer.opacity = 0.8;
    layer.version = 1;
    let mut r = root(60.0, 60.0, vec![]);
    r.children = vec![ChildLayer { index: 1, after: 0 }];
    let mut s = scene(60, 60, r, vec![layer]);

    let mut renderer = renderer();
    renderer.render(&s, None);
    assert_eq!(renderer.stats().layers_drawn, 1);
    let first = renderer.read_frame();

    s.layers[1].opacity = 0.4;
    renderer.render(&s, None);
    assert_eq!(renderer.stats().layers_drawn, 0, "only the opacity changed");
    assert_ne!(renderer.read_frame(), first);

    s.layers[1].version = 2;
    renderer.render(&s, None);
    assert_eq!(renderer.stats().layers_drawn, 1);
}

#[test]
fn backdrop_blur_softens_what_lies_behind_the_layer() {
    let stripes: Vec<Instance> = (0..10)
        .map(|i| {
            Instance::quad(
                Rect::new(i as f32 * 12.0, 0.0, 6.0, 120.0),
                Corners::ZERO,
                Fill::Solid(Color::BLACK),
            )
        })
        .collect();
    let mut glass = SceneLayer::new(3, Point::new(20.0, 20.0), Size::new(80.0, 80.0));
    glass.backdrop_blur = 8.0;
    glass.radii = Corners::all(16.0);
    glass.instances = vec![Instance::quad(
        Rect::new(0.0, 0.0, 80.0, 80.0),
        Corners::all(16.0),
        Fill::Solid(Color::WHITE.with_alpha(0.2)),
    )];
    let mut r = root(120.0, 120.0, stripes);
    r.children = vec![ChildLayer {
        index: 1,
        after: 10,
    }];
    let s = scene(120, 120, r, vec![glass]);
    let image = draw("backdrop_blur", &s);

    assert_near(&image, 2, 5, [0, 0, 0], 1);
    assert_near(&image, 8, 5, rgb(BG), 1);
    let inside: Vec<u8> = (40..64).map(|x| image.pixel(x, 60)[0]).collect();
    let (lo, hi) = (*inside.iter().min().unwrap(), *inside.iter().max().unwrap());
    assert!(
        hi - lo < 60,
        "stripes behind the glass are blurred: {lo}..{hi}"
    );
    assert!(
        lo > 60 && hi < 230,
        "the blur mixes black and the background: {lo}..{hi}"
    );
}
