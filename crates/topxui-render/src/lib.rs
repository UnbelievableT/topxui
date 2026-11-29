//! Layers, compositing and the GPU renderer of topxui.
//!
//! A [`Scene`] is a tree of layers holding instanced primitives in device pixels. The
//! [`Renderer`] draws it with one instanced pipeline for rounded rectangles, borders,
//! gradients and shadows, draws isolated layers (opacity, transforms, backdrop blur) into
//! textures it keeps between frames, and composites them.

mod atlas;
mod color;
mod geometry;
mod gpu;
mod image;
mod renderer;
mod scene;

pub use atlas::{ATLAS_SIZE, AtlasKind, GlyphUpload, ShelfAllocator};
pub use color::Color;
pub use geometry::{Affine, Corners, Point, Rect, Size};
pub use gpu::Gpu;
pub use image::Image;
pub use renderer::{FrameStats, Renderer};
pub use scene::{ChildLayer, Fill, Instance, RoundedRect, Scene, SceneLayer};

pub use wgpu;
