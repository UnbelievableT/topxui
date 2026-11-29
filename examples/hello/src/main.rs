//! The first topxui window. Press the switch, the tiles, the card and the glass; press
//! "busy" to block the app thread for a second and a half while the springs keep moving.

use std::time::Duration;

use topxui::{Color, El, Shadow, Size, Spring, el, row};
use topxui_platform::{WindowSpec, run};

const BG: Color = Color::rgb8(0xfa, 0xf9, 0xf6);
const INK: Color = Color::rgb8(0x1f, 0x1d, 0x1a);
const OFF: Color = Color::rgb8(0xd9, 0xd6, 0xcf);
const ACCENT: Color = Color::rgb8(0xa2, 0x77, 0xff);
const TILES: [Color; 4] = [
    Color::rgb8(0xa2, 0x77, 0xff),
    Color::rgb8(0x3b, 0x82, 0xf6),
    Color::rgb8(0x10, 0xb9, 0x81),
    Color::rgb8(0xf5, 0x9e, 0x0b),
];

struct Demo {
    on: bool,
    faded: bool,
    order: Vec<usize>,
    glass_open: bool,
}

fn switch(s: &Demo) -> El<Demo> {
    el().key("switch")
        .role("switch")
        .label("Lights")
        .size(46.0, 26.0)
        .radius(13.0)
        .fill(if s.on { ACCENT } else { OFF })
        .motion(Spring::SNAPPY)
        .on_press(|s: &mut Demo| s.on = !s.on)
        .child(
            el().key("knob")
                .size(22.0, 22.0)
                .radius(11.0)
                .fill(Color::WHITE)
                .shadow(Shadow::new(
                    0.0,
                    1.0,
                    3.0,
                    0.0,
                    Color::BLACK.with_alpha(0.25),
                ))
                .absolute(if s.on { 22.0 } else { 2.0 }, 2.0)
                .motion(Spring::SNAPPY),
        )
}

fn busy() -> El<Demo> {
    el().key("busy")
        .role("button")
        .label("Busy")
        .size(120.0, 36.0)
        .radius(10.0)
        .fill(INK)
        .on_press(|_: &mut Demo| std::thread::sleep(Duration::from_millis(1500)))
        .center()
        .child(
            el().size(56.0, 6.0)
                .radius(3.0)
                .fill(Color::WHITE.with_alpha(0.8)),
        )
}

fn tiles(s: &Demo) -> El<Demo> {
    row().gap(12.0).children(s.order.iter().map(|&i| {
        el().key(format!("tile{i}"))
            .size(64.0, 64.0)
            .radius(16.0)
            .fill(TILES[i])
            .shadow(Shadow::new(0.0, 4.0, 12.0, 0.0, TILES[i].with_alpha(0.35)))
            .motion(Spring::BOUNCY)
            .on_press(|s: &mut Demo| s.order.rotate_left(1))
    }))
}

fn card(s: &Demo) -> El<Demo> {
    el().key("card")
        .w(320.0)
        .padding(20.0)
        .gap(12.0)
        .radius(16.0)
        .fill(Color::WHITE)
        .border(1.0, Color::BLACK.with_alpha(0.06))
        .shadow(Shadow::new(
            0.0,
            12.0,
            32.0,
            0.0,
            Color::BLACK.with_alpha(0.12),
        ))
        .layer()
        .opacity(if s.faded { 0.35 } else { 1.0 })
        .scale(if s.faded { 0.96 } else { 1.0 })
        .motion(Spring::SMOOTH)
        .on_press(|s: &mut Demo| s.faded = !s.faded)
        .child(el().h(14.0).w(180.0).radius(7.0).fill(INK))
        .child(el().h(10.0).w(260.0).radius(5.0).fill(OFF))
        .child(el().h(10.0).w(220.0).radius(5.0).fill(OFF))
}

fn glass(s: &Demo) -> El<Demo> {
    let stripes = row()
        .w_full()
        .h_full()
        .gap(10.0)
        .children((0..24).map(|i| el().w(10.0).h_full().fill(TILES[i % 4])));
    el().key("glass-stage")
        .w(320.0)
        .h(150.0)
        .radius(16.0)
        .clip()
        .child(stripes)
        .child(
            el().key("glass")
                .absolute(if s.glass_open { 40.0 } else { 16.0 }, 24.0)
                .size(if s.glass_open { 240.0 } else { 140.0 }, 102.0)
                .radius(20.0)
                .fill(Color::WHITE.with_alpha(0.35))
                .border(1.0, Color::WHITE.with_alpha(0.6))
                .backdrop_blur(24.0)
                .motion(Spring::BOUNCY)
                .on_press(|s: &mut Demo| s.glass_open = !s.glass_open),
        )
}

fn view(s: &Demo) -> El<Demo> {
    el().w_full()
        .h_full()
        .fill(BG)
        .padding(32.0)
        .gap(28.0)
        .child(
            row()
                .gap(20.0)
                .items_center()
                .child(switch(s))
                .child(busy()),
        )
        .child(tiles(s))
        .child(card(s))
        .child(glass(s))
}

fn main() -> anyhow::Result<()> {
    run(
        WindowSpec {
            title: "topxui".into(),
            size: Size::new(420.0, 620.0),
            clear: BG,
        },
        Demo {
            on: false,
            faded: false,
            order: vec![0, 1, 2, 3],
            glass_open: false,
        },
        view,
    )
}
