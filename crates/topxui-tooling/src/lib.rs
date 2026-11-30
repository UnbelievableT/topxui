//! Runs a topxui app with no window: on a clock it controls, with input it scripts, drawing
//! frames to images and dumping the element tree. Tests and agents check UI work this way.

pub mod text_sample;

use std::sync::OnceLock;

use topxui::{App, Color, Compositor, El, Event, Point, ScrollInput, ScrollPhase, Size};
use topxui_render::{FrameStats, Gpu, Image, Renderer, wgpu};

fn gpu() -> &'static Gpu {
    static GPU: OnceLock<Gpu> = OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("a GPU for headless rendering"))
}

/// One frame step at 120 Hz.
pub const FRAME: f64 = 1.0 / 120.0;

pub struct Headless<S> {
    app: App<S>,
    compositor: Compositor,
    renderer: Renderer,
    now: f64,
    /// While set, the app thread is "busy": scroll offsets wait and nothing is rebuilt.
    held: Option<Vec<(topxui::NodeId, f32)>>,
}

impl<S> Headless<S> {
    pub fn new(state: S, view: impl Fn(&S) -> El<S> + 'static, size: Size, scale: f32) -> Self {
        let app = App::new(state, view, size);
        let mut compositor = Compositor::new(scale, Color::WHITE);
        compositor.commit(app.paint().clone(), 0.0);
        let g = gpu();
        let renderer = Renderer::new(&g.device, &g.queue, wgpu::TextureFormat::Rgba8Unorm);
        Self {
            app,
            compositor,
            renderer,
            now: 0.0,
            held: None,
        }
    }

    pub fn with_clear(mut self, clear: Color) -> Self {
        self.compositor.set_clear(clear);
        self
    }

    pub fn state(&self) -> &S {
        self.app.state()
    }

    pub fn app(&self) -> &App<S> {
        &self.app
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    pub fn update(&mut self, f: impl FnOnce(&mut S)) {
        self.app.update(f);
        self.sync();
    }

    pub fn send(&mut self, event: Event) {
        self.app.handle(event);
        self.sync();
    }

    /// Presses and releases the pointer on the center of the element with `key`.
    pub fn click(&mut self, key: &str) {
        let r = self
            .app
            .bounds_of(key)
            .unwrap_or_else(|| panic!("no element #{key}"));
        let p = Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        self.send(Event::PointerDown(p));
        self.send(Event::PointerUp(p));
    }

    /// Sends a scroll event to the compositor, as the platform's main thread does, and passes
    /// the offsets it reports to the app.
    pub fn scroll(&mut self, at: Point, dy: f32, phase: ScrollPhase) {
        self.compositor
            .scroll(ScrollInput { at, dy, phase }, self.now);
        self.report_scrolls();
    }

    /// A trackpad flick: a gesture of `steps` moves of `dy`, one a frame, then release.
    pub fn flick(&mut self, at: Point, dy: f32, steps: usize) {
        self.scroll(at, dy, ScrollPhase::Began);
        for _ in 0..steps {
            self.advance(FRAME);
            self.scroll(at, dy, ScrollPhase::Changed);
        }
        self.advance(FRAME);
        self.scroll(at, 0.0, ScrollPhase::Ended);
    }

    /// Sends the compositor's scroll offsets to the app thread.
    pub fn report_scrolls(&mut self) {
        let reports = self.compositor.take_scroll_reports();
        if let Some(held) = &mut self.held {
            held.extend(reports);
            return;
        }
        for (id, offset) in reports {
            self.app.handle(Event::Scrolled(id, offset));
        }
        self.sync();
    }

    /// Makes the app thread busy (it takes no events and builds nothing) or free again, when
    /// it catches up on what the compositor reported meanwhile.
    pub fn set_app_busy(&mut self, busy: bool) {
        if busy {
            self.held.get_or_insert_with(Vec::new);
        } else if let Some(held) = self.held.take() {
            for (id, offset) in held {
                self.app.handle(Event::Scrolled(id, offset));
            }
            self.sync();
        }
    }

    /// Moves the clock forward, as the compositor's frames would.
    pub fn advance(&mut self, seconds: f64) {
        self.now += seconds;
    }

    /// Steps frames until nothing moves, and returns how long that took.
    pub fn settle(&mut self) -> f64 {
        let start = self.now;
        while self.compositor.needs_frame() && self.now - start < 10.0 {
            self.compositor.frame(self.now);
            self.report_scrolls();
            self.now += FRAME;
        }
        self.now - start
    }

    pub fn needs_frame(&self) -> bool {
        self.compositor.needs_frame()
    }

    /// Draws the frame at the current time.
    pub fn snapshot(&mut self) -> Image {
        let scene = self.compositor.frame(self.now);
        self.renderer.render(&scene, None);
        self.renderer.read_frame()
    }

    pub fn stats(&self) -> FrameStats {
        self.renderer.stats()
    }

    pub fn tree(&self) -> String {
        self.app.dump()
    }

    fn sync(&mut self) {
        if self.app.needs_commit() {
            let paint = self.app.commit();
            self.compositor.commit(paint, self.now);
        }
    }
}
