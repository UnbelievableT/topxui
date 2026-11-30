//! The app and compositor threads every window runs, whatever the platform. The platform's
//! main thread only receives the system's events and forwards them, so it never waits on
//! app code, and the compositor keeps animating while the app thread is busy.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use topxui::{App, Color, Compositor, El, Event, PaintTree, ScrollInput, Size};
use topxui_render::{Gpu, Renderer, wgpu};

pub(crate) enum ToApp {
    Event(Event),
}

pub(crate) enum ToCompositor {
    Commit(Arc<PaintTree>),
    /// The drawable size in device pixels and the window's scale factor.
    Resize {
        width: u32,
        height: u32,
        scale: f32,
    },
    /// Whether any part of the window can be seen; hidden windows get no drawable.
    Visible(bool),
    Scroll(ScrollInput),
}

pub(crate) fn spawn_app<S, V>(
    state: S,
    view: V,
    size: Size,
    compositor: Sender<ToCompositor>,
) -> (Sender<ToApp>, JoinHandle<()>)
where
    S: Send + 'static,
    V: Fn(&S) -> El<S> + Send + 'static,
{
    let (tx, rx) = channel::<ToApp>();
    let handle = std::thread::Builder::new()
        .name("topxui app".into())
        .spawn(move || {
            let mut app = App::new(state, view, size);
            let _ = compositor.send(ToCompositor::Commit(app.paint().clone()));
            while let Ok(first) = rx.recv() {
                for ToApp::Event(e) in std::iter::once(first).chain(rx.try_iter()) {
                    app.handle(e);
                }
                if app.needs_commit() {
                    let _ = compositor.send(ToCompositor::Commit(app.commit()));
                }
            }
        })
        .expect("the app thread starts");
    (tx, handle)
}

pub(crate) struct SurfaceSetup {
    pub(crate) gpu: Gpu,
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f32,
    pub(crate) clear: Color,
    /// Where scroll offsets go, for hit testing and building rows that come into view.
    pub(crate) to_app: Sender<ToApp>,
    /// When the shell started, for reporting how long the first frame took.
    pub(crate) launched: Instant,
}

pub(crate) fn spawn_compositor(setup: SurfaceSetup, rx: Receiver<ToCompositor>) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name("topxui compositor".into())
        .spawn(move || run_compositor(setup, rx))
        .expect("the compositor thread starts")
}

fn run_compositor(setup: SurfaceSetup, rx: Receiver<ToCompositor>) {
    let SurfaceSetup {
        gpu,
        surface,
        mut width,
        mut height,
        scale,
        clear,
        to_app,
        launched,
    } = setup;
    let report = |compositor: &mut Compositor| {
        for (id, offset) in compositor.take_scroll_reports() {
            let _ = to_app.send(ToApp::Event(Event::Scrolled(id, offset)));
        }
    };
    let caps = surface.get_capabilities(&gpu.adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        })
        .unwrap_or(caps.formats[0]);
    let alpha_mode = if caps
        .alpha_modes
        .contains(&wgpu::CompositeAlphaMode::PostMultiplied)
    {
        wgpu::CompositeAlphaMode::PostMultiplied
    } else {
        caps.alpha_modes[0]
    };
    let configure = |w: u32, h: u32| {
        surface.configure(
            &gpu.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                color_space: Default::default(),
                width: w.max(1),
                height: h.max(1),
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode,
                view_formats: vec![],
            },
        );
    };
    configure(width, height);

    let mut compositor = Compositor::new(scale, clear);
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, format);
    let start = Instant::now();
    let mut frame_log = std::env::var_os("TOPXUI_FRAME_LOG").map(|_| FrameLog::default());
    let mut has_tree = false;
    let mut visible = true;

    loop {
        let mut pending: Vec<ToCompositor> = Vec::new();
        if !(has_tree && visible && compositor.needs_frame()) {
            match rx.recv() {
                Ok(m) => pending.push(m),
                Err(_) => return,
            }
        }
        pending.extend(rx.try_iter());
        let now = start.elapsed().as_secs_f64();
        for msg in pending {
            match msg {
                ToCompositor::Commit(paint) => {
                    compositor.commit(paint, now);
                    has_tree = true;
                }
                ToCompositor::Resize {
                    width: w,
                    height: h,
                    scale,
                } => {
                    if (w, h) != (width, height) {
                        width = w;
                        height = h;
                        configure(w, h);
                    }
                    compositor.set_scale(scale);
                }
                ToCompositor::Visible(v) => visible = v,
                ToCompositor::Scroll(input) => compositor.scroll(input, now),
            }
        }
        if !has_tree || !visible || !compositor.needs_frame() {
            continue;
        }

        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                configure(width, height);
                continue;
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                // The window's delegate reports when it can be seen again.
                visible = false;
                continue;
            }
            _ => continue,
        };
        let now = start.elapsed().as_secs_f64();
        let scene = compositor.frame(now);
        report(&mut compositor);
        if let Some(log) = &mut frame_log {
            if log.last.is_none() {
                eprintln!(
                    "topxui first frame: {:.0} ms after main",
                    launched.elapsed().as_secs_f64() * 1000.0
                );
            }
            log.frame(now);
        }
        let view = frame.texture.create_view(&Default::default());
        renderer.render(&scene, Some(&view));
        gpu.queue.present(frame);
    }
}

/// With `TOPXUI_FRAME_LOG` set, prints each second how many frames the compositor
/// presented and the longest gap between two of them.
#[derive(Default)]
struct FrameLog {
    last: Option<f64>,
    window_start: f64,
    gaps: Vec<f64>,
}

impl FrameLog {
    fn frame(&mut self, now: f64) {
        if let Some(last) = self.last {
            self.gaps.push(now - last);
        } else {
            self.window_start = now;
        }
        self.last = Some(now);
        if now - self.window_start >= 1.0 && !self.gaps.is_empty() {
            let mut sorted = self.gaps.clone();
            sorted.sort_by(f64::total_cmp);
            let p95 = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
            eprintln!(
                "topxui frames: {} in {:.2} s, gap p95 {:.1} ms, max {:.1} ms",
                self.gaps.len(),
                now - self.window_start,
                p95 * 1000.0,
                sorted[sorted.len() - 1] * 1000.0,
            );
            self.gaps.clear();
            self.window_start = now;
        }
    }
}

/// With `TOPXUI_AUTOSCROLL=<pixels>` set, a thread scrolls the middle of the window by that
/// many pixels 120 times a second, as a trackpad gesture does, reversing every three
/// seconds; for measuring scrolling without a hand on the trackpad.
pub(crate) fn autoscroll(to: Sender<ToCompositor>, size: Size) {
    let Some(speed) = std::env::var("TOPXUI_AUTOSCROLL")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
    else {
        return;
    };
    std::thread::spawn(move || {
        use topxui::{Point, ScrollPhase};
        let at = Point::new(size.w / 2.0, size.h / 2.0);
        let send = |dy: f32, phase: ScrollPhase| {
            to.send(ToCompositor::Scroll(ScrollInput { at, dy, phase }))
                .is_ok()
        };
        let tick = std::time::Duration::from_micros(8333);
        let mut direction = -1.0;
        loop {
            if !send(0.0, ScrollPhase::Began) {
                return;
            }
            for _ in 0..360 {
                std::thread::sleep(tick);
                if !send(direction * speed, ScrollPhase::Changed) {
                    return;
                }
            }
            send(0.0, ScrollPhase::Ended);
            direction = -direction;
        }
    });
}
