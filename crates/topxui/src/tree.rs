use std::collections::HashSet;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};

use taffy::prelude::{AvailableSpace, Dimension, Size as TSize, TaffyTree};
use topxui_render::{Point, Rect, Size};

use crate::element::{El, Handler, Key, Look};

/// Identifies an element across builds: derived from its parent's id and its key, or its
/// position among its siblings when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

/// What the compositor needs of one element: no handlers, so it can cross threads.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintNode {
    pub id: NodeId,
    pub key: Option<Key>,
    /// Relative to the parent's top left corner, in logical pixels.
    pub local: Rect,
    pub look: Look,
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
}

pub(crate) fn build<S>(root: El<S>, size: Size) -> (Tree<S>, PaintTree) {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let mut paint = Vec::new();
    let mut tree = Vec::new();
    let mut pending = Vec::new();
    let mut root = root;
    root.style.size = TSize {
        width: Dimension::length(size.w),
        height: Dimension::length(size.h),
    };
    add(
        root,
        None,
        NodeId(0),
        &mut taffy,
        &mut paint,
        &mut tree,
        &mut pending,
    );

    let root_taffy = pending[0].taffy;
    taffy
        .compute_layout(
            root_taffy,
            TSize {
                width: AvailableSpace::Definite(size.w),
                height: AvailableSpace::Definite(size.h),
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
    }
    (Tree { nodes: tree }, PaintTree { size, nodes: paint })
}

fn add<S>(
    el: El<S>,
    parent: Option<usize>,
    id: NodeId,
    taffy: &mut TaffyTree<()>,
    paint: &mut Vec<PaintNode>,
    tree: &mut Vec<TreeNode<S>>,
    pending: &mut Vec<Pending>,
) -> taffy::NodeId {
    let index = paint.len();
    paint.push(PaintNode {
        id,
        key: el.key,
        local: Rect::ZERO,
        look: el.look,
        children: Vec::new(),
    });
    tree.push(TreeNode {
        parent,
        abs: Rect::ZERO,
        on_press: el.on_press,
        label: el.label,
        role: el.role,
    });
    pending.push(Pending {
        taffy: taffy::NodeId::from(0u64),
    });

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
            taffy,
            paint,
            tree,
            pending,
        ));
    }
    let node = taffy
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
