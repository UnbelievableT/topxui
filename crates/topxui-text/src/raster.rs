use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use topxui_render::{AtlasKind, GlyphUpload, ShelfAllocator};

use crate::layout::{FontRef, GlyphRun};

/// Horizontal positions a glyph is drawn at within a pixel, as Chromium does on macOS.
pub const SUBPIXEL_STEPS: u32 = 4;

pub(crate) struct RasterRequest<'a> {
    pub(crate) font: &'a FontRef,
    pub(crate) glyph: u32,
    /// In device pixels.
    pub(crate) size: f32,
    pub(crate) variations: &'a [([u8; 4], f32)],
    /// How far right of a whole pixel the pen is, in device pixels.
    pub(crate) offset_x: f32,
}

/// A drawn glyph: `left` from the pen and `top` above the baseline to its bitmap's corner.
pub(crate) struct Raster {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) color: bool,
    pub(crate) data: Vec<u8>,
}

pub(crate) trait Rasterizer: Send {
    fn raster(&mut self, req: &RasterRequest<'_>) -> Option<Raster>;
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct GlyphKey {
    face: (u64, u32),
    glyph: u32,
    size: u32,
    subpixel: u32,
    variations: u64,
}

/// Where a glyph sits in an atlas and how to place it against the pen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlyphSlot {
    pub kind: AtlasKind,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

/// Draws glyphs on first use and keeps them in the atlases. It lives on the compositor
/// thread; what it draws reaches the GPU through [`GlyphCache::take_uploads`].
pub struct GlyphCache {
    rasterizer: Box<dyn Rasterizer>,
    mask: ShelfAllocator,
    color: ShelfAllocator,
    slots: HashMap<GlyphKey, Option<GlyphSlot>>,
    uploads: Vec<GlyphUpload>,
}

impl Default for GlyphCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphCache {
    pub fn new() -> Self {
        Self {
            rasterizer: platform_rasterizer(),
            mask: ShelfAllocator::default(),
            color: ShelfAllocator::default(),
            slots: HashMap::new(),
            uploads: Vec::new(),
        }
    }

    /// The atlas slot of `glyph` from `run` at `scale`, drawn `offset_x` device pixels right
    /// of a whole pixel. `None` for glyphs that draw nothing, such as spaces.
    pub fn get(
        &mut self,
        run: &GlyphRun,
        glyph: u32,
        scale: f32,
        offset_x: f32,
    ) -> Option<GlyphSlot> {
        let subpixel = ((offset_x * SUBPIXEL_STEPS as f32).floor() as u32).min(SUBPIXEL_STEPS - 1);
        let size = run.size * scale;
        let mut h = DefaultHasher::new();
        for (t, v) in &run.variations {
            t.hash(&mut h);
            v.to_bits().hash(&mut h);
        }
        let key = GlyphKey {
            face: run.font.id(),
            glyph,
            size: (size * 64.0).round() as u32,
            subpixel,
            variations: h.finish(),
        };
        if let Some(slot) = self.slots.get(&key) {
            return *slot;
        }
        let raster = self.rasterizer.raster(&RasterRequest {
            font: &run.font,
            glyph,
            size,
            variations: &run.variations,
            offset_x: subpixel as f32 / SUBPIXEL_STEPS as f32,
        });
        let slot = raster.and_then(|r| self.place(r));
        self.slots.insert(key, slot);
        slot
    }

    /// The glyph pixels drawn since the last call, to upload before the next frame draws.
    pub fn take_uploads(&mut self) -> Vec<GlyphUpload> {
        std::mem::take(&mut self.uploads)
    }

    fn place(&mut self, r: Raster) -> Option<GlyphSlot> {
        let kind = if r.color {
            AtlasKind::Color
        } else {
            AtlasKind::Mask
        };
        let allocator = match kind {
            AtlasKind::Mask => &mut self.mask,
            AtlasKind::Color => &mut self.color,
        };
        let (x, y) = match allocator.allocate(r.width, r.height) {
            Some(p) => p,
            None => {
                allocator.clear();
                self.slots.retain(|_, s| s.is_none_or(|s| s.kind != kind));
                allocator.allocate(r.width, r.height)?
            }
        };
        self.uploads.push(GlyphUpload {
            kind,
            x,
            y,
            width: r.width,
            height: r.height,
            data: r.data,
        });
        Some(GlyphSlot {
            kind,
            x,
            y,
            width: r.width,
            height: r.height,
            left: r.left,
            top: r.top,
        })
    }
}

#[cfg(target_os = "macos")]
fn platform_rasterizer() -> Box<dyn Rasterizer> {
    Box::new(crate::coretext::CoreTextRasterizer::new())
}

#[cfg(not(target_os = "macos"))]
fn platform_rasterizer() -> Box<dyn Rasterizer> {
    struct Nothing;
    impl Rasterizer for Nothing {
        fn raster(&mut self, _: &RasterRequest<'_>) -> Option<Raster> {
            None
        }
    }
    Box::new(Nothing)
}
