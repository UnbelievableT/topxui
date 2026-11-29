/// The side of each glyph atlas texture, in texels.
pub const ATLAS_SIZE: u32 = 2048;

/// Which atlas a glyph lives in: coverage masks tinted by the text color, or color glyphs
/// such as emoji drawn as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AtlasKind {
    Mask,
    Color,
}

/// New glyph pixels for an atlas: one byte per texel for masks, premultiplied RGBA for color.
#[derive(Clone, Debug)]
pub struct GlyphUpload {
    pub kind: AtlasKind,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Packs rectangles into shelves of an [`ATLAS_SIZE`] square, left to right, top to bottom.
#[derive(Debug, Default)]
pub struct ShelfAllocator {
    shelves: Vec<Shelf>,
}

#[derive(Debug)]
struct Shelf {
    y: u32,
    height: u32,
    used: u32,
}

impl ShelfAllocator {
    /// A place for a `w` × `h` rectangle with a texel of space around it, or `None` when the
    /// atlas is full.
    pub fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + 1, h + 1);
        if w > ATLAS_SIZE || h > ATLAS_SIZE {
            return None;
        }
        let best = self
            .shelves
            .iter_mut()
            .filter(|s| s.height >= h && s.height <= h + h / 2 + 2 && ATLAS_SIZE - s.used >= w)
            .min_by_key(|s| s.height);
        if let Some(shelf) = best {
            let x = shelf.used;
            shelf.used += w;
            return Some((x, shelf.y));
        }
        let y = self.shelves.last().map_or(0, |s| s.y + s.height);
        if y + h > ATLAS_SIZE {
            return None;
        }
        self.shelves.push(Shelf {
            y,
            height: h,
            used: w,
        });
        Some((0, y))
    }

    pub fn clear(&mut self) {
        self.shelves.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_do_not_overlap_and_a_full_atlas_says_so() {
        let mut a = ShelfAllocator::default();
        let mut placed = Vec::new();
        while let Some((x, y)) = a.allocate(30, 40) {
            placed.push((x, y));
        }
        assert!(placed.len() > 1000);
        for (i, &(x0, y0)) in placed.iter().enumerate() {
            for &(x1, y1) in &placed[i + 1..] {
                assert!(x0 + 30 <= x1 || x1 + 30 <= x0 || y0 + 40 <= y1 || y1 + 40 <= y0);
            }
        }
        a.clear();
        assert_eq!(a.allocate(30, 40), Some((0, 0)));
    }
}
