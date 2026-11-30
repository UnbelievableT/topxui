# topxui plan

## What topxui is

topxui is TopxAI's own UI framework, written in Rust. It draws TopxAI Desktop: its components and styles are TopxAI Desktop's, and its themes are the desktop's three themes.

It has three targets, all from one codebase: **Windows**, **macOS** and **the web**. It replaces Electron and the React renderer in TopxAI Desktop on Windows and macOS, and the React web edition in the browser. Phones are not a target.

topxui holds the framework, TopxAI's themes and TopxAI's components. TopxAI's screens are built on it in the `topxai-desktop` repository, and talk to the existing Rust backend (`topxai serve`) over ACP as the React renderer does today.

topxui depends on neither GPUI nor Rune. Both are references. Code taken from them is rewritten into topxui's own structure and listed in `NOTICE` with its license (GPUI: Apache-2.0; Rune: MIT). topxui patches no third-party crate.

## Goals

Performance, native interaction and fine styling, all three at once. Every number is measured on the same machine against the Electron build of TopxAI Desktop it replaces, on the same screens.

### Performance

- At rest: no frame drawn, no GPU submission, no timer waking the app thread.
- Scrolling and animation hold the display's refresh rate (8.3 ms a frame at 120 Hz) on macOS and Windows, also while the app thread is busy.
- Key press to glyph on screen: p95 within one 60 Hz frame (16.7 ms).
- First frame after launch: earlier than the Electron build's.
- Memory: less than the Electron processes it replaces. On macOS with no window open, those are today the main process (163 MB), the GPU process (51 MB) and the network process (29 MB), plus one renderer process for each open window.
- No Node.js runtime. Chromium ships once, as CEF (see Embedded web content), and starts the first time web content is shown.

### Native interaction

The operating system does what it does best, and topxui uses it directly:

- Windows: title bar, full screen, multiple windows, the app menu, tray, global shortcuts, notifications, file dialogs, cursors, display scale and appearance changes.
- Text input: input methods (Chinese and Japanese composition, the candidate window at the caret), dictation, spell check, the emoji picker.
- Clipboard, and drag and drop in both directions.
- Scrolling: the platform's momentum and edge bounce (macOS trackpad, Windows precision touchpad and wheel).
- Accessibility: VoiceOver and Narrator.

### Fine styling

Everything inside a window is drawn by topxui. It looks the same on macOS, Windows and the web, and each component and screen is pixel-compared with the Electron build's rendering of it.

## Architecture

### Threads

- **Main thread** (the platform's): takes the system's events and forwards them, scrolling to the compositor and the rest to the app thread. It never runs app code, so input keeps flowing while the app thread is busy.
- **App thread**: app state, view functions and layout. A view runs only when state changes, and the result is committed as a retained, keyed tree.
- **Compositor thread**: owns the committed tree, advances springs, scrolls containers (and reports the offsets to the app thread), and presents each frame. Animation and scrolling never wait for the app thread.
- **Workers**: image decoding, Markdown parsing, syntax highlighting, text shaping of large documents.
- **Web**: the shell, app and compositor share the page's main thread, paced by `requestAnimationFrame`, so pages need no cross-origin isolation headers.

### Layers and compositing

- Each window presents one GPU surface: a `CAMetalLayer` on macOS, a DirectComposition swap chain on Windows, a canvas on the web. The compositor thread composites the layers into it.
- A subtree gets its own layer when it needs one: group opacity, transforms, backdrop blur, or a hint that it will animate. A layer is kept as a texture, so moving or fading it draws nothing new; everything else draws into its parent's layer.
- Group opacity fades a subtree as one image, so overlapping children never show through each other.
- Scroll containers move their content in the compositor and draw only what shows; long lists build only the rows near the view, and the app thread builds the next ones while the compositor scrolls through the ones it has.

### Embedded web content

- On macOS and Windows every piece of web content is Chromium, through CEF: the browser pane, app windows, MCP Apps, artifacts, design canvas artboards and HTML previews. The rendering is the same as TopxAI Desktop's today, on both systems, and the browser pane's agent keeps its DevTools protocol.
- CEF runs off-screen with shared GPU textures (IOSurface on macOS, D3D11 shared handles on Windows). Each page's frames become the contents of its layer, so menus and popovers draw above a page, scroll containers clip it, rounded corners mask it and it moves with its parent's animation.
- topxui forwards pointer, wheel, keyboard, input method composition, cursors and drag and drop to the page, and maps the page's accessibility tree into topxui's.
- On the web, web content is an `iframe` in the DOM layer tree, with the same placement, clipping and stacking. The browser pane stays desktop-only, as it is in the web edition today.

### Rendering inside a layer

- GPU through wgpu: Metal on macOS, Direct3D 12 on Windows, WebGPU with a WebGL2 fallback on the web.
- One instanced pipeline draws rectangles with rounded or continuous corners, solid and dashed borders, analytic outer and inset shadows, linear and radial gradients, images and glyphs. Vector paths (icons, SVG, charts) render through Vello.
- Only damaged regions are redrawn, and unchanged layers are not redrawn at all.
- Backdrop blur uses a downsample and upsample pyramid.
- Shaders are compiled at build time, so no frame waits for a shader.

### Text

- Shaping and layout: Parley (HarfRust, skrifa, fontique), with the faces TopxAI Desktop bundles today (Manrope, JetBrains Mono; `ui/desktop/src/theme/embeddedFonts.ts`) and the system's fallback fonts for Chinese and emoji.
- Glyphs rasterize through CoreText on macOS and DirectWrite on Windows, so text matches the system's. On the web, glyphs missing from the bundled faces (Chinese among them) are drawn by the browser's Canvas 2D with the system's fonts.
- Text that scales during an animation draws from its glyph outlines on the GPU, so it stays sharp at every frame.
- All text can be selected and copied, and every window has find.

### Text editing and input methods

- topxui implements each platform's text input protocol itself: `NSTextInputClient` on macOS, Text Services Framework on Windows, a hidden `textarea` on the web.
- The composer is a rich text editor: mention chips, slash commands, pasted and dropped images and files, drafts, undo history.

### Layout, state and animation

- Layout: Taffy (flex, grid, block).
- State: plain Rust structs. Views are functions of state; handlers receive `&mut State`; async work runs as tasks whose results return to the app thread.
- Animation: analytic springs (duration and bounce) that retarget with their current velocity, enter and exit transitions, and layout animation when siblings move. Reduce Motion is honoured.

### Platform shells

Own shells, without winit: AppKit through `objc2` on macOS, Win32 with DirectComposition on Windows, `wasm-bindgen` and `web-sys` on the web.

### Accessibility

AccessKit on macOS and Windows. On the web, a DOM mirror of the tree (roles, names, text) that screen readers read and that also gives the browser's own selection and find.

### Tooling

- Every app runs headless: render to PNG, dump the element tree with roles and bounds, drive scripted input, record animation timelines. Agents check their own UI work with these.
- A gallery shows every component in every state, in all three themes, light and dark.

## Themes

The three themes TopxAI Desktop ships (`ui/desktop/src/theme/themeLibrary.ts`, `theme-tokens.ts`):

| Theme | Appearance |
|---|---|
| TopxAI | light and dark |
| Snow | light; new profiles start with it |
| Aura | dark, with monospace type |

The modes are Light, Dark and System (follows the operating system). Tokens use the desktop's color roles (`THEME_COLOR_ROLES`) and token keys, so themes a person edited or imported in Settings › Appearance, and themes that apps provide, apply to topxui unchanged.

## Components

The components TopxAI Desktop uses today (`ui/desktop/src/components`):

- **Controls**: button, icon button, toggle, toggle group, switch, checkbox, radio group, number field, input, input group, textarea, select, native select, combobox, label, keycap, badge, spinner, skeleton.
- **Overlays**: menu and context menu (submenus, checkbox and radio items), popover, tooltip, dialog, alert dialog, confirmation, sheet, toast, wizard.
- **Layout**: title bar, sidebar, splitter, tabs, collapsible, animated height, scroll area with scroll bars, settings layout, workspace page, card, separator, empty state.
- **Lists and data**: virtual list, tree (file tree), table, JSON Schema form.
- **Chat**: progressive message list with streaming replies, message cards, Markdown (GFM tables and task lists, links and autolinks, math, Mermaid, code blocks with syntax highlighting, images), interaction cards (permissions, questions), usage stats, plan view, the composer with its mention and command popovers and queued messages.
- **Content**: diff viewer, code view, file preview, image viewer with zoom, video and audio, PDF pages, spreadsheet and Office previews, terminal.
- **Web content**: web view, browser pane, design canvas (zoom and pan over web artboards), app windows, MCP Apps.
- **Icons**: the icon sets the desktop uses today.

## Repository layout

```
crates/
  topxui              elements, layout, state, runtime, animation
  topxui-render       layers, compositor, GPU renderer
  topxui-text         shaping, rasterization, editing, input methods
  topxui-web-content  CEF on desktop, iframes on the web
  topxui-platform     macOS, Windows and web shells
  topxui-kit          TopxAI's themes and components
  topxui-tooling      headless rendering, tree dump, scripted input
examples/
  gallery
```

## Work plan

Each step is done when its checks pass on macOS, Windows and the web.

1. **Core.** Windows with their main, app and compositor threads, the renderer and its layers, text with input methods, scrolling, accessibility, CEF and `iframe` layers, headless tooling.
   Checks: a window with rounded, shadowed and blurred layers; a 10,000-row list that scrolls at the display's rate while the app thread is busy; a text field taking Chinese input with the candidate window at the caret; a Chromium page inside a scroll container, clipped by it, with a menu drawn above it; nothing drawn at rest; key press to glyph within the goal.
2. **Kit and themes.** Every component above in TopxAI, Snow and Aura, light and dark, in the gallery.
   Checks: each component and state pixel-compared with the Electron build's rendering of it; every interaction driven by scripted input.
3. **TopxAI's main window** on topxui, connected to `topxai serve`: the sessions sidebar, the streaming chat, the composer, menus, the side panel (files, terminal, diff, previews), Settings.
   Checks: a person's whole path through a chat (open, type in Chinese, mention, send, read the streaming reply, select and copy, open an artifact) on each system, and the performance goals measured against the Electron build.
4. **Every other TopxAI surface**: Hub, Launcher, apps and app windows, MCP Apps, the design canvas, the browser pane, computers and the control overlay, automations, duties and schedules, Shares, skills, Customize and mods, account, onboarding, pairing.
   Checks: each surface's path driven as its user, side by side with the Electron build.
5. **Switch.** TopxAI Desktop and the web edition ship on topxui. The Electron build and the React renderer are removed.

## References

- **GPUI** (`zed-industries/zed`, Apache-2.0): platform text input on macOS and Windows; compositing platform views inside a window; Canvas 2D fallback for glyphs on the web.
- **Rune** (`anomalyco/rune`, MIT): the retained tree with view functions of state; springs and motion that run without views; instanced primitives; damage tracking; isolated layers and backdrop blur; outline text; the web DOM mirror; headless tooling.
- **Core Animation, Chromium's compositor**: a compositor thread that animates and scrolls on its own, and layers kept as textures.

What topxui does differently from them:
- GPUI multiplies opacity into each primitive, redraws the whole window each frame, and shows platform views only on macOS, as opaque holes that cannot fade or move with an animation.
- Rune runs every frame on the main thread, takes text input through winit, and leaves platform views to the app, where they cover its menus.
- Both draw their frames on the app's main thread, so a busy app stops its animation and scrolling.
