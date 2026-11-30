//! Scrolling, run by the compositor so it never waits for the app thread: gesture phases as
//! macOS reports them, overscroll that resists and springs back, and an overlay scroll bar.

use std::collections::HashMap;

use crate::motion::{Spring, Track};
use crate::tree::{NodeId, PaintTree};
use topxui_render::{Point, Rect};

/// Where a scroll event is in its gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPhase {
    /// A mouse wheel: no gesture, no overscroll.
    Wheel,
    Began,
    Changed,
    Ended,
    MomentumBegan,
    Momentum,
    MomentumEnded,
}

/// A scroll event at `at` (window coordinates): `dy` logical pixels, positive when the content
/// should move down (towards the top of the document), as macOS reports deltas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollInput {
    pub at: Point,
    pub dy: f32,
    pub phase: ScrollPhase,
}

/// The springs back from overscroll, close to AppKit's.
const SPRING_BACK: Spring = Spring {
    duration: 0.45,
    bounce: 0.0,
};
/// How long the scroll bar stays after the last movement, and how long it takes to fade.
const BAR_HOLD: f64 = 0.8;
const BAR_FADE: f64 = 0.25;

#[derive(Debug)]
pub(crate) struct ScrollState {
    /// Where the gesture has pushed the content, before overscroll is damped.
    raw: f32,
    pub(crate) max: f32,
    viewport: f32,
    back: Option<Track>,
    gesture: bool,
    momentum_spent: bool,
    velocity: f32,
    last_event: f64,
    last_moved: f64,
}

impl ScrollState {
    fn new(max: f32, viewport: f32) -> Self {
        Self {
            raw: 0.0,
            max,
            viewport,
            back: None,
            gesture: false,
            momentum_spent: false,
            velocity: 0.0,
            last_event: f64::NEG_INFINITY,
            last_moved: f64::NEG_INFINITY,
        }
    }

    pub(crate) fn offset(&self, now: f64) -> f32 {
        match &self.back {
            Some(t) => t.value(now),
            None => rubber(self.raw, self.max, self.viewport),
        }
    }

    /// The scroll bar's opacity at `now`.
    pub(crate) fn bar(&self, now: f64) -> f32 {
        if self.max <= 0.0 {
            return 0.0;
        }
        if self.gesture || self.back.is_some() {
            return 1.0;
        }
        let idle = now - self.last_moved;
        (1.0 - ((idle - BAR_HOLD) / BAR_FADE).max(0.0)).clamp(0.0, 1.0) as f32
    }

    pub(crate) fn is_moving(&self, now: f64) -> bool {
        self.back.is_some() || self.bar(now) > 0.0
    }

    fn input(&mut self, dy: f32, phase: ScrollPhase, now: f64) {
        let dt = (now - self.last_event).clamp(1.0 / 240.0, 0.1) as f32;
        self.last_event = now;
        self.last_moved = now;
        match phase {
            ScrollPhase::Wheel => {
                self.settle(now);
                self.raw = (self.raw - dy).clamp(0.0, self.max);
            }
            ScrollPhase::Began => {
                self.settle(now);
                self.gesture = true;
                self.momentum_spent = false;
                self.raw -= dy;
                self.velocity = -dy / dt;
            }
            ScrollPhase::Changed => {
                self.raw -= dy;
                self.velocity = -dy / dt;
            }
            ScrollPhase::Ended => {
                self.gesture = false;
                self.spring_back(0.0, now);
            }
            ScrollPhase::MomentumBegan | ScrollPhase::Momentum => {
                if self.momentum_spent || self.back.is_some() {
                    return;
                }
                self.raw -= dy;
                self.velocity = -dy / dt;
                if self.raw < 0.0 || self.raw > self.max {
                    // Momentum that reaches an edge carries past it and comes back, as AppKit's
                    // scroll views bounce; the rest of the momentum is spent on the bounce.
                    let edge = self.raw.clamp(0.0, self.max);
                    self.raw = edge;
                    self.back = Some(Track::moving(
                        edge,
                        edge,
                        self.velocity,
                        SPRING_BACK,
                        now,
                        0.25,
                    ));
                    self.momentum_spent = true;
                }
            }
            ScrollPhase::MomentumEnded => {
                self.momentum_spent = false;
                if self.back.is_none() {
                    self.spring_back(0.0, now);
                }
            }
        }
    }

    fn spring_back(&mut self, velocity: f32, now: f64) {
        let edge = self.raw.clamp(0.0, self.max);
        if edge != self.raw {
            let shown = rubber(self.raw, self.max, self.viewport);
            self.raw = edge;
            self.back = Some(Track::moving(shown, edge, velocity, SPRING_BACK, now, 0.25));
        }
    }

    /// Stops a spring where it is, so a new gesture takes the content from there.
    fn settle(&mut self, now: f64) {
        if let Some(t) = self.back.take() {
            self.raw = t.value(now).clamp(0.0, self.max);
        }
    }

    pub(crate) fn tick(&mut self, now: f64) {
        if self.back.is_some_and(|t| t.settled(now)) {
            self.back = None;
        }
    }

    pub(crate) fn resize(&mut self, max: f32, viewport: f32) {
        self.max = max;
        self.viewport = viewport;
        if !self.gesture && self.back.is_none() {
            self.raw = self.raw.clamp(0.0, max);
        }
    }
}

/// Overscroll as AppKit damps it: the further past the edge, the less the content follows.
fn rubber(raw: f32, max: f32, dimension: f32) -> f32 {
    let band = |x: f32| (1.0 - 1.0 / (x * 0.55 / dimension.max(1.0) + 1.0)) * dimension.max(1.0);
    if raw < 0.0 {
        -band(-raw)
    } else if raw > max {
        max + band(raw - max)
    } else {
        raw
    }
}

/// Every scroll container's state, kept across commits by node id.
#[derive(Debug, Default)]
pub(crate) struct Scrolling {
    pub(crate) states: HashMap<NodeId, ScrollState>,
    /// Scroll containers as last drawn, innermost last: id and visible rectangle.
    pub(crate) hits: Vec<(NodeId, Rect)>,
    active: Option<NodeId>,
    reports: Vec<(NodeId, f32)>,
}

impl Scrolling {
    pub(crate) fn commit(&mut self, paint: &PaintTree) {
        let mut seen = HashMap::new();
        for node in &paint.nodes {
            if let Some(extent) = node.scroll {
                let state = self
                    .states
                    .remove(&node.id)
                    .unwrap_or_else(|| ScrollState::new(extent.max_y, extent.viewport.h));
                let mut state = state;
                state.resize(extent.max_y, extent.viewport.h);
                seen.insert(node.id, state);
            }
        }
        self.states = seen;
    }

    pub(crate) fn input(&mut self, input: ScrollInput, now: f64) {
        let continuing = !matches!(input.phase, ScrollPhase::Wheel | ScrollPhase::Began);
        let target = match (continuing, self.active) {
            (true, Some(id)) => Some(id),
            _ => self
                .hits
                .iter()
                .rev()
                .find(|(id, r)| {
                    r.contains(input.at) && self.states.get(id).is_some_and(|s| s.max > 0.0)
                })
                .map(|(id, _)| *id),
        };
        let Some(id) = target else {
            return;
        };
        self.active = Some(id);
        let state = self
            .states
            .get_mut(&id)
            .expect("a scroll container that was drawn");
        state.input(input.dy, input.phase, now);
        self.reports.push((id, state.offset(now)));
    }

    pub(crate) fn offsets(&self, now: f64) -> HashMap<NodeId, f32> {
        self.states
            .iter()
            .map(|(id, s)| (*id, s.offset(now)))
            .collect()
    }

    pub(crate) fn tick(&mut self, now: f64) {
        for (id, state) in &mut self.states {
            if state.back.is_some() {
                self.reports.push((*id, state.offset(now)));
            }
            state.tick(now);
        }
    }

    pub(crate) fn is_moving(&self, now: f64) -> bool {
        self.states.values().any(|s| s.is_moving(now))
    }

    pub(crate) fn take_reports(&mut self) -> Vec<(NodeId, f32)> {
        let mut seen = HashMap::new();
        for (id, offset) in self.reports.drain(..) {
            seen.insert(id, offset);
        }
        seen.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overscroll_resists_more_the_further_it_goes() {
        let a = rubber(-50.0, 1000.0, 500.0);
        let b = rubber(-100.0, 1000.0, 500.0);
        assert!(a < 0.0 && a > -50.0);
        assert!(b < a && b - a > -50.0);
        assert_eq!(rubber(300.0, 1000.0, 500.0), 300.0);
    }

    #[test]
    fn a_released_overscroll_springs_back_to_the_edge() {
        let mut s = ScrollState::new(1000.0, 500.0);
        s.input(60.0, ScrollPhase::Began, 0.0);
        s.input(60.0, ScrollPhase::Changed, 0.016);
        assert!(s.offset(0.016) < 0.0);
        s.input(0.0, ScrollPhase::Ended, 0.03);
        assert!(s.offset(0.05) < 0.0);
        for i in 0..200 {
            s.tick(0.05 + i as f64 / 120.0);
        }
        assert!(
            s.offset(2.0).abs() < 0.5,
            "back at the top: {}",
            s.offset(2.0)
        );
    }

    #[test]
    fn the_wheel_moves_within_bounds_only() {
        let mut s = ScrollState::new(300.0, 500.0);
        s.input(-200.0, ScrollPhase::Wheel, 0.0);
        assert_eq!(s.offset(0.0), 200.0);
        s.input(-200.0, ScrollPhase::Wheel, 0.1);
        assert_eq!(s.offset(0.1), 300.0);
    }

    #[test]
    fn momentum_into_an_edge_bounces_and_comes_back() {
        let mut s = ScrollState::new(100.0, 500.0);
        s.input(-10.0, ScrollPhase::Began, 0.0);
        s.input(0.0, ScrollPhase::Ended, 0.01);
        let mut t = 0.02;
        s.input(-40.0, ScrollPhase::MomentumBegan, t);
        for _ in 0..10 {
            t += 1.0 / 120.0;
            s.input(-40.0, ScrollPhase::Momentum, t);
        }
        let peak = (0..60)
            .map(|i| s.offset(t + i as f64 / 120.0))
            .fold(f32::MIN, f32::max);
        assert!(peak > 100.0, "it carries past the end: {peak}");
        for i in 0..200 {
            s.tick(t + i as f64 / 120.0);
        }
        assert!((s.offset(t + 3.0) - 100.0).abs() < 0.5);
    }
}
