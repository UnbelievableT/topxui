use std::collections::HashMap;
use std::sync::Arc;

use topxui_render::{Point, Rect, Size};
use topxui_text::TextSystem;

use crate::element::El;
use crate::tree::{self, NodeId, PaintTree, ScrollMemory, Tree};

type View<S> = Box<dyn Fn(&S) -> El<S>>;

/// Input the app thread handles, in logical pixels of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    PointerMove(Point),
    PointerDown(Point),
    PointerUp(Point),
    Resize(Size),
    /// The compositor scrolled a container to a new offset.
    Scrolled(NodeId, f32),
}

/// The app thread's side of a window: the state, the view that builds elements from it,
/// and the last committed build for hit testing.
pub struct App<S> {
    state: S,
    view: View<S>,
    size: Size,
    tree: Tree<S>,
    paint: Arc<PaintTree>,
    pressed: Option<usize>,
    stale: bool,
    text: TextSystem,
    scroll: ScrollMemory,
}

impl<S> App<S> {
    pub fn new(state: S, view: impl Fn(&S) -> El<S> + 'static, size: Size) -> Self {
        let mut app = Self {
            state,
            view: Box::new(view),
            size,
            tree: Tree {
                nodes: Vec::new(),
                virtual_rows: HashMap::new(),
                viewports: HashMap::new(),
            },
            paint: Arc::default(),
            pressed: None,
            stale: true,
            text: TextSystem::new(),
            scroll: ScrollMemory::default(),
        };
        app.commit();
        app
    }

    pub fn state(&self) -> &S {
        &self.state
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Changes the state; the next [`Self::commit`] builds the view again.
    pub fn update(&mut self, f: impl FnOnce(&mut S)) {
        f(&mut self.state);
        self.stale = true;
    }

    /// Whether state or size changed since the last commit.
    pub fn needs_commit(&self) -> bool {
        self.stale
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::PointerDown(p) => {
                self.pressed = self.tree.hit(&self.paint, &self.scroll.offsets, p);
            }
            Event::PointerUp(p) => {
                let pressed = self.pressed.take();
                if let Some(i) = pressed
                    .filter(|&i| self.tree.hit(&self.paint, &self.scroll.offsets, p) == Some(i))
                    && let Some(handler) = self.tree.nodes[i].on_press.clone()
                {
                    handler(&mut self.state);
                    self.stale = true;
                }
            }
            Event::PointerMove(_) => {}
            Event::Resize(size) => {
                if size != self.size {
                    self.size = size;
                    self.stale = true;
                }
            }
            Event::Scrolled(id, offset) => {
                self.scroll.offsets.insert(id, offset);
                if let Some(rows) = self.tree.virtual_rows.get(&id) {
                    let viewport = self.tree.viewports.get(&id).copied().unwrap_or(self.size.h);
                    let first = (offset / rows.row_height).floor().max(0.0) as usize;
                    let end = ((offset + viewport) / rows.row_height).ceil() as usize;
                    let margin = (viewport / rows.row_height / 2.0).ceil() as usize;
                    let short_above = rows.first > 0 && first < rows.first + margin;
                    let short_below = rows.end < rows.count && end + margin > rows.end;
                    if short_above || short_below {
                        self.stale = true;
                    }
                }
            }
        }
    }

    /// Builds the view from the state, lays it out, and returns what the compositor draws.
    pub fn commit(&mut self) -> Arc<PaintTree> {
        let root = (self.view)(&self.state);
        let (tree, paint) = tree::build(root, self.size, &mut self.text, &self.scroll);
        self.scroll.viewports = tree.viewports.clone();
        self.tree = tree;
        self.paint = Arc::new(paint);
        self.pressed = None;
        self.stale = false;
        self.paint.clone()
    }

    pub fn paint(&self) -> &Arc<PaintTree> {
        &self.paint
    }

    /// Where the element with `key` was laid out, in window coordinates.
    pub fn bounds_of(&self, key: &str) -> Option<Rect> {
        let i = self
            .paint
            .nodes
            .iter()
            .position(|n| n.key.as_deref() == Some(key))?;
        Some(self.tree.shown(&self.paint, &self.scroll.offsets, i))
    }

    /// The committed tree as indented text: role, key, label and bounds of each element.
    pub fn dump(&self) -> String {
        self.tree.dump(&self.paint)
    }
}
