use std::borrow::Cow;
use std::rc::Rc;

use taffy::Overflow;
use taffy::prelude::{
    AlignContent, AlignItems, Dimension, FlexDirection, FlexWrap, LengthPercentage,
    LengthPercentageAuto, Position, Rect as TRect, Size as TSize, Style,
};

use crate::motion::Spring;
use topxui_render::{Color, Corners, Fill, Point};
use topxui_text::{Align, Family, TextStyle};

pub type Key = Cow<'static, str>;

pub(crate) type Handler<S> = Rc<dyn Fn(&mut S)>;
pub(crate) type RowBuilder<S> = Rc<dyn Fn(usize) -> El<S>>;

/// Rows built only where they can be seen: `count` rows of `row_height`, built by `row`.
pub(crate) struct VirtualRows<S> {
    pub(crate) count: usize,
    pub(crate) row_height: f32,
    pub(crate) row: RowBuilder<S>,
}

/// A box shadow, as CSS writes one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

impl Shadow {
    pub const fn new(x: f32, y: f32, blur: f32, spread: f32, color: Color) -> Self {
        Self {
            x,
            y,
            blur,
            spread,
            color,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    /// Top, right, bottom, left.
    pub widths: [f32; 4],
    pub color: Color,
}

/// Translation, then scale and rotation about the element's center, as CSS's
/// `transform-origin: center` does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translate: Point,
    pub scale: f32,
    pub rotate: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translate: Point::ZERO,
            scale: 1.0,
            rotate: 0.0,
        }
    }
}

impl Transform {
    pub fn is_identity(&self) -> bool {
        *self == Transform::default()
    }
}

/// How an element looks: everything it draws that layout does not decide.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub fill: Option<Fill>,
    pub radii: Corners,
    pub border: Option<Border>,
    pub shadows: Vec<Shadow>,
    pub opacity: f32,
    pub transform: Transform,
    pub clip: bool,
    /// A CSS `backdrop-filter: blur()` radius.
    pub backdrop_blur: f32,
    pub layer: bool,
    pub motion: Option<Spring>,
    /// Scrolls its content vertically; the compositor moves it.
    pub scroll_y: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            fill: None,
            radii: Corners::ZERO,
            border: None,
            shadows: Vec::new(),
            opacity: 1.0,
            transform: Transform::default(),
            clip: false,
            backdrop_blur: 0.0,
            layer: false,
            motion: None,
            scroll_y: false,
        }
    }
}

/// An element: a box with layout, a look, children and handlers. Views build a tree of
/// them from state on every change; the runtime keeps what persists between builds.
pub struct El<S> {
    pub(crate) key: Option<Key>,
    pub(crate) style: Style,
    pub(crate) look: Look,
    pub(crate) children: Vec<El<S>>,
    pub(crate) on_press: Option<Handler<S>>,
    pub(crate) label: Option<String>,
    pub(crate) role: Option<&'static str>,
    pub(crate) text: Option<String>,
    pub(crate) text_style: TextOverrides,
    pub(crate) virtual_rows: Option<VirtualRows<S>>,
}

/// Text settings an element passes down to the text inside it, as CSS inherits `font` and
/// `color`. Unset fields come from the parent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextOverrides {
    pub family: Option<Family>,
    pub size: Option<f32>,
    pub weight: Option<f32>,
    pub line_height: Option<Option<f32>>,
    pub letter_spacing: Option<f32>,
    pub align: Option<Align>,
    pub wrap: Option<bool>,
    pub color: Option<Color>,
}

impl TextOverrides {
    pub(crate) fn apply(&self, style: &mut TextStyle, color: &mut Color) {
        if let Some(f) = &self.family {
            style.family = f.clone();
        }
        if let Some(v) = self.size {
            style.size = v;
        }
        if let Some(v) = self.weight {
            style.weight = v;
        }
        if let Some(v) = self.line_height {
            style.line_height = v;
        }
        if let Some(v) = self.letter_spacing {
            style.letter_spacing = v;
        }
        if let Some(v) = self.align {
            style.align = v;
        }
        if let Some(v) = self.wrap {
            style.wrap = v;
        }
        if let Some(c) = self.color {
            *color = c;
        }
    }
}

/// A box that stacks its children in a column, like a `div` with `display: flex;
/// flex-direction: column`.
pub fn el<S>() -> El<S> {
    El {
        key: None,
        style: Style {
            flex_direction: FlexDirection::Column,
            ..Style::DEFAULT
        },
        look: Look::default(),
        children: Vec::new(),
        on_press: None,
        label: None,
        role: None,
        text: None,
        text_style: TextOverrides::default(),
        virtual_rows: None,
    }
}

/// A vertical list of `count` rows, each `row_height` tall, that builds only the rows near
/// what can be seen. It scrolls like [`El::scroll_y`]; while the app thread builds rows that
/// came into view, the compositor keeps scrolling through the rows already built.
pub fn virtual_list<S>(
    count: usize,
    row_height: f32,
    row: impl Fn(usize) -> El<S> + 'static,
) -> El<S> {
    let mut e = el().scroll_y();
    e.virtual_rows = Some(VirtualRows {
        count,
        row_height,
        row: Rc::new(row),
    });
    e
}

/// A run of text, set in the style it inherits unless told otherwise.
pub fn text<S>(content: impl Into<String>) -> El<S> {
    let mut e = el();
    e.text = Some(content.into());
    e
}

pub fn col<S>() -> El<S> {
    el()
}

pub fn row<S>() -> El<S> {
    el().row()
}

fn len(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

impl<S> El<S> {
    /// Identifies the element among its siblings, so it keeps its state and animates when
    /// siblings come and go.
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn role(mut self, role: &'static str) -> Self {
        self.role = Some(role);
        self
    }

    pub fn child(mut self, child: El<S>) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = El<S>>) -> Self {
        self.children.extend(children);
        self
    }

    pub fn on_press(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }

    // Layout.

    pub fn row(mut self) -> Self {
        self.style.flex_direction = FlexDirection::Row;
        self
    }

    pub fn col(mut self) -> Self {
        self.style.flex_direction = FlexDirection::Column;
        self
    }

    pub fn wrap(mut self) -> Self {
        self.style.flex_wrap = FlexWrap::Wrap;
        self
    }

    pub fn w(mut self, v: f32) -> Self {
        self.style.size.width = Dimension::length(v);
        self
    }

    pub fn h(mut self, v: f32) -> Self {
        self.style.size.height = Dimension::length(v);
        self
    }

    pub fn size(self, w: f32, h: f32) -> Self {
        self.w(w).h(h)
    }

    pub fn w_full(mut self) -> Self {
        self.style.size.width = Dimension::percent(1.0);
        self
    }

    pub fn h_full(mut self) -> Self {
        self.style.size.height = Dimension::percent(1.0);
        self
    }

    pub fn min_w(mut self, v: f32) -> Self {
        self.style.min_size.width = LengthPercentageAuto::length(v);
        self
    }

    pub fn min_h(mut self, v: f32) -> Self {
        self.style.min_size.height = LengthPercentageAuto::length(v);
        self
    }

    pub fn max_w(mut self, v: f32) -> Self {
        self.style.max_size.width = LengthPercentageAuto::length(v);
        self
    }

    pub fn grow(mut self, v: f32) -> Self {
        self.style.flex_grow = v;
        self
    }

    pub fn shrink(mut self, v: f32) -> Self {
        self.style.flex_shrink = v;
        self
    }

    pub fn padding(mut self, v: f32) -> Self {
        self.style.padding = TRect {
            left: len(v),
            right: len(v),
            top: len(v),
            bottom: len(v),
        };
        self
    }

    pub fn px(mut self, v: f32) -> Self {
        self.style.padding.left = len(v);
        self.style.padding.right = len(v);
        self
    }

    pub fn py(mut self, v: f32) -> Self {
        self.style.padding.top = len(v);
        self.style.padding.bottom = len(v);
        self
    }

    pub fn gap(mut self, v: f32) -> Self {
        self.style.gap = TSize {
            width: len(v),
            height: len(v),
        };
        self
    }

    pub fn items_center(mut self) -> Self {
        self.style.align_items = AlignItems::CENTER;
        self
    }

    pub fn items_start(mut self) -> Self {
        self.style.align_items = AlignItems::START;
        self
    }

    pub fn items_end(mut self) -> Self {
        self.style.align_items = AlignItems::END;
        self
    }

    pub fn justify_center(mut self) -> Self {
        self.style.justify_content = AlignContent::CENTER;
        self
    }

    pub fn justify_between(mut self) -> Self {
        self.style.justify_content = AlignContent::SPACE_BETWEEN;
        self
    }

    pub fn justify_end(mut self) -> Self {
        self.style.justify_content = AlignContent::END;
        self
    }

    /// Centers children on both axes.
    pub fn center(self) -> Self {
        self.items_center().justify_center()
    }

    // Text, for this element's text and the text inside it.

    pub fn font_size(mut self, px: f32) -> Self {
        self.text_style.size = Some(px);
        self
    }

    pub fn font_weight(mut self, weight: f32) -> Self {
        self.text_style.weight = Some(weight);
        self
    }

    pub fn line_height(mut self, px: f32) -> Self {
        self.text_style.line_height = Some(Some(px));
        self
    }

    pub fn letter_spacing(mut self, px: f32) -> Self {
        self.text_style.letter_spacing = Some(px);
        self
    }

    pub fn text_color(mut self, color: Color) -> Self {
        self.text_style.color = Some(color);
        self
    }

    pub fn mono(mut self) -> Self {
        self.text_style.family = Some(Family::Mono);
        self
    }

    pub fn font_family(mut self, css: impl Into<String>) -> Self {
        self.text_style.family = Some(Family::Css(css.into()));
        self
    }

    pub fn text_center(mut self) -> Self {
        self.text_style.align = Some(Align::Center);
        self
    }

    pub fn text_end(mut self) -> Self {
        self.text_style.align = Some(Align::End);
        self
    }

    /// Keeps the text on one line, as `white-space: nowrap`.
    pub fn nowrap(mut self) -> Self {
        self.text_style.wrap = Some(false);
        self
    }

    /// Takes the element out of the flow, placed at (`x`, `y`) inside its parent.
    pub fn absolute(mut self, x: f32, y: f32) -> Self {
        self.style.position = Position::Absolute;
        self.style.inset.left = LengthPercentageAuto::length(x);
        self.style.inset.top = LengthPercentageAuto::length(y);
        self
    }

    // Look.

    pub fn fill(mut self, color: Color) -> Self {
        self.look.fill = Some(Fill::Solid(color));
        self
    }

    /// A CSS `linear-gradient(<degrees>deg, from, to)`.
    pub fn gradient(mut self, degrees: f32, from: Color, to: Color) -> Self {
        self.look.fill = Some(Fill::Linear {
            angle: degrees.to_radians(),
            from,
            to,
        });
        self
    }

    pub fn radius(mut self, r: f32) -> Self {
        self.look.radii = Corners::all(r);
        self
    }

    pub fn radii(mut self, radii: Corners) -> Self {
        self.look.radii = radii;
        self
    }

    pub fn border(mut self, width: f32, color: Color) -> Self {
        self.look.border = Some(Border {
            widths: [width; 4],
            color,
        });
        self.style.border = TRect {
            left: len(width),
            right: len(width),
            top: len(width),
            bottom: len(width),
        };
        self
    }

    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.look.shadows.push(shadow);
        self
    }

    pub fn opacity(mut self, o: f32) -> Self {
        self.look.opacity = o.clamp(0.0, 1.0);
        self
    }

    pub fn scale(mut self, s: f32) -> Self {
        self.look.transform.scale = s;
        self
    }

    pub fn rotate(mut self, radians: f32) -> Self {
        self.look.transform.rotate = radians;
        self
    }

    pub fn translate(mut self, x: f32, y: f32) -> Self {
        self.look.transform.translate = Point::new(x, y);
        self
    }

    /// Clips children to the element's rounded bounds (`overflow: hidden`).
    /// Scrolls the content vertically within the element, clipped to its rounded bounds. The
    /// compositor moves the content, so scrolling never waits for the app thread.
    pub fn scroll_y(mut self) -> Self {
        self.style.overflow.y = Overflow::Scroll;
        self.style.overflow.x = Overflow::Hidden;
        self.look.scroll_y = true;
        self.look.clip = true;
        self
    }

    pub fn clip(mut self) -> Self {
        self.look.clip = true;
        self
    }

    pub fn backdrop_blur(mut self, radius: f32) -> Self {
        self.look.backdrop_blur = radius.max(0.0);
        self
    }

    /// Draws the element into a layer of its own, so changes to its opacity and transform
    /// do not draw its contents again.
    pub fn layer(mut self) -> Self {
        self.look.layer = true;
        self
    }

    /// Animates changes to the element's position, size, opacity, transform and fill with
    /// `spring`.
    pub fn motion(mut self, spring: Spring) -> Self {
        self.look.motion = Some(spring);
        self
    }
}
