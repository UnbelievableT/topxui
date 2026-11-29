use std::path::PathBuf;

use topxui::{Color, Size, el, text};
use topxui_render::Image;
use topxui_tooling::Headless;
use topxui_tooling::text_sample::{BG, WIDTH, height, view};

#[test]
fn text_wraps_inside_its_container_and_inherits_its_color() {
    let red = Color::rgb8(0xd0, 0x20, 0x20);
    let h = Headless::new(
        (),
        move |_| {
            el().w_full()
                .h_full()
                .fill(Color::WHITE)
                .padding(10.0)
                .text_color(red)
                .child(
                    el().key("box").w(120.0).child(
                        text("The quick brown fox jumps over the lazy dog")
                            .key("t")
                            .font_size(14.0)
                            .line_height(20.0),
                    ),
                )
        },
        Size::new(200.0, 200.0),
        2.0,
    );
    let r = h.app().bounds_of("t").expect("text");
    assert!(r.w <= 120.0);
    assert!(r.h >= 60.0, "three lines or more at 20px: {r:?}");
    assert!(
        h.tree().contains("text #t \"The quick brown fox"),
        "{}",
        h.tree()
    );

    let mut h = h;
    let image = h.snapshot();
    let reddish = image
        .rgba
        .chunks_exact(4)
        .filter(|p| p[0] > 150 && p[1] < 100 && p[2] < 100)
        .count();
    assert!(
        reddish > 200,
        "the text takes its parent's color: {reddish} red pixels"
    );
}

/// Chromium's rendering of the same lines (`scripts/compare-text.sh`, Chrome on macOS at
/// 2x). Six of the seven lines match pixel for pixel; three glyphs of the fifth land on
/// the neighbouring quarter-pixel position.
#[cfg(target_os = "macos")]
#[test]
fn text_matches_chromium_pixel_for_pixel() {
    let golden = Image::read_png(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/chrome-text-sample-2x.png"),
    )
    .expect("the golden");
    let mut h = Headless::new((), view, Size::new(WIDTH, height()), 2.0).with_clear(BG);
    let ours = h.snapshot();
    let (max, over) = ours.compare(&golden, 16);
    if over > 300 || max > 64 {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("snapshots");
        ours.write_png(&dir.join("text_sample.png"))
            .expect("written");
        panic!(
            "{over} pixels differ by more than 16, at most {max}; ours is in {}",
            dir.display()
        );
    }
}
