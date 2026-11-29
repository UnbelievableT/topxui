//! Writes `sample.html` and `topxui.png` into the directory given (default
//! `target/text-sample`). `TEXT_SAMPLE=grid` sets one line per size and line height;
//! `TEXT_SCALE` sets the device scale (default 2).

use std::path::PathBuf;

use topxui::Size;
use topxui_tooling::Headless;
use topxui_tooling::text_sample::{BG, WIDTH, height, html, view};

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/text-sample".into()),
    );
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("sample.html"), html())?;
    let scale: f32 = std::env::var("TEXT_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2.0);
    let mut h = Headless::new((), view, Size::new(WIDTH, height()), scale).with_clear(BG);
    h.snapshot().write_png(&dir.join("topxui.png"))?;
    println!("{} {}", WIDTH, height());
    Ok(())
}
