//! Glyphs drawn by CoreText, as Chromium draws them on macOS under
//! `-webkit-font-smoothing: antialiased` (TopxAI Desktop sets it on `body`): grayscale
//! antialiasing, no font smoothing, positioned to a fraction of a pixel.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_core_foundation::{
    CFArray, CFData, CFNumber, CFNumberType, CFRetained, CGFloat, CGPoint, CGRect, CGSize,
    kCFAllocatorNull,
};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromData, CTFontOrientation,
    CTFontSymbolicTraits,
};

use crate::raster::{Raster, RasterRequest, Rasterizer};

struct Face {
    descriptor: CFRetained<CTFontDescriptor>,
    /// The font file the descriptor reads without a copy; kept alive as long as it is.
    _file: crate::layout::FontRef,
}

/// The CoreText objects are used only by the thread that owns the rasterizer.
pub(crate) struct CoreTextRasterizer {
    faces: HashMap<(u64, u32), Option<Face>>,
    fonts: HashMap<FontKey, CFRetained<CTFont>>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FontKey {
    face: (u64, u32),
    size: u32,
    variations: Vec<([u8; 4], u32)>,
}

// SAFETY: CoreText fonts and descriptors are immutable and safe to use from any one thread
// at a time; the rasterizer is only ever used by the thread that owns it.
unsafe impl Send for CoreTextRasterizer {}

impl CoreTextRasterizer {
    pub(crate) fn new() -> Self {
        Self {
            faces: HashMap::new(),
            fonts: HashMap::new(),
        }
    }

    fn font(&mut self, req: &RasterRequest<'_>) -> Option<CFRetained<CTFont>> {
        let face_id = req.font.id();
        let key = FontKey {
            face: face_id,
            size: (req.size * 64.0).round() as u32,
            variations: req
                .variations
                .iter()
                .map(|(t, v)| (*t, v.to_bits()))
                .collect(),
        };
        if let Some(font) = self.fonts.get(&key) {
            return Some(font.clone());
        }
        let face = self
            .faces
            .entry(face_id)
            .or_insert_with(|| load_face(req.font))
            .as_ref()?;
        let mut descriptor = face.descriptor.clone();
        for (tag, value) in req.variations {
            let id = u32::from_be_bytes(*tag) as i32;
            // SAFETY: the pointer is to a live i32 of the type passed.
            let number = unsafe {
                CFNumber::new(
                    None,
                    CFNumberType::SInt32Type,
                    (&id as *const i32).cast::<c_void>(),
                )
            }?;
            // SAFETY: both objects are valid CoreFoundation objects.
            descriptor = unsafe { descriptor.copy_with_variation(&number, *value as CGFloat) };
        }
        // SAFETY: a null matrix means the identity transform.
        let font = unsafe {
            CTFont::with_font_descriptor(&descriptor, req.size as CGFloat, std::ptr::null())
        };
        self.fonts.insert(key, font.clone());
        Some(font)
    }
}

fn load_face(font: &crate::layout::FontRef) -> Option<Face> {
    let bytes = font.bytes();
    // SAFETY: the bytes belong to the font's shared, immutable file data, which `Face` keeps
    // alive for as long as CoreText can read them; the null deallocator leaves them alone.
    let data = unsafe {
        CFData::with_bytes_no_copy(None, bytes.as_ptr(), bytes.len() as _, kCFAllocatorNull)
    }?;
    // SAFETY: `data` is a valid CFData.
    let array: CFRetained<CFArray> = unsafe { CTFontManagerCreateFontDescriptorsFromData(&data) };
    // SAFETY: the array holds font descriptors.
    let array: CFRetained<CFArray<CTFontDescriptor>> = unsafe { CFRetained::cast_unchecked(array) };
    let descriptor = array.get(font.index() as usize)?;
    Some(Face {
        descriptor,
        _file: font.clone(),
    })
}

impl Rasterizer for CoreTextRasterizer {
    fn raster(&mut self, req: &RasterRequest<'_>) -> Option<Raster> {
        let font = self.font(req)?;
        let glyph = u16::try_from(req.glyph).ok()?;
        let mut bounds = CGRect::default();
        // SAFETY: one glyph and room for one rectangle.
        unsafe {
            font.bounding_rects_for_glyphs(
                CTFontOrientation::Default,
                NonNull::from(&glyph),
                &mut bounds,
                1,
            )
        };
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            return None;
        }
        let dx = req.offset_x as CGFloat;
        let x0 = (bounds.origin.x + dx).floor() as i32 - 1;
        let x1 = (bounds.origin.x + bounds.size.width + dx).ceil() as i32 + 1;
        let y0 = bounds.origin.y.floor() as i32 - 1;
        let y1 = (bounds.origin.y + bounds.size.height).ceil() as i32 + 1;
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        // SAFETY: the font is valid.
        let color =
            unsafe { font.symbolic_traits() }.contains(CTFontSymbolicTraits::TraitColorGlyphs);

        let (bytes_per_pixel, space, info) = if color {
            (
                4,
                CGColorSpace::new_device_rgb()?,
                CGImageAlphaInfo::PremultipliedFirst.0 | (2 << 12),
            )
        } else {
            (
                1,
                CGColorSpace::new_device_gray()?,
                CGImageAlphaInfo::None.0,
            )
        };
        let mut data = vec![0u8; w * h * bytes_per_pixel];
        // SAFETY: `data` holds `h` rows of `w * bytes_per_pixel` bytes and outlives the context.
        let cx = unsafe {
            CGBitmapContextCreate(
                data.as_mut_ptr().cast(),
                w,
                h,
                8,
                w * bytes_per_pixel,
                Some(&space),
                info,
            )
        }?;
        draw(
            &cx,
            &font,
            glyph,
            CGPoint {
                x: dx - x0 as CGFloat,
                y: -(y0 as CGFloat),
            },
            color,
            w,
            h,
        );
        drop(cx);

        if color {
            for px in data.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        Some(Raster {
            width: w as u32,
            height: h as u32,
            left: x0,
            top: y1,
            color,
            data,
        })
    }
}

fn draw(cx: &CGContext, font: &CTFont, glyph: u16, at: CGPoint, color: bool, w: usize, h: usize) {
    let all = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: w as CGFloat,
            height: h as CGFloat,
        },
    };
    if !color {
        CGContext::set_gray_fill_color(Some(cx), 0.0, 1.0);
        CGContext::fill_rect(Some(cx), all);
        CGContext::set_gray_fill_color(Some(cx), 1.0, 1.0);
    }
    CGContext::set_should_antialias(Some(cx), true);
    CGContext::set_allows_font_smoothing(Some(cx), false);
    CGContext::set_should_smooth_fonts(Some(cx), false);
    CGContext::set_allows_font_subpixel_positioning(Some(cx), true);
    CGContext::set_should_subpixel_position_fonts(Some(cx), true);
    CGContext::set_allows_font_subpixel_quantization(Some(cx), false);
    CGContext::set_should_subpixel_quantize_fonts(Some(cx), false);
    // SAFETY: one glyph and one position, both live for the call.
    unsafe { font.draw_glyphs(NonNull::from(&glyph), NonNull::from(&at), 1, cx) };
}
