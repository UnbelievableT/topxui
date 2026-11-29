//! Opens topxui windows. Each window runs three threads: the platform's main thread takes
//! the system's events, the app thread runs state, views and layout, and the compositor
//! thread animates and presents frames.

#[cfg(target_os = "macos")]
mod macos;
mod threads;

use topxui::{Color, El, Size};

pub struct WindowSpec {
    pub title: String,
    /// The content size in logical pixels.
    pub size: Size,
    /// What shows where the view draws nothing.
    pub clear: Color,
}

/// Opens a window showing `view` of `state` and runs until the last window closes. Must be
/// called from the main thread.
pub fn run<S, V>(spec: WindowSpec, state: S, view: V) -> anyhow::Result<()>
where
    S: Send + 'static,
    V: Fn(&S) -> El<S> + Send + 'static,
{
    #[cfg(target_os = "macos")]
    {
        macos::run(spec, state, view)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (spec, state, view);
        anyhow::bail!("this platform's shell is not built yet")
    }
}
