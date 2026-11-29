use bytemuck::{Pod, Zeroable};

use crate::{Affine, AtlasKind, Color, Corners, GlyphUpload, Point, Rect, Size};

pub(crate) const KIND_QUAD: u32 = 0;
pub(crate) const KIND_SHADOW: u32 = 1;
pub(crate) const KIND_MASK_GLYPH: u32 = 2;
pub(crate) const KIND_COLOR_GLYPH: u32 = 3;

const NO_CLIP: [f32; 4] = [0.0, 0.0, -1.0, -1.0];

/// One primitive for the instanced pipeline, in device pixels of its layer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Instance {
    rect: [f32; 4],
    radii: [f32; 4],
    color0: [f32; 4],
    color1: [f32; 4],
    border_color: [f32; 4],
    border: [f32; 4],
    params: [f32; 4],
    clip_rect: [f32; 4],
    clip_radii: [f32; 4],
    kind: [u32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Solid(Color),
    /// A CSS `linear-gradient`: 0 points up, π/2 points right.
    Linear {
        angle: f32,
        from: Color,
        to: Color,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedRect {
    pub rect: Rect,
    pub radii: Corners,
}

impl RoundedRect {
    pub fn new(rect: Rect, radii: Corners) -> Self {
        Self { rect, radii }
    }

    pub fn translate(self, by: Point) -> Self {
        Self {
            rect: self.rect.translate(by),
            ..self
        }
    }

    /// The overlap of two clips. Only rectangles intersect exactly; the radii of the
    /// smaller clip are kept.
    pub fn intersect(&self, o: &RoundedRect) -> RoundedRect {
        let rect = self.rect.intersect(&o.rect);
        let radii = if self.rect.w * self.rect.h <= o.rect.w * o.rect.h {
            self.radii
        } else {
            o.radii
        };
        RoundedRect { rect, radii }
    }

    fn to_arrays(self) -> ([f32; 4], [f32; 4]) {
        let r = self.rect;
        (
            [r.x, r.y, r.w.max(0.0), r.h.max(0.0)],
            self.radii.to_array(),
        )
    }
}

impl Instance {
    /// A rounded rectangle.
    pub fn quad(rect: Rect, radii: Corners, fill: Fill) -> Self {
        let (color0, color1, params) = match fill {
            Fill::Solid(c) => (c.premultiplied(), [0.0; 4], [0.0; 4]),
            Fill::Linear { angle, from, to } => (
                from.premultiplied(),
                to.premultiplied(),
                [angle, 1.0, 0.0, 0.0],
            ),
        };
        Self {
            rect: [rect.x, rect.y, rect.w, rect.h],
            radii: radii.to_array(),
            color0,
            color1,
            border_color: [0.0; 4],
            border: [0.0; 4],
            params,
            clip_rect: NO_CLIP,
            clip_radii: [0.0; 4],
            kind: [KIND_QUAD, 0, 0, 0],
        }
    }

    /// Adds a border inside the rectangle; widths are top, right, bottom, left. The fill
    /// shows through a translucent border, as CSS draws a `border-box` background.
    pub fn with_border(mut self, widths: [f32; 4], color: Color) -> Self {
        self.border = widths;
        self.border_color = color.premultiplied();
        self
    }

    /// A blurred box shadow of `shape`. `sigma` is the Gaussian's standard deviation (half
    /// a CSS blur radius). With `cutout`, nothing is drawn inside it, as CSS leaves a
    /// shadow out from under its element.
    pub fn shadow(
        shape: Rect,
        radii: Corners,
        color: Color,
        sigma: f32,
        cutout: Option<RoundedRect>,
    ) -> Self {
        let mut i = Self::quad(shape, radii, Fill::Solid(color));
        i.kind = [KIND_SHADOW, 0, 0, 0];
        i.params = [sigma.max(0.0), 0.0, 0.0, 0.0];
        if let Some(c) = cutout {
            let (rect, radii) = c.to_arrays();
            i.color1 = rect;
            i.border = radii;
            i.params[2] = 1.0;
        }
        i
    }

    /// A glyph from an atlas, drawn texel for pixel at `rect`, whose top left corner must lie on
    /// a whole pixel. Mask glyphs take `color`; color glyphs take only its alpha.
    pub fn glyph(rect: Rect, kind: AtlasKind, atlas_x: u32, atlas_y: u32, color: Color) -> Self {
        let mut i = Self::quad(rect, Corners::ZERO, Fill::Solid(color));
        i.color1 = [atlas_x as f32, atlas_y as f32, 0.0, 0.0];
        i.kind = [
            match kind {
                AtlasKind::Mask => KIND_MASK_GLYPH,
                AtlasKind::Color => KIND_COLOR_GLYPH,
            },
            0,
            0,
            0,
        ];
        i
    }

    pub fn clipped(mut self, clip: Option<RoundedRect>) -> Self {
        if let Some(c) = clip {
            let (rect, radii) = c.to_arrays();
            self.clip_rect = rect;
            self.clip_radii = radii;
        }
        self
    }

    pub fn translated(mut self, by: Point) -> Self {
        self.rect[0] += by.x;
        self.rect[1] += by.y;
        if self.clip_rect[2] >= 0.0 {
            self.clip_rect[0] += by.x;
            self.clip_rect[1] += by.y;
        }
        if self.kind[0] == KIND_SHADOW && self.params[2] > 0.0 {
            self.color1[0] += by.x;
            self.color1[1] += by.y;
        }
        self
    }

    /// The bytes of `instances`, for hashing what a layer draws.
    pub fn bytes(instances: &[Instance]) -> &[u8] {
        bytemuck::cast_slice(instances)
    }

    /// The area the instance can touch, in its layer's pixels.
    pub fn bounds(&self) -> Rect {
        let r = Rect::new(self.rect[0], self.rect[1], self.rect[2], self.rect[3]);
        if self.kind[0] == KIND_SHADOW {
            r.outset(3.0 * self.params[0] + 1.0)
        } else {
            r
        }
    }
}

/// What the compositor hands the renderer for one frame: a tree of layers in device pixels.
#[derive(Clone, Debug)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub clear: Color,
    /// `layers[0]` is the root, the size of the frame.
    pub layers: Vec<SceneLayer>,
    /// Glyphs to copy into the atlases before drawing.
    pub uploads: Vec<GlyphUpload>,
}

#[derive(Clone, Debug)]
pub struct SceneLayer {
    /// Stays the same for the same layer across frames, so its texture can be kept.
    pub id: u64,
    /// Changes whenever anything in the layer or below it draws differently. An isolated
    /// layer is drawn again only when it changes.
    pub version: u64,
    /// Where the layer's top left corner sits, in its parent layer's pixels.
    pub origin: Point,
    pub size: Size,
    /// Applied about the layer's origin when it is composited.
    pub transform: Affine,
    pub opacity: f32,
    /// Rounds the layer's own corners, clipping what it holds.
    pub radii: Corners,
    /// Clips the layer, in its parent layer's pixels.
    pub clip: Option<RoundedRect>,
    /// Blurs what lies behind the layer; a standard deviation in device pixels.
    pub backdrop_blur: f32,
    /// Where the backdrop blur shows, in the layer's pixels; the layer's rounded bounds
    /// when not given.
    pub backdrop_shape: Option<RoundedRect>,
    /// Keeps the layer in a texture of its own even when nothing above needs it, so that
    /// later changes to its opacity or transform composite it without drawing it again.
    pub cached: bool,
    pub instances: Vec<Instance>,
    /// Child layers in paint order, each drawn after `after` of this layer's instances.
    pub children: Vec<ChildLayer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildLayer {
    pub index: usize,
    pub after: usize,
}

impl SceneLayer {
    pub fn new(id: u64, origin: Point, size: Size) -> Self {
        Self {
            id,
            version: 0,
            origin,
            size,
            transform: Affine::IDENTITY,
            opacity: 1.0,
            radii: Corners::ZERO,
            clip: None,
            backdrop_blur: 0.0,
            backdrop_shape: None,
            cached: false,
            instances: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Whether the layer is drawn into a texture of its own and composited from it, which
    /// opacity, transforms and backdrop blur need.
    pub fn is_isolated(&self) -> bool {
        self.cached
            || self.opacity < 1.0
            || !self.transform.is_translation()
            || self.backdrop_blur > 0.0
    }
}
