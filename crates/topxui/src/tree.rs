use std::collections::HashSet;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};

use std::sync::Arc;

use taffy::prelude::{AvailableSpace, Dimension, Size as TSize, TaffyTree};
use taffy::{LayoutInput, LayoutOutput, compute_leaf_layout};
use topxui_render::{Color, Point, Rect, Size};
use topxui_text::{Shaped, TextLayout, TextStyle, TextSystem};

use crate::element::{El, Handler, Key, Look};

/// Identifies an element across builds: derived from its parent's id and its key, or its
/// position among its siblings when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

/// Laid-out text and how it is drawn.
#[derive(Clone, Debug)]
pub struct TextBlock {
    pub layout: Arc<TextLayout>,
    pub color: Color,
    /// Where the text starts inside its element (after padding and border).
    pub origin: Point,
}

/// What the compositor needs of one element: no handlers, so it can cross threads.
#[derive(Clone, Debug)]
pub struct PaintNode {
    pub id: NodeId,
    pub key: Option<Key>,
    /// Relative to the parent's top left corner, in logical pixels.
    pub local: Rect,
    pub look: Look,
    pub text: Option<TextBlock>,
    pub children: Vec<usize>,
}

/// A committed build of the view: laid out, in paint order, `nodes[0]` the root.
#[derive(Clone, Debug, Default)]
pub struct PaintTree {
    pub size: Size,
    pub nodes: Vec<PaintNode>,
}

pub(crate) struct TreeNode<S> {
    pub(crate) parent: Option<usize>,
    pub(crate) abs: Rect,
    pub(crate) on_press: Option<Handler<S>>,
    pub(crate) label: Option<String>,
    pub(crate) role: Option<&'static str>,
}

/// The app thread's side of a committed build: absolute bounds and handlers, index for
/// index with the [`PaintTree`].
pub(crate) struct Tree<S> {
    pub(crate) nodes: Vec<TreeNode<S>>,
}

struct Pending {
    taffy: taffy::NodeId,
    /// Index into the shaped texts, for text elements.
    text: Option<usize>,
}

struct Builder<'a> {
    taffy: TaffyTree<usize>,
    texts: Vec<(Shaped, Color)>,
    system: &'a mut TextSystem,
}

pub(crate) fn build<S>(root: El<S>, size: Size, system: &mut TextSystem) -> (Tree<S>, PaintTree) {
    let mut taffy: TaffyTree<usize> = TaffyTree::new();
    taffy.disable_rounding();
    let mut b = Builder {
        taffy,
        texts: Vec::new(),
        system,
    };
    let mut paint = Vec::new();
    let mut tree = Vec::new();
    let mut pending = Vec::new();
    let mut root = root;
    root.style.size = TSize {
        width: Dimension::length(size.w),
        height: Dimension::length(size.h),
    };
    let inherited = (TextStyle::default(), Color::BLACK);
    add(
        root,
        None,
        NodeId(0),
        &inherited,
        &mut b,
        &mut paint,
        &mut tree,
        &mut pending,
    );

    let Builder {
        mut taffy,
        mut texts,
        ..
    } = b;
    taffy
        .compute_layout_with_measure(
            pending[0].taffy,
            TSize {
                width: AvailableSpace::Definite(size.w),
                height: AvailableSpace::Definite(size.h),
            },
            |inputs: LayoutInput, _, context: Option<&mut usize>, style| -> LayoutOutput {
                let text = context.map(|i| &mut texts[*i].0);
                compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known, available| match text {
                        Some(shaped) => {
                            let width = known.width.or(match available.width {
                                AvailableSpace::Definite(w) => Some(w),
                                AvailableSpace::MinContent => Some(0.0),
                                AvailableSpace::MaxContent => None,
                            });
                            let (w, h) = shaped.measure(width);
                            TSize {
                                width: known.width.unwrap_or(w),
                                height: known.height.unwrap_or(h),
                            }
                        }
                        None => TSize::ZERO,
                    },
                )
            },
        )
        .expect("layout of a tree taffy built itself");

    for i in 0..paint.len() {
        let layout = taffy.layout(pending[i].taffy).expect("laid out node");
        let local = Rect::new(
            layout.location.x,
            layout.location.y,
            layout.size.width,
            layout.size.height,
        );
        let parent_origin = tree[i]
            .parent
            .map_or(Point::ZERO, |p: usize| tree[p].abs.origin());
        paint[i].local = local;
        tree[i].abs = local.translate(parent_origin);
        if let Some(t) = pending[i].text {
            let origin = Point::new(
                layout.padding.left + layout.border.left,
                layout.padding.top + layout.border.top,
            );
            let width = layout.size.width - origin.x - layout.padding.right - layout.border.right;
            let (shaped, color) = &mut texts[t];
            paint[i].text = Some(TextBlock {
                layout: Arc::new(shaped.finish(width.max(0.0))),
                color: *color,
                origin,
            });
        }
    }
    (Tree { nodes: tree }, PaintTree { size, nodes: paint })
}

#[allow(clippy::too_many_arguments)]
fn add<S>(
    el: El<S>,
    parent: Option<usize>,
    id: NodeId,
    inherited: &(TextStyle, Color),
    b: &mut Builder<'_>,
    paint: &mut Vec<PaintNode>,
    tree: &mut Vec<TreeNode<S>>,
    pending: &mut Vec<Pending>,
) -> taffy::NodeId {
    let index = paint.len();
    let mut style = inherited.clone();
    el.text_style.apply(&mut style.0, &mut style.1);
    let label = el.label.or_else(|| el.text.clone());
    let role = el.role.or(el.text.as_ref().map(|_| "text"));
    paint.push(PaintNode {
        id,
        key: el.key,
        local: Rect::ZERO,
        look: el.look,
        text: None,
        children: Vec::new(),
    });
    tree.push(TreeNode {
        parent,
        abs: Rect::ZERO,
        on_press: el.on_press,
        label,
        role,
    });
    pending.push(Pending {
        taffy: taffy::NodeId::from(0u64),
        text: None,
    });

    if let Some(content) = el.text {
        let shaped = b.system.shape(&content, &style.0);
        let t = b.texts.len();
        b.texts.push((shaped, style.1));
        pending[index].text = Some(t);
        let node = b
            .taffy
            .new_leaf_with_context(el.style, t)
            .expect("taffy node");
        pending[index].taffy = node;
        return node;
    }

    let mut seen: HashSet<&Key> = HashSet::new();
    let unique: Vec<bool> = el
        .children
        .iter()
        .map(|c| c.key.as_ref().is_some_and(|k| seen.insert(k)))
        .collect();
    let mut child_ids = Vec::with_capacity(el.children.len());
    for (i, (child, unique)) in el.children.into_iter().zip(unique).enumerate() {
        let child_id = child_id(id, child.key.as_ref().filter(|_| unique), i);
        let child_index = paint.len();
        paint[index].children.push(child_index);
        child_ids.push(add(
            child,
            Some(index),
            child_id,
            &style,
            b,
            paint,
            tree,
            pending,
        ));
    }
    let node = b
        .taffy
        .new_with_children(el.style, &child_ids)
        .expect("taffy node");
    pending[index].taffy = node;
    node
}

fn child_id(parent: NodeId, key: Option<&Key>, index: usize) -> NodeId {
    let mut h = DefaultHasher::new();
    parent.0.hash(&mut h);
    match key {
        Some(k) => {
            1u8.hash(&mut h);
            k.hash(&mut h);
        }
        None => {
            0u8.hash(&mut h);
            index.hash(&mut h);
        }
    }
    NodeId(h.finish())
}

impl<S> Tree<S> {
    /// The topmost element with a press handler under `p`, not clipped away.
    pub(crate) fn hit(&self, paint: &PaintTree, p: Point) -> Option<usize> {
        (0..self.nodes.len()).rev().find(|&i| {
            self.nodes[i].on_press.is_some()
                && self.nodes[i].abs.contains(p)
                && self.visible_at(paint, i, p)
        })
    }

    fn visible_at(&self, paint: &PaintTree, i: usize, p: Point) -> bool {
        let mut at = self.nodes[i].parent;
        while let Some(a) = at {
            if paint.nodes[a].look.clip && !self.nodes[a].abs.contains(p) {
                return false;
            }
            at = self.nodes[a].parent;
        }
        true
    }

    pub(crate) fn dump(&self, paint: &PaintTree) -> String {
        let mut out = String::new();
        self.dump_node(paint, 0, 0, &mut out);
        out
    }

    fn dump_node(&self, paint: &PaintTree, i: usize, depth: usize, out: &mut String) {
        let n = &self.nodes[i];
        let r = n.abs;
        let _ = write!(
            out,
            "{:indent$}{}",
            "",
            n.role.unwrap_or("el"),
            indent = depth * 2
        );
        if let Some(k) = &paint.nodes[i].key {
            let _ = write!(out, " #{k}");
        }
        if let Some(l) = &n.label {
            let _ = write!(out, " \"{l}\"");
        }
        let _ = writeln!(out, " [{} {} {}x{}]", r.x, r.y, r.w, r.h);
        for &c in &paint.nodes[i].children {
            self.dump_node(paint, c, depth + 1, out);
        }
    }
}
