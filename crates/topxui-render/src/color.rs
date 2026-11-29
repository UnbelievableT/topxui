/// An sRGB-encoded color with straight alpha, as CSS writes it. Blending happens on the
/// encoded values, the way a browser composites a page, so screens match TopxAI Desktop's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }

    /// Parses `#rgb`, `#rgba`, `#rrggbb` and `#rrggbbaa`.
    pub fn hex(s: &str) -> Option<Self> {
        let s = s.strip_prefix('#')?;
        let digit = |i: usize| u8::from_str_radix(s.get(i..i + 1)?, 16).ok();
        let pair = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
        let (r, g, b, a) = match s.len() {
            3 | 4 => {
                let one = |i| digit(i).map(|v| v * 17);
                (
                    one(0)?,
                    one(1)?,
                    one(2)?,
                    if s.len() == 4 { one(3)? } else { 255 },
                )
            }
            6 | 8 => (
                pair(0)?,
                pair(2)?,
                pair(4)?,
                if s.len() == 8 { pair(6)? } else { 255 },
            ),
            _ => return None,
        };
        Some(Self::rgba(
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        ))
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn multiply_alpha(self, f: f32) -> Self {
        Self {
            a: self.a * f,
            ..self
        }
    }

    pub fn premultiplied(self) -> [f32; 4] {
        [self.r * self.a, self.g * self.a, self.b * self.a, self.a]
    }

    pub fn lerp(self, to: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color::rgba(
            m(self.r, to.r),
            m(self.g, to.g),
            m(self.b, to.b),
            m(self.a, to.a),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_css_hex_forms() {
        assert_eq!(Color::hex("#fff"), Some(Color::WHITE));
        assert_eq!(Color::hex("#00000000"), Some(Color::TRANSPARENT));
        assert_eq!(
            Color::hex("#faf9f6").map(|c| (c.r * 255.0).round() as u8),
            Some(0xfa)
        );
        assert_eq!(Color::hex("faf9f6"), None);
        assert_eq!(Color::hex("#12345"), None);
    }
}
