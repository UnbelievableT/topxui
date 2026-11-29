use std::path::PathBuf;

use topxui::{Color, El, Event, Point, Shadow, Size, Spring, el, row};
use topxui_tooling::Headless;

const BG: Color = Color::rgb8(0xfa, 0xf9, 0xf6);
const INK: Color = Color::rgb8(0x1f, 0x1d, 0x1a);
const ACCENT: Color = Color::rgb8(0xa2, 0x77, 0xff);
const OFF: Color = Color::rgb8(0xd9, 0xd6, 0xcf);

#[derive(Default)]
struct Toggle {
    on: bool,
    presses: u32,
}

fn switch(s: &Toggle, motion: bool) -> El<Toggle> {
    let knob = el()
        .key("knob")
        .size(18.0, 18.0)
        .radius(9.0)
        .fill(Color::WHITE)
        .shadow(Shadow::new(
            0.0,
            1.0,
            2.0,
            0.0,
            Color::BLACK.with_alpha(0.2),
        ))
        .absolute(if s.on { 18.0 } else { 2.0 }, 2.0);
    let knob = if motion {
        knob.motion(Spring::SNAPPY)
    } else {
        knob
    };
    let track = el()
        .key("switch")
        .role("switch")
        .label("Lights")
        .size(38.0, 22.0)
        .radius(11.0)
        .fill(if s.on { ACCENT } else { OFF })
        .on_press(|s: &mut Toggle| {
            s.on = !s.on;
            s.presses += 1;
        })
        .child(knob);
    let track = if motion {
        track.motion(Spring::SNAPPY)
    } else {
        track
    };
    el().w_full().h_full().center().fill(BG).child(track)
}

fn save(name: &str, image: &topxui_render::Image) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("snapshots");
    image
        .write_png(&dir.join(format!("{name}.png")))
        .expect("snapshot written");
}

fn approx(px: [u8; 4], c: Color, tol: u8) -> bool {
    let want = [
        (c.r * 255.0).round() as u8,
        (c.g * 255.0).round() as u8,
        (c.b * 255.0).round() as u8,
    ];
    px[..3].iter().zip(want).all(|(a, b)| a.abs_diff(b) <= tol)
}

#[test]
fn layout_places_children_and_dumps_the_tree() {
    let h = Headless::new(
        (),
        |_| {
            row()
                .w_full()
                .h_full()
                .padding(10.0)
                .gap(5.0)
                .child(el().key("a").size(40.0, 20.0))
                .child(el().key("b").grow(1.0).h(20.0).label("rest"))
        },
        Size::new(200.0, 100.0),
        2.0,
    );
    assert_eq!(
        h.app().bounds_of("a"),
        Some(topxui::Rect::new(10.0, 10.0, 40.0, 20.0))
    );
    assert_eq!(
        h.app().bounds_of("b"),
        Some(topxui::Rect::new(55.0, 10.0, 135.0, 20.0))
    );
    let tree = h.tree();
    assert!(tree.contains("el #b \"rest\" [55 10 135x20]"), "{tree}");
}

#[test]
fn pressing_runs_the_handler_and_rebuilds_the_view() {
    let mut h = Headless::new(
        Toggle::default(),
        |s| switch(s, false),
        Size::new(100.0, 60.0),
        2.0,
    );
    let before = h.app().bounds_of("knob").expect("knob").x;
    h.click("switch");
    assert!(h.state().on);
    assert_eq!(h.state().presses, 1);
    assert_eq!(h.app().bounds_of("knob").expect("knob").x, before + 16.0);

    h.send(Event::PointerDown(Point::new(2.0, 2.0)));
    h.send(Event::PointerUp(Point::new(2.0, 2.0)));
    assert_eq!(
        h.state().presses,
        1,
        "a press outside the switch does nothing"
    );
}

#[test]
fn a_release_away_from_the_pressed_element_cancels_the_press() {
    let mut h = Headless::new(
        Toggle::default(),
        |s| switch(s, false),
        Size::new(100.0, 60.0),
        2.0,
    );
    let r = h.app().bounds_of("switch").expect("switch");
    h.send(Event::PointerDown(Point::new(r.x + 5.0, r.y + 5.0)));
    h.send(Event::PointerUp(Point::new(1.0, 1.0)));
    assert_eq!(h.state().presses, 0);
}

#[test]
fn motion_springs_between_layouts_and_the_compositor_goes_quiet_after() {
    let mut h = Headless::new(
        Toggle::default(),
        |s| switch(s, true),
        Size::new(100.0, 60.0),
        2.0,
    )
    .with_clear(BG);
    let off = h.snapshot();
    assert!(!h.needs_frame(), "nothing moves at rest");

    h.click("switch");
    assert!(h.needs_frame());
    h.advance(0.06);
    let mid = h.snapshot();
    let took = h.settle();
    let on = h.snapshot();
    save("switch_off", &off);
    save("switch_mid", &mid);
    save("switch_on", &on);

    let track = h.app().bounds_of("switch").expect("switch");
    let knob_y = ((track.y + 11.0) * 2.0) as u32;
    let x_at = |logical: f32| ((track.x + logical) * 2.0) as u32;
    assert!(
        approx(off.pixel(x_at(11.0), knob_y), Color::WHITE, 3),
        "knob starts left"
    );
    assert!(
        approx(on.pixel(x_at(27.0), knob_y), Color::WHITE, 3),
        "knob ends right"
    );
    assert!(
        approx(on.pixel(x_at(6.0), knob_y), ACCENT, 3),
        "track ends in the accent"
    );
    let mid_track = mid.pixel(x_at(4.0), knob_y);
    assert!(
        !approx(mid_track, OFF, 3) && !approx(mid_track, ACCENT, 3),
        "fill is between: {mid_track:?}"
    );
    assert!((0.2..1.5).contains(&took), "settled in {took} s");
    assert!(!h.needs_frame());
}

#[test]
fn without_motion_changes_land_in_the_next_frame() {
    let mut h = Headless::new(
        Toggle::default(),
        |s| switch(s, false),
        Size::new(100.0, 60.0),
        2.0,
    );
    h.snapshot();
    h.click("switch");
    assert!(h.needs_frame());
    h.snapshot();
    assert!(!h.needs_frame());
}

#[derive(Default)]
struct Card {
    faded: bool,
}

fn card(s: &Card) -> El<Card> {
    let card = el()
        .key("card")
        .size(120.0, 80.0)
        .radius(12.0)
        .fill(Color::WHITE)
        .border(1.0, Color::BLACK.with_alpha(0.08))
        .shadow(Shadow::new(
            0.0,
            8.0,
            24.0,
            0.0,
            Color::BLACK.with_alpha(0.15),
        ))
        .layer()
        .opacity(if s.faded { 0.4 } else { 1.0 })
        .motion(Spring::SMOOTH)
        .padding(12.0)
        .gap(8.0)
        .child(el().h(10.0).w(70.0).radius(5.0).fill(INK))
        .child(el().h(8.0).w(96.0).radius(4.0).fill(OFF))
        .on_press(|s: &mut Card| s.faded = !s.faded);
    el().w_full().h_full().center().fill(BG).child(card)
}

#[test]
fn fading_a_layer_reuses_its_texture_on_every_frame() {
    let mut h = Headless::new(Card::default(), card, Size::new(200.0, 160.0), 2.0).with_clear(BG);
    let first = h.snapshot();
    save("card", &first);
    assert!(h.stats().layers_drawn >= 1);

    h.click("card");
    let mut frames = 0;
    while h.needs_frame() {
        h.advance(topxui_tooling::FRAME);
        h.snapshot();
        assert_eq!(
            h.stats().layers_drawn,
            0,
            "frame {frames} drew the card again"
        );
        frames += 1;
    }
    assert!(frames > 20, "the fade took {frames} frames");
    let faded = h.snapshot();
    save("card_faded", &faded);
    let r = h.app().bounds_of("card").expect("card");
    let px = faded.pixel(((r.x + 20.0) * 2.0) as u32, ((r.y + 17.0) * 2.0) as u32);
    let want = INK.lerp(BG, 0.6);
    assert!(approx(px, want, 6), "the bar under 40% opacity is {px:?}");
}
