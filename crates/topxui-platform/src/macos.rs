//! The AppKit shell: an `NSWindow` whose content view forwards the system's events to the
//! app and compositor threads, and whose layer the compositor presents into.

use std::ptr::NonNull;
use std::sync::mpsc::{Sender, channel};

use anyhow::Context;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSBackingStoreType,
    NSEvent, NSEventPhase, NSMenu, NSMenuItem, NSResponder, NSView, NSWindow, NSWindowDelegate,
    NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use topxui::{El, Event, Point, ScrollInput, ScrollPhase, Size};
use topxui_render::{Gpu, wgpu};

use crate::WindowSpec;
use crate::threads::{SurfaceSetup, ToApp, ToCompositor, autoscroll, spawn_app, spawn_compositor};

struct ViewIvars {
    app: Sender<ToApp>,
    compositor: Sender<ToCompositor>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TopxuiView"]
    #[ivars = ViewIvars]
    struct TopxuiView;

    unsafe impl NSObjectProtocol for TopxuiView {}

    impl TopxuiView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.pointer(event, Event::PointerDown);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.pointer(event, Event::PointerUp);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.pointer(event, Event::PointerMove);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event, Event::PointerMove);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            self.scroll(event);
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.resized();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn did_change_backing_properties(&self) {
            self.resized();
        }
    }
);

impl TopxuiView {
    fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        app: Sender<ToApp>,
        compositor: Sender<ToCompositor>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars { app, compositor });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn pointer(&self, event: &NSEvent, make: fn(Point) -> Event) {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let _ = self
            .ivars()
            .app
            .send(ToApp::Event(make(Point::new(p.x as f32, p.y as f32))));
    }

    /// Trackpads report pixels with gesture and momentum phases; mouse wheels report lines,
    /// which Chromium takes as 40 pixels each on macOS.
    fn scroll(&self, event: &NSEvent) {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let precise = event.hasPreciseScrollingDeltas();
        let dy = event.scrollingDeltaY() as f32 * if precise { 1.0 } else { 40.0 };
        let (phase, momentum) = (event.phase(), event.momentumPhase());
        let phase = if momentum.contains(NSEventPhase::Began) {
            ScrollPhase::MomentumBegan
        } else if momentum.contains(NSEventPhase::Changed) {
            ScrollPhase::Momentum
        } else if momentum.contains(NSEventPhase::Ended)
            || momentum.contains(NSEventPhase::Cancelled)
        {
            ScrollPhase::MomentumEnded
        } else if phase.contains(NSEventPhase::Began) || phase.contains(NSEventPhase::MayBegin) {
            ScrollPhase::Began
        } else if phase.contains(NSEventPhase::Changed) {
            ScrollPhase::Changed
        } else if phase.contains(NSEventPhase::Ended) || phase.contains(NSEventPhase::Cancelled) {
            ScrollPhase::Ended
        } else {
            ScrollPhase::Wheel
        };
        let input = ScrollInput {
            at: Point::new(p.x as f32, p.y as f32),
            dy,
            phase,
        };
        let _ = self.ivars().compositor.send(ToCompositor::Scroll(input));
    }

    fn scale(&self) -> f32 {
        self.window().map_or(2.0, |w| w.backingScaleFactor() as f32)
    }

    fn resized(&self) {
        let size = self.frame().size;
        let scale = self.scale();
        let logical = Size::new(size.width as f32, size.height as f32);
        let _ = self.ivars().app.send(ToApp::Event(Event::Resize(logical)));
        let _ = self.ivars().compositor.send(ToCompositor::Resize {
            width: (logical.w * scale).round() as u32,
            height: (logical.h * scale).round() as u32,
            scale,
        });
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TopxuiAppDelegate"]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _app: &NSApplication) -> bool {
            true
        }
    }
);

struct WindowIvars {
    compositor: Sender<ToCompositor>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TopxuiWindowDelegate"]
    #[ivars = WindowIvars]
    struct WindowDelegate;

    unsafe impl NSObjectProtocol for WindowDelegate {}

    unsafe impl NSWindowDelegate for WindowDelegate {
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn did_change_occlusion_state(&self, notification: &NSNotification) {
            let Some(window) = notification
                .object()
                .and_then(|o| o.downcast::<NSWindow>().ok())
            else {
                return;
            };
            let visible = window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible);
            let _ = self.ivars().compositor.send(ToCompositor::Visible(visible));
        }
    }
);

impl WindowDelegate {
    fn new(mtm: MainThreadMarker, compositor: Sender<ToCompositor>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(WindowIvars { compositor });
        unsafe { msg_send![super(this), init] }
    }
}

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

fn main_menu(mtm: MainThreadMarker, title: &str) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let app_item = NSMenuItem::new(mtm);
    let app_menu = NSMenu::new(mtm);
    let quit = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(&format!("Quit {title}")),
            Some(sel!(terminate:)),
            &NSString::from_str("q"),
        )
    };
    app_menu.addItem(&quit);
    app_item.setSubmenu(Some(&app_menu));
    bar.addItem(&app_item);
    bar
}

pub(crate) fn run<S, V>(spec: WindowSpec, state: S, view: V) -> anyhow::Result<()>
where
    S: Send + 'static,
    V: Fn(&S) -> El<S> + Send + 'static,
{
    let launched = std::time::Instant::now();
    let mtm = MainThreadMarker::new().context("topxui runs windows from the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setMainMenu(Some(&main_menu(mtm, &spec.title)));

    let frame = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(spec.size.w as f64, spec.size.h as f64),
    );
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(&spec.title));
    window.setAcceptsMouseMovedEvents(true);
    window.center();
    let scale = window.backingScaleFactor() as f32;

    let (to_compositor, from_main) = channel();
    let to_compositor_for_window = to_compositor.clone();
    let (to_app, _app_thread) = spawn_app(state, view, spec.size, to_compositor.clone());
    let to_app_for_compositor = to_app.clone();
    let content = TopxuiView::new(mtm, frame, to_app, to_compositor);
    window.setContentView(Some(&content));
    let window_delegate = WindowDelegate::new(mtm, to_compositor_for_window.clone());
    window.setDelegate(Some(ProtocolObject::from_ref(&*window_delegate)));

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let handle = AppKitWindowHandle::new(NonNull::from(&*content).cast());
    // SAFETY: the view is retained by the window, which lives until the process exits.
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
            raw_window_handle: RawWindowHandle::AppKit(handle),
        })
    }?;
    let gpu = pollster::block_on(Gpu::with_instance(instance, Some(&surface)))?;
    spawn_compositor(
        SurfaceSetup {
            gpu,
            surface,
            width: (spec.size.w * scale).round() as u32,
            height: (spec.size.h * scale).round() as u32,
            scale,
            clear: spec.clear,
            to_app: to_app_for_compositor,
            launched,
        },
        from_main,
    );

    autoscroll(to_compositor_for_window, spec.size);
    window.makeKeyAndOrderFront(None);
    app.activate();
    app.run();
    Ok(())
}
