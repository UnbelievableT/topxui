use skrifa::MetadataProvider;
use skrifa::string::StringId;
use topxui_text::{GlyphCache, TextStyle, TextSystem};

fn family(run: &topxui_text::GlyphRun) -> String {
    let font = skrifa::FontRef::from_index(run.font.bytes(), run.font.index()).expect("a font");
    font.localized_strings(StringId::FAMILY_NAME)
        .english_or_first()
        .map(|s| s.chars().collect())
        .unwrap_or_default()
}

#[test]
fn latin_takes_the_system_font_and_chinese_takes_pingfang() {
    let mut text = TextSystem::new();
    let layout = text.layout("Hello 世界", &TextStyle::default(), None);
    let families: Vec<String> = layout.runs.iter().map(family).collect();
    assert_eq!(families[0], "System Font", "SF is the system font");
    assert!(
        families.iter().any(|f| f.contains("PingFang")),
        "{families:?}"
    );
    assert!(
        layout.width > 50.0 && layout.width < 90.0,
        "width {}",
        layout.width
    );
    assert!(
        (16.0..=21.0).contains(&layout.height),
        "height {}",
        layout.height
    );
}

#[test]
fn lines_break_at_the_width_given() {
    let mut text = TextSystem::new();
    let one = text.layout(
        "The quick brown fox jumps over the lazy dog",
        &TextStyle::default(),
        None,
    );
    let wrapped = text.layout(
        "The quick brown fox jumps over the lazy dog",
        &TextStyle::default(),
        Some(120.0),
    );
    assert_eq!(one.lines.len(), 1);
    assert!(wrapped.lines.len() >= 3, "{} lines", wrapped.lines.len());
    assert!(wrapped.width <= 120.0);
}

#[test]
fn coretext_draws_glyphs_into_the_atlas() {
    let mut text = TextSystem::new();
    let layout = text.layout("H😀", &TextStyle::default(), None);
    let mut cache = GlyphCache::new();
    let h = &layout.runs[0];
    let slot = cache.get(h, h.glyphs[0].id, 2.0, 0.0).expect("H draws");
    assert!(slot.width > 10 && slot.height > 18, "{slot:?}");
    assert!(slot.top > 18, "{slot:?}");
    let uploads = cache.take_uploads();
    let ink = uploads[0].data.iter().filter(|&&b| b > 128).count();
    assert!(ink > 60, "the H has {ink} strong pixels");
    let emoji = layout.runs.last().unwrap();
    let slot = cache
        .get(emoji, emoji.glyphs[0].id, 2.0, 0.0)
        .expect("the emoji draws");
    assert_eq!(slot.kind, topxui_render::AtlasKind::Color);
    assert_eq!(
        cache.get(h, h.glyphs[0].id, 2.0, 0.0),
        cache.get(h, h.glyphs[0].id, 2.0, 0.1)
    );
}
