use std::borrow::Cow;

use parley::{
    Alignment, AlignmentOptions, FontContext, FontData, FontFamily, FontVariations, FontWeight,
    Layout, LayoutContext, LineHeight, PositionedLayoutItem, StyleProperty,
};

/// The family stacks of TopxAI Desktop on macOS: the system font for Latin text, PingFang
/// SC for Chinese, then the generic fallbacks (`ui/desktop/src/utils/appearancePreferences.ts`).
const SANS_STACK: &str = "system-ui, 'PingFang SC', 'Hiragino Sans GB', sans-serif";
const MONO_STACK: &str =
    "'JetBrains Mono Variable', 'SF Mono', Menlo, 'PingFang SC', ui-monospace, monospace";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum Family {
    #[default]
    Sans,
    Mono,
    /// A CSS family list, such as `"'Manrope Variable', system-ui"`.
    Css(String),
}

impl Family {
    fn stack(&self) -> &str {
        match self {
            Family::Sans => SANS_STACK,
            Family::Mono => MONO_STACK,
            Family::Css(s) => s,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// How a run of text is set. Sizes are logical pixels, as CSS pixels are.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub family: Family,
    pub size: f32,
    pub weight: f32,
    /// The height of each line; the font's own line height when `None`, as CSS's `normal`.
    pub line_height: Option<f32>,
    pub letter_spacing: f32,
    pub align: Align,
    /// Breaks lines to fit the width; otherwise the text stays on one line per paragraph.
    pub wrap: bool,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            family: Family::Sans,
            size: 14.0,
            weight: 400.0,
            line_height: None,
            letter_spacing: 0.0,
            align: Align::Start,
            wrap: true,
        }
    }
}

/// A font face: its file's bytes and its index in a collection.
#[derive(Clone, Debug)]
pub struct FontRef {
    pub data: FontData,
}

impl FontRef {
    /// Stays the same for the same face, for caching what is made from it.
    pub fn id(&self) -> (u64, u32) {
        (self.data.data.id(), self.data.index)
    }

    pub fn bytes(&self) -> &[u8] {
        self.data.data.data()
    }

    pub fn index(&self) -> u32 {
        self.data.index
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    pub id: u32,
    /// From the left edge of the text, in logical pixels.
    pub x: f32,
    /// The baseline, from the top edge of the text, in logical pixels.
    pub y: f32,
}

/// Glyphs set in one face at one size.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub font: FontRef,
    pub size: f32,
    /// Variable font axes, as tags and user-space values.
    pub variations: Vec<([u8; 4], f32)>,
    pub embolden: bool,
    pub skew: Option<f32>,
    pub glyphs: Vec<PositionedGlyph>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineBox {
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
}

/// Text shaped, broken into lines and aligned: what drawing needs, free of the contexts that
/// made it, so it can cross to the compositor thread.
#[derive(Clone, Debug, Default)]
pub struct TextLayout {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<LineBox>,
    pub runs: Vec<GlyphRun>,
}

/// Text shaped once, ready to be broken into lines at any width.
pub struct Shaped {
    layout: Layout<()>,
    style: TextStyle,
    last_width: Option<Option<f32>>,
    /// The unrounded ascent and descent of the first available font of the style.
    primary: Option<(f32, f32)>,
}

impl Shaped {
    /// The size the text takes when lines break at `max_width` (no limit when `None`).
    pub fn measure(&mut self, max_width: Option<f32>) -> (f32, f32) {
        self.break_lines(max_width);
        (self.layout.width(), self.layout.height())
    }

    /// The narrowest and widest the text can be laid out: breaking at every opportunity,
    /// and not breaking at all.
    pub fn content_widths(&self) -> (f32, f32) {
        let w = self.layout.calculate_content_widths();
        (w.min, w.max)
    }

    /// Lays the text out in a box `width` wide.
    pub fn finish(&mut self, width: f32) -> TextLayout {
        self.break_lines(Some(width));
        let align = match self.style.align {
            Align::Start => Alignment::Start,
            Align::Center => Alignment::Center,
            Align::End => Alignment::End,
        };
        self.layout
            .set_alignment(align, AlignmentOptions::default());

        // Chromium centers the primary font's unrounded ascent and descent in the line
        // (`(line height + ascent - descent) / 2`) and lands an eighth of a pixel above that
        // when it snaps the baseline to device pixels; measured against Chrome on macOS over
        // nine sizes and ten line heights each, at 1x and 2x.
        let mut lines = Vec::new();
        let mut runs = Vec::new();
        let mut top = 0.0;
        for line in self.layout.lines() {
            let m = line.metrics();
            let baseline = match self.primary {
                Some((a, d)) => top + (m.line_height + a - d) / 2.0 - 0.125,
                None => m.baseline,
            };
            let shift = baseline - m.baseline;
            lines.push(LineBox {
                top,
                height: m.line_height,
                baseline,
            });
            top += m.line_height;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let synthesis = run.synthesis();
                let mut variations: Vec<([u8; 4], f32)> = synthesis
                    .variation_settings()
                    .iter()
                    .map(|(t, v)| (t.to_be_bytes(), *v))
                    .collect();
                // CoreText starts a face loaded from data at its lightest instance, not at its
                // default, so the axes shaping assumed are spelled out.
                if !variations.iter().any(|(t, _)| t == b"wght") {
                    variations.push((*b"wght", self.style.weight));
                }
                if !variations.iter().any(|(t, _)| t == b"opsz") {
                    variations.push((*b"opsz", run.font_size()));
                }
                runs.push(GlyphRun {
                    font: FontRef {
                        data: run.font().clone(),
                    },
                    size: run.font_size(),
                    variations,
                    embolden: synthesis.embolden(),
                    skew: synthesis.skew(),
                    glyphs: glyph_run
                        .positioned_glyphs()
                        .map(|g| PositionedGlyph {
                            id: g.id,
                            x: g.x,
                            y: g.y + shift,
                        })
                        .collect(),
                });
            }
        }
        TextLayout {
            width: self.layout.width().min(width.max(0.0)).max(0.0),
            height: self.layout.height(),
            lines,
            runs,
        }
    }

    fn break_lines(&mut self, max_width: Option<f32>) {
        let max_width = if self.style.wrap { max_width } else { None };
        if self.last_width != Some(max_width) {
            self.layout.break_all_lines(max_width);
            self.last_width = Some(max_width);
        }
    }
}

/// Fonts and the scratch space for shaping. One per app thread.
pub struct TextSystem {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    primary: std::collections::HashMap<(Family, u32, u32), Option<(f32, f32)>>,
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSystem {
    pub fn new() -> Self {
        Self {
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
            primary: Default::default(),
        }
    }

    /// Shapes `text` in `style`. Variable fonts with an optical size axis take the font
    /// size, as browsers do with `font-optical-sizing: auto`.
    pub fn shape(&mut self, text: &str, style: &TextStyle) -> Shaped {
        let primary = self.primary_metrics(style);
        let mut b = self
            .layouts
            .ranged_builder(&mut self.fonts, text, 1.0, true);
        b.push_default(StyleProperty::FontFamily(FontFamily::Source(
            Cow::Borrowed(style.family.stack()),
        )));
        b.push_default(StyleProperty::FontSize(style.size));
        b.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
        b.push_default(StyleProperty::LineHeight(match style.line_height {
            Some(h) => LineHeight::Absolute(h),
            None => LineHeight::NORMAL,
        }));
        if style.letter_spacing != 0.0 {
            b.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
        }
        if style.family == Family::Sans {
            push_cjk_weight(&mut b, text, style.weight);
        }
        let opsz = format!("\"opsz\" {}", style.size);
        b.push_default(StyleProperty::FontVariations(FontVariations::Source(
            Cow::Owned(opsz),
        )));
        let layout = b.build(text);
        Shaped {
            layout,
            style: style.clone(),
            last_width: None,
            primary,
        }
    }

    fn primary_metrics(&mut self, style: &TextStyle) -> Option<(f32, f32)> {
        let key = (
            style.family.clone(),
            style.size.to_bits(),
            style.weight.to_bits(),
        );
        if let Some(m) = self.primary.get(&key) {
            return *m;
        }
        let mut b = self
            .layouts
            .ranged_builder(&mut self.fonts, " ", 1.0, false);
        b.push_default(StyleProperty::FontFamily(FontFamily::Source(
            Cow::Borrowed(style.family.stack()),
        )));
        b.push_default(StyleProperty::FontSize(style.size));
        b.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
        let layout: Layout<()> = b.build(" ");
        let m = layout.root_span_metrics().map(|m| (m.ascent, m.descent));
        self.primary.insert(key, m);
        m
    }

    /// Shapes and lays out `text` in one step.
    pub fn layout(&mut self, text: &str, style: &TextStyle, max_width: Option<f32>) -> TextLayout {
        let mut shaped = self.shape(text, style);
        let (w, _) = shaped.measure(max_width);
        shaped.finish(max_width.unwrap_or(w))
    }
}

/// The weight PingFang SC is set in for a requested weight, as TopxAI Desktop's
/// `TopxAI PingFang` faces declare them (`ui/desktop/src/styles/main.css`): Regular runs to
/// 499 and Medium to 599, so Chinese beside 450 Latin text stays Regular where plain CSS
/// matching would take the next face up.
fn cjk_weight(weight: f32) -> f32 {
    match weight {
        w if w < 350.0 => 300.0,
        w if w < 500.0 => 400.0,
        w if w < 600.0 => 500.0,
        _ => 600.0,
    }
}

/// The `unicode-range` of the desktop's `TopxAI PingFang` faces.
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3040..=0x30FF | 0x3100..=0x312F | 0x3190..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF
        | 0x20000..=0x2FA1F)
}

fn push_cjk_weight(b: &mut parley::RangedBuilder<'_, ()>, text: &str, weight: f32) {
    let stepped = cjk_weight(weight);
    if stepped == weight {
        return;
    }
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (start, is_cjk(c) && i < text.len()) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                b.push(StyleProperty::FontWeight(FontWeight::new(stepped)), s..i);
                start = None;
            }
            _ => {}
        }
    }
}
