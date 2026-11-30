use topxui::{Color, El, Event, Point, ScrollPhase, Size, el, text, virtual_list};
use topxui_tooling::{FRAME, Headless};

const ROW: f32 = 40.0;

#[derive(Default)]
struct List {
    pressed: Option<usize>,
}

fn list(_: &List) -> El<List> {
    el().w_full().h_full().fill(Color::WHITE).child(
        el().key("scroller")
            .w(300.0)
            .h(200.0)
            .scroll_y()
            .children((0..30).map(|i| {
                el().key(format!("r{i}"))
                    .h(ROW)
                    .shrink(0.0)
                    .fill(if i % 2 == 0 {
                        Color::rgb8(0xee, 0xee, 0xee)
                    } else {
                        Color::WHITE
                    })
                    .on_press(move |s: &mut List| s.pressed = Some(i))
                    .child(text(format!("Row {i}")).font_size(13.0).line_height(20.0))
            })),
    )
}

fn inside() -> Point {
    Point::new(150.0, 100.0)
}

#[test]
fn the_wheel_scrolls_content_and_presses_land_on_what_shows() {
    let mut h = Headless::new(List::default(), list, Size::new(320.0, 240.0), 2.0);
    h.snapshot();
    let before = h.app().bounds_of("r3").expect("row").y;
    h.scroll(inside(), -120.0, ScrollPhase::Wheel);
    h.snapshot();
    assert_eq!(h.app().bounds_of("r3").expect("row").y, before - 120.0);

    // Row 5 now sits where row 2 was.
    h.send(Event::PointerDown(Point::new(150.0, 100.0)));
    h.send(Event::PointerUp(Point::new(150.0, 100.0)));
    assert_eq!(h.state().pressed, Some(5));

    h.scroll(inside(), -100_000.0, ScrollPhase::Wheel);
    assert_eq!(
        h.app().bounds_of("r29").expect("row").bottom(),
        200.0,
        "the end stops at the bottom"
    );
}

#[test]
fn overscroll_resists_and_springs_back_after_release() {
    let mut h = Headless::new(List::default(), list, Size::new(320.0, 240.0), 2.0);
    h.snapshot();
    h.scroll(inside(), 30.0, ScrollPhase::Began);
    for _ in 0..5 {
        h.advance(FRAME);
        h.scroll(inside(), 30.0, ScrollPhase::Changed);
    }
    h.snapshot();
    let pulled = h.app().bounds_of("r0").expect("row").y;
    assert!(
        pulled > 20.0 && pulled < 180.0,
        "pulled down but less than the 180 pushed: {pulled}"
    );
    h.advance(FRAME);
    h.scroll(inside(), 0.0, ScrollPhase::Ended);
    h.settle();
    assert!(
        h.app().bounds_of("r0").expect("row").y.abs() < 0.5,
        "back at the top"
    );
    assert!(
        !h.needs_frame(),
        "the scroll bar has faded and nothing moves"
    );
}

fn big(_: &()) -> El<()> {
    el().w_full().h_full().fill(Color::WHITE).child(
        virtual_list(10_000, 36.0, |i| {
            el().fill(if i % 2 == 0 {
                Color::rgb8(0xf2, 0xf2, 0xf2)
            } else {
                Color::WHITE
            })
            .child(text(format!("Row {i}")).font_size(13.0).line_height(20.0))
        })
        .key("list")
        .w_full()
        .h_full(),
    )
}

fn rows_in(tree: &str) -> Vec<usize> {
    tree.lines()
        .filter_map(|l| l.split(" #row").nth(1))
        .filter_map(|r| r.split_whitespace().next()?.parse().ok())
        .collect()
}

#[test]
fn a_list_of_ten_thousand_rows_builds_only_what_is_near_view() {
    let mut h = Headless::new((), big, Size::new(400.0, 600.0), 2.0);
    h.snapshot();
    let rows = rows_in(&h.tree());
    assert!(
        rows.contains(&0) && rows.len() < 60,
        "{} rows built",
        rows.len()
    );

    for _ in 0..100 {
        h.scroll(Point::new(200.0, 300.0), -1800.0, ScrollPhase::Wheel);
        h.snapshot();
    }
    let rows = rows_in(&h.tree());
    assert!(
        rows.contains(&5000),
        "row 5000 is built after scrolling 180,000 px: {:?}",
        rows.first()
    );
    assert!(rows.len() < 60);
    assert_eq!(h.app().bounds_of("row5000").expect("row").y, 0.0);
}

#[test]
fn the_compositor_scrolls_while_the_app_thread_is_busy() {
    let mut h = Headless::new((), big, Size::new(400.0, 600.0), 2.0);
    let first = h.snapshot();
    h.set_app_busy(true);
    let mut frames = Vec::new();
    h.scroll(Point::new(200.0, 300.0), -20.0, ScrollPhase::Began);
    for _ in 0..20 {
        h.advance(FRAME);
        h.scroll(Point::new(200.0, 300.0), -20.0, ScrollPhase::Changed);
        frames.push(h.snapshot());
    }
    for pair in frames.windows(2) {
        assert_ne!(pair[0], pair[1], "every frame moved without the app thread");
    }
    assert_ne!(frames[0], first);
    // 420 px down, inside the rows already built: no blank rows.
    let last = frames.last().unwrap();
    let blank_rows = (0..600)
        .filter(|y| (0..400).all(|x| last.pixel(x * 2, y * 2) == [255, 255, 255, 255]))
        .count();
    assert!(blank_rows < 300, "{blank_rows} rows of the view are blank");
    h.set_app_busy(false);
    assert!(rows_in(&h.tree()).len() < 60);
}
