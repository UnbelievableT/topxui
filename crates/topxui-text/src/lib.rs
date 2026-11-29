//! Text for topxui: shaping and line breaking with Parley on the app thread, and glyphs drawn
//! the way the system draws them, kept in atlases on the compositor thread.

#[cfg(target_os = "macos")]
mod coretext;
mod layout;
mod raster;

pub use layout::{
    Align, Family, FontRef, GlyphRun, LineBox, PositionedGlyph, Shaped, TextLayout, TextStyle,
    TextSystem,
};
pub use raster::{GlyphCache, GlyphSlot, SUBPIXEL_STEPS};
