//! Ten thousand rows. Scroll with the trackpad or a mouse wheel; press "Block 3 s" and keep
//! scrolling: the compositor moves the rows it has, and the app thread builds the next ones
//! when it is free. `TOPXUI_FRAME_LOG=1` prints frame gaps, `TOPXUI_AUTOSCROLL=12` scrolls by
//! itself, and `SCROLL_BUSY=<ms>` makes every build of the view take that much longer.

use std::time::Duration;

use topxui::{Color, El, Size, el, row, text, virtual_list};
use topxui_platform::{WindowSpec, run};

const BG: Color = Color::rgb8(0xfa, 0xf9, 0xf6);
const INK: Color = Color::rgb8(0x1f, 0x1d, 0x1a);
const MUTED: Color = Color::rgb8(0x6b, 0x66, 0x5e);
const LINE: Color = Color::rgb8(0xeb, 0xe8, 0xe2);

struct Rows {
    blocked: u32,
}

fn header(s: &Rows) -> El<Rows> {
    row()
        .h(56.0)
        .px(20.0)
        .gap(12.0)
        .items_center()
        .border(0.0, LINE)
        .child(
            el().gap(2.0)
                .child(
                    text("10,000 rows")
                        .font_size(15.0)
                        .font_weight(600.0)
                        .line_height(20.0),
                )
                .child(
                    text(format!("Blocked the app thread {} times", s.blocked))
                        .font_size(12.0)
                        .line_height(16.0)
                        .text_color(MUTED),
                ),
        )
        .child(el().grow(1.0))
        .child(
            el().key("block")
                .h(30.0)
                .px(12.0)
                .radius(7.0)
                .fill(INK)
                .center()
                .on_press(|s: &mut Rows| {
                    std::thread::sleep(Duration::from_secs(3));
                    s.blocked += 1;
                })
                .child(
                    text("Block 3 s")
                        .font_size(13.0)
                        .font_weight(500.0)
                        .line_height(20.0)
                        .text_color(Color::WHITE)
                        .nowrap(),
                ),
        )
}

fn view(s: &Rows) -> El<Rows> {
    if let Some(ms) = std::env::var("SCROLL_BUSY")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        std::thread::sleep(Duration::from_millis(ms));
    }
    el().w_full()
        .h_full()
        .fill(BG)
        .text_color(INK)
        .child(header(s))
        .child(el().h(1.0).w_full().fill(LINE))
        .child(
            virtual_list(10_000, 52.0, |i| {
                row()
                    .px(20.0)
                    .gap(12.0)
                    .items_center()
                    .child(el().size(28.0, 28.0).radius(8.0).fill(
                        Color::rgb8(0xa2, 0x77, 0xff).with_alpha(0.12 + (i % 7) as f32 * 0.08),
                    ))
                    .child(
                        el().gap(2.0)
                            .child(
                                text(format!("Session {i}"))
                                    .font_size(13.0)
                                    .font_weight(500.0)
                                    .line_height(18.0),
                            )
                            .child(
                                text(format!("第 {i} 条会话 · 最后更新于 {} 分钟前", i % 59 + 1))
                                    .font_size(12.0)
                                    .line_height(16.0)
                                    .text_color(MUTED),
                            ),
                    )
            })
            .key("rows")
            .w_full()
            .grow(1.0),
        )
}

fn main() -> anyhow::Result<()> {
    run(
        WindowSpec {
            title: "topxui scroll".into(),
            size: Size::new(420.0, 640.0),
            clear: BG,
        },
        Rows { blocked: 0 },
        view,
    )
}
