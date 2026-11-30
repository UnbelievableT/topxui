//! TopxAI's UI framework.
//!
//! A view is a function from state to a tree of [`El`]ements. The [`App`] runs it on the app
//! thread whenever the state changes, lays the result out with Taffy and commits it. The
//! [`Compositor`] takes each commit, runs springs between commits, and turns the tree into
//! the layers `topxui-render` draws.

mod compositor;
mod element;
mod motion;
mod runtime;
mod scroll;
mod tree;

pub use compositor::Compositor;
pub use element::{
    Border, El, Key, Look, Shadow, TextOverrides, Transform, col, el, row, text, virtual_list,
};
pub use motion::Spring;
pub use runtime::{App, Event};
pub use scroll::{ScrollInput, ScrollPhase};
pub use tree::{NodeId, PaintNode, PaintTree, ScrollExtent, TextBlock};

pub use topxui_render::{Color, Corners, Fill, Point, Rect, Size};
pub use topxui_text::{Align, Family, TextStyle};
