//! The app and compositor threads every window runs, whatever the platform. The platform's
//! main thread only receives the system's events and forwards them, so it never waits on
//! app code, and the compositor keeps animating while the app thread is busy.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use topxui::{App, Color, Compositor, El, Event, PaintTree, Size};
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
    } = setup;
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
        let view = frame.texture.create_view(&Default::default());
        renderer.render(&scene, Some(&view));
        gpu.queue.present(frame);
    }
}
