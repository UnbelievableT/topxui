use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use topxui_render::{
    Affine, ChildLayer, Color, Fill, Instance, Point, Rect, RoundedRect, Scene, SceneLayer, Size,
};
use topxui_text::GlyphCache;

use crate::scroll::{ScrollInput, Scrolling};

use crate::element::Look;
use crate::motion::{Spring, Track};
use crate::tree::{NodeId, PaintNode, PaintTree};

const X: usize = 0;
const Y: usize = 1;
const W: usize = 2;
const H: usize = 3;
const OPACITY: usize = 4;
const SCALE: usize = 5;
const ROTATE: usize = 6;
const TX: usize = 7;
const TY: usize = 8;
const PROPS: usize = 9;
/// How close each property must come to its target to count as settled.
const EPSILON: [f32; PROPS] = [0.05, 0.05, 0.05, 0.05, 0.001, 0.0005, 0.0005, 0.05, 0.05];

const ROOT_LAYER: u64 = u64::MAX;

#[derive(Default)]
struct NodeAnim {
    tracks: [Option<Track>; PROPS],
    fill: Option<(Fill, Fill, Track)>,
}

impl NodeAnim {
    fn is_empty(&self) -> bool {
        self.tracks.iter().all(Option::is_none) && self.fill.is_none()
    }

    fn moves_its_layer(&self) -> bool {
        [OPACITY, SCALE, ROTATE]
            .iter()
            .any(|&p| self.tracks[p].is_some())
    }
}

/// Owns the committed tree between commits: runs springs, and turns the tree into the
/// layers the renderer draws. On a window it lives on the compositor thread, so animation
/// never waits for the app thread.
pub struct Compositor {
    paint: Arc<PaintTree>,
    scale: f32,
    clear: Color,
    anims: HashMap<NodeId, NodeAnim>,
    glyphs: GlyphCache,
    scrolling: Scrolling,
    last_now: f64,
    dirty: bool,
}

impl Compositor {
    pub fn new(scale: f32, clear: Color) -> Self {
        Self {
            paint: Arc::default(),
            scale,
            clear,
            anims: HashMap::new(),
            glyphs: GlyphCache::new(),
            scrolling: Scrolling::default(),
            last_now: 0.0,
            dirty: true,
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        if scale != self.scale {
            self.scale = scale;
            self.dirty = true;
        }
    }

    pub fn set_clear(&mut self, clear: Color) {
        if clear != self.clear {
            self.clear = clear;
            self.dirty = true;
        }
    }

    pub fn paint(&self) -> &PaintTree {
        &self.paint
    }

    /// Whether a frame has to be drawn: something changed or a spring is still moving.
    pub fn needs_frame(&self) -> bool {
        self.dirty || !self.anims.is_empty() || self.scrolling.is_moving(self.last_now)
    }

    /// Scrolls the container under the event. The offsets reach the app thread through
    /// [`Compositor::take_scroll_reports`].
    pub fn scroll(&mut self, input: ScrollInput, now: f64) {
        self.last_now = self.last_now.max(now);
        self.scrolling.input(input, now);
        self.dirty = true;
    }

    /// Offsets the compositor moved containers to since the last call, for the app thread.
    pub fn take_scroll_reports(&mut self) -> Vec<(NodeId, f32)> {
        self.scrolling.take_reports()
    }

    /// Takes a new build of the view. Elements with motion that changed start springs from
    /// where they are shown now towards their new values.
    pub fn commit(&mut self, paint: Arc<PaintTree>, now: f64) {
        let old: HashMap<NodeId, &PaintNode> = self.paint.nodes.iter().map(|n| (n.id, n)).collect();
        let mut anims = HashMap::new();
        for node in &paint.nodes {
            let (Some(spring), Some(old)) = (node.look.motion, old.get(&node.id)) else {
                continue;
            };
            let mut anim = self.anims.remove(&node.id).unwrap_or_default();
            retarget(&mut anim, old, node, spring, now);
            if !anim.is_empty() {
                anims.insert(node.id, anim);
            }
        }
        self.anims = anims;
        self.scrolling.commit(&paint);
        self.paint = paint;
        self.dirty = true;
    }

    /// Builds the layers to draw at `now`, and forgets springs that have settled.
    pub fn frame(&mut self, now: f64) -> Scene {
        self.last_now = now;
        self.scrolling.tick(now);
        let offsets = self.scrolling.offsets(now);
        let bars: HashMap<NodeId, f32> = self
            .scrolling
            .states
            .iter()
            .map(|(id, st)| (*id, st.bar(now)))
            .collect();
        let size = self.paint.size;
        let (w, h) = (
            (size.w * self.scale).round() as u32,
            (size.h * self.scale).round() as u32,
        );
        let mut root = SceneLayer::new(ROOT_LAYER, Point::ZERO, Size::new(w as f32, h as f32));
        root.version = 0;
        let mut b = Builder {
            paint: &self.paint,
            anims: &self.anims,
            now,
            scale: self.scale,
            layers: vec![root],
            glyphs: &mut self.glyphs,
            offsets: &offsets,
            bars: &bars,
            hits: Vec::new(),
        };
        if !self.paint.nodes.is_empty() {
            b.walk(0, Point::ZERO, 0, Point::ZERO, None);
        }
        let hits = std::mem::take(&mut b.hits);
        let mut layers = b.layers;
        for i in (0..layers.len()).rev() {
            layers[i].version = version(&layers, i);
        }

        for anim in self.anims.values_mut() {
            for t in &mut anim.tracks {
                if t.is_some_and(|t| t.settled(now)) {
                    *t = None;
                }
            }
            if anim.fill.as_ref().is_some_and(|(_, _, t)| t.settled(now)) {
                anim.fill = None;
            }
        }
        self.anims.retain(|_, a| !a.is_empty());
        self.scrolling.hits = hits;
        self.dirty = false;
        Scene {
            width: w.max(1),
            height: h.max(1),
            clear: self.clear,
            layers,
            uploads: self.glyphs.take_uploads(),
        }
    }
}

fn props(n: &PaintNode) -> [f32; PROPS] {
    let t = n.look.transform;
    [
        n.local.x,
        n.local.y,
        n.local.w,
        n.local.h,
        n.look.opacity,
        t.scale,
        t.rotate,
        t.translate.x,
        t.translate.y,
    ]
}

fn retarget(anim: &mut NodeAnim, old: &PaintNode, new: &PaintNode, spring: Spring, now: f64) {
    let (from, to) = (props(old), props(new));
    for p in 0..PROPS {
        match &mut anim.tracks[p] {
            Some(t) => {
                if t.target() != to[p] {
                    t.retarget(to[p], spring, now);
                }
            }
            None => {
                if (from[p] - to[p]).abs() > EPSILON[p] {
                    anim.tracks[p] = Some(Track::new(from[p], to[p], spring, now, EPSILON[p]));
                }
            }
        }
    }
    let shown = shown_fill(anim, old.look.fill, now);
    if new.look.fill != shown
        && anim
            .fill
            .as_ref()
            .is_none_or(|(_, to, _)| Some(*to) != new.look.fill)
        && let (Some(from), Some(to)) = (shown, new.look.fill)
    {
        anim.fill = Some((from, to, Track::new(0.0, 1.0, spring, now, 0.001)));
    }
}

fn shown_fill(anim: &NodeAnim, fill: Option<Fill>, now: f64) -> Option<Fill> {
    match &anim.fill {
        Some((from, to, t)) => Some(mix_fill(*from, *to, t.value(now))),
        None => fill,
    }
}

fn mix_fill(from: Fill, to: Fill, t: f32) -> Fill {
    let ends = |f: Fill| match f {
        Fill::Solid(c) => (c, c, None),
        Fill::Linear { angle, from, to } => (from, to, Some(angle)),
    };
    let (a0, a1, aa) = ends(from);
    let (b0, b1, ba) = ends(to);
    match (aa, ba) {
        (None, None) => Fill::Solid(a0.lerp(b0, t)),
        _ => Fill::Linear {
            angle: ba.or(aa).unwrap_or(0.0),
            from: a0.lerp(b0, t),
            to: a1.lerp(b1, t),
        },
    }
}

struct Builder<'a> {
    paint: &'a PaintTree,
    anims: &'a HashMap<NodeId, NodeAnim>,
    now: f64,
    scale: f32,
    layers: Vec<SceneLayer>,
    glyphs: &'a mut GlyphCache,
    offsets: &'a HashMap<NodeId, f32>,
    bars: &'a HashMap<NodeId, f32>,
    hits: Vec<(NodeId, Rect)>,
}

impl Builder<'_> {
    fn shown(&self, node: &PaintNode) -> [f32; PROPS] {
        let mut v = props(node);
        if let Some(anim) = self.anims.get(&node.id) {
            for (p, t) in anim.tracks.iter().enumerate() {
                if let Some(t) = t {
                    v[p] = t.value(self.now);
                }
            }
        }
        v
    }

    /// Lays `i` and its subtree into the layer `layer`, whose top left corner sits at
    /// `layer_origin` in window coordinates. `clip` is in that layer's device pixels.
    fn walk(
        &mut self,
        i: usize,
        parent: Point,
        layer: usize,
        layer_origin: Point,
        clip: Option<RoundedRect>,
    ) {
        let paint = self.paint;
        let node = &paint.nodes[i];
        let look = &node.look;
        let v = self.shown(node);
        let anim = self.anims.get(&node.id);
        let fill = anim.map_or(look.fill, |a| shown_fill(a, look.fill, self.now));
        let at = Point::new(parent.x + v[X] + v[TX], parent.y + v[Y] + v[TY]);
        let rect = Rect::new(at.x, at.y, v[W], v[H]);
        if let Some(c) = clip {
            // Nothing of a node outside its clip shows, nor of its children unless they
            // overflow it; scroll containers rely on this to draw only what can be seen.
            let reach = look.shadows.iter().fold(rect, |b, sh| {
                b.union(
                    &rect
                        .offset(sh.x, sh.y)
                        .outset(sh.spread + 1.5 * sh.blur + 1.0),
                )
            });
            let reach = reach
                .translate(Point::new(-layer_origin.x, -layer_origin.y))
                .scale(self.scale);
            let overflows = node.children.iter().any(|&ch| {
                let l = &paint.nodes[ch].local;
                l.x < 0.0 || l.y < 0.0 || l.right() > rect.w || l.bottom() > rect.h
            });
            if reach.intersect(&c.rect).is_empty() && (!overflows || look.clip) {
                return;
            }
        }

        let isolate = look.layer
            || v[OPACITY] < 1.0
            || v[SCALE] != 1.0
            || v[ROTATE] != 0.0
            || look.backdrop_blur > 0.0
            || anim.is_some_and(NodeAnim::moves_its_layer);
        if !isolate {
            self.draw(node, fill, rect, layer, layer_origin, clip);
            return;
        }

        let bounds = look.shadows.iter().fold(rect, |b, s| {
            b.union(&rect.offset(s.x, s.y).outset(s.spread + 1.5 * s.blur + 1.0))
        });
        let origin = Point::new(
            ((bounds.x - layer_origin.x) * self.scale).floor(),
            ((bounds.y - layer_origin.y) * self.scale).floor(),
        );
        let new_origin = Point::new(
            layer_origin.x + origin.x / self.scale,
            layer_origin.y + origin.y / self.scale,
        );
        let size = Size::new(
            ((bounds.right() - new_origin.x) * self.scale).ceil(),
            ((bounds.bottom() - new_origin.y) * self.scale).ceil(),
        );
        let mut l = SceneLayer::new(node.id.0, origin, size);
        let center = Point::new(
            (rect.x + rect.w / 2.0 - new_origin.x) * self.scale,
            (rect.y + rect.h / 2.0 - new_origin.y) * self.scale,
        );
        l.transform = Affine::scale(v[SCALE], v[SCALE])
            .then(Affine::rotate(v[ROTATE]))
            .about(center);
        l.opacity = v[OPACITY].clamp(0.0, 1.0);
        l.cached = look.layer || anim.is_some_and(NodeAnim::moves_its_layer);
        l.clip = clip;
        if look.backdrop_blur > 0.0 {
            l.backdrop_blur = look.backdrop_blur * self.scale / 2.0;
            let local = rect
                .translate(Point::new(-new_origin.x, -new_origin.y))
                .scale(self.scale);
            l.backdrop_shape = Some(RoundedRect::new(local, look.radii.scale(self.scale)));
        }
        let index = self.layers.len();
        let after = self.layers[layer].instances.len();
        self.layers.push(l);
        self.layers[layer]
            .children
            .push(ChildLayer { index, after });
        self.draw(node, fill, rect, index, new_origin, None);
    }

    fn draw(
        &mut self,
        node: &PaintNode,
        fill: Option<Fill>,
        rect: Rect,
        layer: usize,
        layer_origin: Point,
        clip: Option<RoundedRect>,
    ) {
        let look: &Look = &node.look;
        let s = self.scale;
        let dev = snap(
            rect.translate(Point::new(-layer_origin.x, -layer_origin.y)),
            s,
        );
        let radii = look.radii.scale(s);
        let shape = RoundedRect::new(dev, radii);
        let out = &mut self.layers[layer].instances;
        for sh in &look.shadows {
            let r = dev.offset(sh.x * s, sh.y * s).outset(sh.spread * s);
            out.push(
                Instance::shadow(
                    r,
                    radii.grow(sh.spread * s),
                    sh.color,
                    sh.blur * s / 2.0,
                    Some(shape),
                )
                .clipped(clip),
            );
        }
        if fill.is_some() || look.border.is_some() {
            let mut q = Instance::quad(dev, radii, fill.unwrap_or(Fill::Solid(Color::TRANSPARENT)));
            if let Some(b) = look.border {
                q = q.with_border(b.widths.map(|w| w * s), b.color);
            }
            out.push(q.clipped(clip));
        }
        let inner = if look.clip {
            Some(clip.map_or(shape, |c| c.intersect(&shape)))
        } else {
            clip
        };
        if let Some(t) = &node.text {
            let ox = rect.x + t.origin.x - layer_origin.x;
            let oy = rect.y + t.origin.y - layer_origin.y;
            for run in &t.layout.runs {
                for g in &run.glyphs {
                    // To the nearest quarter pixel, as Skia positions glyphs on macOS.
                    let steps = topxui_text::SUBPIXEL_STEPS as f32;
                    let x = ((ox + g.x) * s * steps + 0.5).floor() / steps;
                    let pen = x.floor();
                    let baseline = ((oy + g.y) * s).round();
                    if let Some(slot) = self.glyphs.get(run, g.id, s, x - pen) {
                        let r = Rect::new(
                            pen + slot.left as f32,
                            baseline - slot.top as f32,
                            slot.width as f32,
                            slot.height as f32,
                        );
                        self.layers[layer].instances.push(
                            Instance::glyph(r, slot.kind, slot.x, slot.y, t.color).clipped(inner),
                        );
                    }
                }
            }
        }
        let offset = self.offsets.get(&node.id).copied().unwrap_or(0.0);
        let parent = Point::new(rect.x, rect.y - offset);
        if let (Some(_), Some(c)) = (node.scroll, inner) {
            self.hits
                .push((node.id, c.rect.scale(1.0 / s).translate(layer_origin)));
        }
        for &c in &node.children {
            self.walk(c, parent, layer, layer_origin, inner);
        }
        if let Some(extent) = node.scroll {
            self.scroll_bar(node.id, rect, extent, offset, layer, layer_origin, inner);
        }
    }

    /// The overlay scroll bar macOS shows while content moves, drawn by the compositor so it
    /// follows the content without the app thread.
    #[allow(clippy::too_many_arguments)]
    fn scroll_bar(
        &mut self,
        id: NodeId,
        rect: Rect,
        extent: crate::tree::ScrollExtent,
        offset: f32,
        layer: usize,
        layer_origin: Point,
        clip: Option<RoundedRect>,
    ) {
        let alpha = self.bars.get(&id).copied().unwrap_or(0.0);
        if alpha <= 0.0 || extent.max_y <= 0.0 {
            return;
        }
        let view = extent.viewport.translate(rect.origin());
        let content = view.h + extent.max_y;
        let mut length = (view.h * view.h / content).max(24.0).min(view.h - 4.0);
        let past = if offset < 0.0 {
            -offset
        } else {
            (offset - extent.max_y).max(0.0)
        };
        length = (length - past).max(8.0);
        let travel = view.h - 4.0 - length;
        let y = view.y + 2.0 + travel * (offset / extent.max_y).clamp(0.0, 1.0);
        let thumb = Rect::new(view.right() - 3.0 - 6.0, y, 6.0, length);
        let s = self.scale;
        let dev = snap(
            thumb.translate(Point::new(-layer_origin.x, -layer_origin.y)),
            s,
        );
        self.layers[layer].instances.push(
            Instance::quad(
                dev,
                topxui_render::Corners::all(3.0 * s),
                Fill::Solid(Color::BLACK.with_alpha(0.42 * alpha)),
            )
            .clipped(clip),
        );
    }
}

fn snap(r: Rect, s: f32) -> Rect {
    let x0 = (r.x * s).round();
    let y0 = (r.y * s).round();
    let x1 = (r.right() * s).round();
    let y1 = (r.bottom() * s).round();
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn version(layers: &[SceneLayer], i: usize) -> u64 {
    let l = &layers[i];
    let mut h = DefaultHasher::new();
    Instance::bytes(&l.instances).hash(&mut h);
    for c in &l.children {
        let child = &layers[c.index];
        c.after.hash(&mut h);
        child.version.hash(&mut h);
        child.id.hash(&mut h);
        for v in [
            child.origin.x,
            child.origin.y,
            child.size.w,
            child.size.h,
            child.opacity,
            child.backdrop_blur,
            child.transform.a,
            child.transform.b,
            child.transform.c,
            child.transform.d,
            child.transform.tx,
            child.transform.ty,
        ] {
            v.to_bits().hash(&mut h);
        }
        if let Some(clip) = child.clip {
            for v in [
                clip.rect.x,
                clip.rect.y,
                clip.rect.w,
                clip.rect.h,
                clip.radii.tl,
                clip.radii.br,
            ] {
                v.to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}
