//! The winit window shell: one window, driven by [`Host`] and [`Frames`].
//!
//! The shell owns the OS side only. The app builds the view tree, hears the
//! messages and presents the composed frame (a CPU or wgpu presenter, a later
//! slice), so nothing here draws and no GPU is needed to build it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusty_render::{Flags, Frame, Id, Node, Rect, UiText, compose};
use rusty_ui::{Msg, reachable};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::clipboard::{Clipboard, Memory};
use crate::dialogs::{Declined, Dialogs};
use crate::commands::{Command, Commands};
use crate::edges::{Edge, edge_at};
use crate::{EditKey, Frames, Host, HostEvent, HostKey, Mods, Next, Typed};

/// Device px one wheel notch scrolls.
const LINE_PX: f32 = 40.0;

/// What the shell tells the app on each call, and how the app asks for more
/// frames: `frames.animating(true)` while something moves, `frames.wake_at(t)`
/// (on the shell's clock, `now` is its reading) for a timed change.
pub struct Cx<'a> {
    /// The window's size in physical px.
    pub size: (f32, f32),
    pub scale: f32,
    pub flags: Flags,
    /// The target Enter or Space would activate, for drawing a focus ring.
    pub focus: Option<Id>,
    /// Time since the window opened.
    pub now: Duration,
    pub frames: &'a mut Frames,
    /// Copy and paste text: the OS clipboard with the `clipboard` feature (when
    /// it opens), otherwise one held in memory.
    pub clipboard: &'a mut dyn Clipboard,
    /// File and message dialogs: the OS's with the `dialogs` feature,
    /// otherwise ones that always report cancelled. Calls block.
    pub dialogs: &'a mut dyn Dialogs,
    /// Ask the window to move, minimize, maximize or close: what a custom
    /// title bar (`Config::decorations` off) needs. Run after this call.
    pub window: &'a mut Commands,
}

/// What the shell lends the app besides the host's own state.
pub(crate) struct Io {
    clipboard: Box<dyn Clipboard>,
    dialogs: Box<dyn Dialogs>,
    commands: Commands,
}

impl Default for Io {
    fn default() -> Self {
        Self {
            clipboard: Box::new(Memory::default()),
            dialogs: Box::new(Declined),
            commands: Commands::default(),
        }
    }
}

/// What the shell asks of an application. Wheelhouse and the gallery are the
/// two intended implementors.
pub trait App {
    /// The tree for the window described by `cx`.
    fn view(&mut self, cx: &mut Cx) -> Node;
    /// A routed message: change state. The shell draws again afterwards.
    fn update(&mut self, msg: Msg, cx: &mut Cx);
    /// Draw `frame` (already resolved against the host's flags) into `window`.
    fn present(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText);
    /// A file was dropped on the window (one call per file). The shell draws
    /// again afterwards. Ignored by default.
    fn file_dropped(&mut self, _path: PathBuf, _cx: &mut Cx) {}
    /// The editor taking text now, if one is. While one is, keys are offered to
    /// [`typed`](Self::typed) and the OS input method is on. Changing it, or
    /// losing window focus, abandons what was being composed. None by default.
    fn text_target(&self) -> Option<Id> {
        None
    }
    /// Something typed, offered before it is routed. True when the app used it;
    /// otherwise Tab, Enter and Space route as usual.
    fn typed(&mut self, _typed: &Typed, _cx: &mut Cx) -> bool {
        false
    }
    /// The primary button went down at `at`, in the frame's pixels: called
    /// before the message the press routes to, for an app that needs the place.
    fn pressed(&mut self, _at: (f32, f32), _cx: &mut Cx) {}
    /// True while a scrolling menu or dialog is open whose clipped controls
    /// Tab must still reach: the app then scrolls the focused one into view
    /// itself (`rusty_ui::settle`) and the shell leaves them in the tab order.
    /// Otherwise a control clipped out of sight is not focusable. No by default.
    fn reveals_focus(&self) -> bool {
        false
    }
    /// The user asked to close the window. False keeps it open, for unsaved
    /// work; the app's own `Cx::window.close()` is not asked. Yes by default.
    fn close_requested(&mut self, _cx: &mut Cx) -> bool {
        true
    }
}

/// Logical px from the window's border that start a resize, when undecorated.
const RESIZE_INSET: f32 = 6.0;

/// How to open the window.
#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    /// Initial inner size in logical px.
    pub size: (f64, f64),
    /// Accessibility flags winit cannot read from the OS.
    pub flags: Flags,
    /// Whether the OS draws the title bar and frame. Off: the app draws its
    /// own bar and drives the window with `Cx::window`.
    pub decorations: bool,
}

/// Why the shell stopped.
#[derive(Debug)]
pub enum Error {
    /// The embedded interface fonts did not parse.
    Fonts,
    Loop(winit::error::EventLoopError),
    /// The event loop started but the OS refused to make the window.
    Window(winit::error::OsError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Fonts => write!(f, "the embedded fonts did not parse"),
            Error::Loop(e) => write!(f, "event loop: {e}"),
            Error::Window(e) => write!(f, "window: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// Open a window and run `app` until it closes.
pub fn run(config: Config, app: impl App) -> Result<(), Error> {
    let font = UiText::embedded().ok_or(Error::Fonts)?;
    let event_loop = EventLoop::new().map_err(Error::Loop)?;
    let mut shell = Shell {
        config,
        app,
        font,
        start: Instant::now(),
        window: None,
        host: Host::new((1.0, 1.0), 1.0, Flags::default()),
        frame: Frame::default(),
        cursor: (0.0, 0.0),
        edge: None,
        mods: ModifiersState::empty(),
        failed: None,
        io: Io {
            clipboard: open_clipboard(),
            dialogs: open_dialogs(),
            commands: Commands::default(),
        },
        closing: false,
        composition: Composition::default(),
    };
    event_loop.run_app(&mut shell).map_err(Error::Loop)?;
    shell.failed.map_or(Ok(()), |e| Err(Error::Window(e)))
}

struct Shell<A: App> {
    config: Config,
    app: A,
    font: UiText,
    start: Instant,
    window: Option<Arc<Window>>,
    host: Host,
    /// The last composed frame: what input is routed against.
    frame: Frame,
    cursor: (f32, f32),
    /// The resize edge under the cursor (undecorated, not maximized only).
    edge: Option<Edge>,
    mods: ModifiersState,
    /// Why the window could not be made, reported when the loop ends.
    failed: Option<winit::error::OsError>,
    io: Io,
    /// The app asked to close the window; the loop ends at the next event.
    closing: bool,
    composition: Composition,
}

/// Where the input method stands.
///
/// Its events do not say which composition they belong to. So once one is
/// abandoned, nothing is taken until the method reports that it ended or began
/// anew (`Ime::Disabled` or `Ime::Enabled`). This relies on winit delivering
/// what the old composition queued before either: on Windows each composition
/// is bracketed by the two, and elsewhere restarting the method sends them.
#[derive(Clone, Copy, Debug, Default)]
struct Composition {
    /// The editor the input method was last turned on for.
    enabled_for: Option<Id>,
    /// Uncommitted text is showing: the keys belong to the method.
    pending: bool,
    /// A composition was abandoned and may still have events queued.
    stale: bool,
}

impl<A: App> Shell<A> {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn send(&mut self, event: HostEvent) {
        let Some(msg) = self.host.handle(event, &self.frame) else {
            return;
        };
        let now = self.now();
        let mut cx = cx(&mut self.host, &mut self.io, now);
        self.app.update(msg, &mut cx);
        self.host.frames.request();
        self.run_commands();
    }

    /// Run what the app queued for its window. Close is deferred to the loop.
    fn run_commands(&mut self) {
        for command in self.io.commands.take() {
            let Some(window) = &self.window else { continue };
            match command {
                Command::Drag => {
                    if let Err(e) = window.drag_window() {
                        eprintln!("host: drag_window: {e}");
                    }
                }
                Command::Minimize => window.set_minimized(true),
                Command::ToggleMaximize => window.set_maximized(!window.is_maximized()),
                Command::Close => self.closing = true,
            }
        }
        self.follow_text_target();
    }

    /// Follows the app's editor: a change abandons the composition.
    fn follow_text_target(&mut self) {
        let target = self.app.text_target();
        if target != self.composition.enabled_for {
            self.abandon_composition(target);
        }
    }

    /// Drops what was being composed and restarts the input method for
    /// `target`, leaving it off when there is none.
    fn abandon_composition(&mut self, target: Option<Id>) {
        if let Some(window) = &self.window {
            if self.composition.enabled_for.is_some() {
                window.set_ime_allowed(false);
            }
            if target.is_some() {
                window.set_ime_allowed(true);
            }
        }
        self.composition = Composition {
            enabled_for: target,
            pending: false,
            stale: true,
        };
    }

    /// The resize edge at the cursor, or none: edges only exist on an
    /// undecorated window that is not maximized.
    fn edge_here(&self) -> Option<Edge> {
        let window = self.window.as_ref()?;
        if self.config.decorations || window.is_maximized() {
            return None;
        }
        edge_at(self.cursor, self.host.size, RESIZE_INSET * self.host.scale)
    }

    /// Show the resize cursor over an edge, the default one off it.
    fn track_edge(&mut self) {
        let edge = self.edge_here();
        if edge == self.edge {
            return;
        }
        self.edge = edge;
        if let Some(window) = &self.window {
            window.set_cursor(edge.map_or(CursorIcon::Default, cursor_icon));
        }
    }

    /// A press on an edge starts a resize instead of a click. True when it did.
    fn start_resize(&mut self) -> bool {
        let Some(edge) = self.edge_here() else {
            return false;
        };
        if let Some(window) = &self.window
            && let Err(e) = window.drag_resize_window(resize_direction(edge))
        {
            eprintln!("host: drag_resize_window: {e}");
        }
        true
    }

    /// Calls the app, then draws again and runs what it queued.
    fn tell<T>(&mut self, call: impl FnOnce(&mut A, &mut Cx) -> T) -> T {
        let now = self.now();
        let mut cx = cx(&mut self.host, &mut self.io, now);
        let answer = call(&mut self.app, &mut cx);
        self.host.frames.request();
        self.run_commands();
        answer
    }

    /// Offers `typed` to an app that is editing text. True when it was used.
    fn offer(&mut self, typed: Typed) -> bool {
        self.app.text_target().is_some() && self.tell(|app, cx| app.typed(&typed, cx))
    }

    /// A key press. A synthetic one, which winit reports for keys already held
    /// when the window gains focus, was not typed here and does nothing.
    fn key(&mut self, key: &Key, text: Option<&str>, synthetic: bool) {
        if synthetic {
            return;
        }
        if self.composition.pending {
            return;
        }
        if typed_key(key, text, self.mods).is_some_and(|typed| self.offer(typed)) {
            return;
        }
        self.send(HostEvent::Key(host_key(key, self.mods.shift_key())));
    }

    fn input_method(&mut self, ime: Ime) {
        match ime {
            Ime::Preedit(text, _) => {
                self.composition.pending = !self.composition.stale && !text.is_empty();
            }
            Ime::Commit(text) => {
                self.composition.pending = false;
                if !self.composition.stale {
                    self.offer(Typed::Text(text));
                }
            }
            Ime::Enabled | Ime::Disabled => {
                self.composition.pending = false;
                self.composition.stale = false;
            }
        }
    }

    fn drop_file(&mut self, path: PathBuf) {
        let now = self.now();
        let mut cx = cx(&mut self.host, &mut self.io, now);
        self.app.file_dropped(path, &mut cx);
        self.host.frames.request();
        self.run_commands();
    }

    fn handle_window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.tell(|app, cx| app.close_requested(cx)) {
                    event_loop.exit();
                }
            }
            WindowEvent::Ime(ime) => self.input_method(ime),
            WindowEvent::Focused(false) => self.abandon_composition(self.composition.enabled_for),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(PhysicalSize { width, height }) => {
                self.send(HostEvent::Resize {
                    w: width as f32,
                    h: height as f32,
                });
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.send(HostEvent::Scale(scale_factor as f32));
            }
            WindowEvent::DroppedFile(path) => self.drop_file(path),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved {
                position: PhysicalPosition { x, y },
                ..
            } => {
                self.cursor = (x as f32, y as f32);
                self.track_edge();
                self.send(HostEvent::Move {
                    x: self.cursor.0,
                    y: self.cursor.1,
                });
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if self.start_resize() {
                    return;
                }
                let (x, y) = self.cursor;
                self.tell(|app, cx| app.pressed((x, y), cx));
                self.send(HostEvent::Click { x, y });
                self.send(HostEvent::Press { x, y });
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                let (x, y) = self.cursor;
                self.send(HostEvent::Release { x, y });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = self.cursor;
                self.send(HostEvent::Wheel {
                    x,
                    y,
                    dy: wheel_dy(delta),
                });
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.text.as_deref(), is_synthetic);
            }
            _ => {}
        }
    }

    fn redraw(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let now = self.start.elapsed();
        self.frame = render(&mut self.host, &mut self.app, &mut self.io, &self.font, now);
        self.app.present(&window, &self.frame, &mut self.font);
        self.host.frames.drawn(now);
        self.run_commands();
    }
}

/// The context the app sees now.
fn cx<'a>(host: &'a mut Host, io: &'a mut Io, now: Duration) -> Cx<'a> {
    host.frames.fire(now);
    Cx {
        size: host.size,
        scale: host.scale,
        flags: host.flags,
        focus: host.focus.owner(),
        now,
        frames: &mut host.frames,
        clipboard: &mut *io.clipboard,
        dialogs: &mut *io.dialogs,
        window: &mut io.commands,
    }
}

/// The OS clipboard when the feature is on and it opens; else one in memory.
fn open_clipboard() -> Box<dyn Clipboard> {
    #[cfg(feature = "clipboard")]
    if let Ok(system) = crate::clipboard::System::new() {
        return Box::new(system);
    }
    Box::new(Memory::default())
}

/// The OS dialogs when the feature is on; else ones that always cancel.
fn open_dialogs() -> Box<dyn Dialogs> {
    #[cfg(feature = "dialogs")]
    return Box::new(crate::dialogs::System);
    #[cfg(not(feature = "dialogs"))]
    Box::new(Declined)
}

/// Build the app's tree and compose it for the host's window, with the flags
/// applied and only the controls that can be seen left in the tab order: the
/// part of a redraw that needs no window.
fn render(host: &mut Host, app: &mut impl App, io: &mut Io, font: &UiText, now: Duration) -> Frame {
    let (w, h) = host.size;
    let tree = app.view(&mut cx(host, io, now));
    let area = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    let frame = compose(&tree, area, font).with_flags(host.flags);
    if app.reveals_focus() {
        frame
    } else {
        reachable(frame)
    }
}

impl<A: App> ApplicationHandler for Shell<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_decorations(self.config.decorations)
            .with_inner_size(winit::dpi::LogicalSize::new(
                self.config.size.0,
                self.config.size.1,
            ));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => window,
            Err(e) => {
                self.failed = Some(e);
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        self.host = Host::new(
            (size.width as f32, size.height as f32),
            window.scale_factor() as f32,
            self.config.flags,
        );
        window.request_redraw();
        self.window = Some(Arc::new(window));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.handle_window_event(event_loop, event);
        if self.closing {
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let flow = control_flow(self.host.frames.next(self.now()), self.start);
        if flow == ControlFlow::Poll {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            // Wait for the redraw: it clears the request, so this is not a busy loop.
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            event_loop.set_control_flow(flow);
        }
    }
}

fn resize_direction(edge: Edge) -> ResizeDirection {
    match edge {
        Edge::North => ResizeDirection::North,
        Edge::South => ResizeDirection::South,
        Edge::East => ResizeDirection::East,
        Edge::West => ResizeDirection::West,
        Edge::NorthEast => ResizeDirection::NorthEast,
        Edge::NorthWest => ResizeDirection::NorthWest,
        Edge::SouthEast => ResizeDirection::SouthEast,
        Edge::SouthWest => ResizeDirection::SouthWest,
    }
}

fn cursor_icon(edge: Edge) -> CursorIcon {
    match edge {
        Edge::North | Edge::South => CursorIcon::NsResize,
        Edge::East | Edge::West => CursorIcon::EwResize,
        Edge::NorthEast | Edge::SouthWest => CursorIcon::NeswResize,
        Edge::NorthWest | Edge::SouthEast => CursorIcon::NwseResize,
    }
}

/// The key a winit logical key stands for.
pub fn host_key(key: &Key, shift: bool) -> HostKey {
    match key {
        Key::Named(NamedKey::Tab) if shift => HostKey::BackTab,
        Key::Named(NamedKey::Tab) => HostKey::Tab,
        Key::Named(NamedKey::Enter) => HostKey::Enter,
        Key::Named(NamedKey::Space) => HostKey::Space,
        Key::Named(NamedKey::Escape) => HostKey::Escape,
        Key::Named(NamedKey::ArrowUp) => HostKey::Up,
        Key::Named(NamedKey::ArrowDown) => HostKey::Down,
        Key::Named(NamedKey::ArrowLeft) => HostKey::Left,
        Key::Named(NamedKey::ArrowRight) => HostKey::Right,
        Key::Character(c) if c.as_str() == " " => HostKey::Space,
        _ => HostKey::Other,
    }
}

/// What a pressed key types: an editing key, a command shortcut, or the text
/// winit says it produces. `None` for a modifier or a key with no meaning here.
pub fn typed_key(key: &Key, text: Option<&str>, mods: ModifiersState) -> Option<Typed> {
    // AltGr arrives as Ctrl+Alt and types characters.
    let command = (mods.control_key() && !mods.alt_key()) || mods.super_key();
    let held = Mods {
        shift: mods.shift_key(),
        command,
    };
    let edit = match key {
        Key::Named(NamedKey::ArrowLeft) => Some(EditKey::Left),
        Key::Named(NamedKey::ArrowRight) => Some(EditKey::Right),
        Key::Named(NamedKey::ArrowUp) => Some(EditKey::Up),
        Key::Named(NamedKey::ArrowDown) => Some(EditKey::Down),
        Key::Named(NamedKey::Home) => Some(EditKey::Home),
        Key::Named(NamedKey::End) => Some(EditKey::End),
        Key::Named(NamedKey::PageUp) => Some(EditKey::PageUp),
        Key::Named(NamedKey::PageDown) => Some(EditKey::PageDown),
        Key::Named(NamedKey::Backspace) => Some(EditKey::Backspace),
        Key::Named(NamedKey::Delete) => Some(EditKey::Delete),
        Key::Named(NamedKey::Enter) => Some(EditKey::Enter),
        Key::Named(NamedKey::Tab) => Some(EditKey::Tab),
        Key::Named(NamedKey::Escape) => Some(EditKey::Escape),
        _ => None,
    };
    if let Some(edit) = edit {
        return Some(Typed::Key(edit, held));
    }
    if command {
        let Key::Character(c) = key else { return None };
        let c = c.chars().next()?.to_ascii_lowercase();
        return Some(Typed::Command(c, held));
    }
    text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        .map(|t| Typed::Text(t.to_owned()))
}

/// A wheel turn as px of scroll: positive scrolls content up (the wheel
/// turned toward the user), the opposite sign to winit's.
pub fn wheel_dy(delta: MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => -y * LINE_PX,
        MouseScrollDelta::PixelDelta(p) => -(p.y as f32),
    }
}

/// The event loop's control flow for what the scheduler says: `Poll` here
/// means "draw now", which the caller turns into a redraw request.
pub fn control_flow(next: Next, start: Instant) -> ControlFlow {
    match next {
        Next::Now => ControlFlow::Poll,
        Next::At(at) => ControlFlow::WaitUntil(start + at),
        Next::Idle => ControlFlow::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_and_shift_tab_goes_back() {
        assert_eq!(host_key(&Key::Named(NamedKey::Tab), false), HostKey::Tab);
        assert_eq!(host_key(&Key::Named(NamedKey::Tab), true), HostKey::BackTab);
        assert_eq!(
            host_key(&Key::Named(NamedKey::Enter), false),
            HostKey::Enter
        );
        assert_eq!(
            host_key(&Key::Named(NamedKey::Space), false),
            HostKey::Space
        );
        assert_eq!(host_key(&Key::Character(" ".into()), false), HostKey::Space);
        assert_eq!(host_key(&Key::Character("a".into()), false), HostKey::Other);
        assert_eq!(
            host_key(&Key::Named(NamedKey::Escape), false),
            HostKey::Escape
        );
        assert_eq!(host_key(&Key::Named(NamedKey::ArrowUp), false), HostKey::Up);
        assert_eq!(
            host_key(&Key::Named(NamedKey::ArrowDown), false),
            HostKey::Down
        );
        assert_eq!(
            host_key(&Key::Named(NamedKey::ArrowLeft), false),
            HostKey::Left
        );
        assert_eq!(
            host_key(&Key::Named(NamedKey::ArrowRight), false),
            HostKey::Right
        );
        assert_eq!(host_key(&Key::Named(NamedKey::F1), false), HostKey::Other);
    }

    #[test]
    fn a_wheel_turn_toward_the_user_scrolls_content_up() {
        assert_eq!(wheel_dy(MouseScrollDelta::LineDelta(0.0, 1.0)), -LINE_PX);
        assert_eq!(
            wheel_dy(MouseScrollDelta::LineDelta(0.0, -2.0)),
            2.0 * LINE_PX
        );
        assert_eq!(
            wheel_dy(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                0.0, 12.0
            ))),
            -12.0
        );
    }

    #[test]
    fn the_scheduler_maps_to_control_flow() {
        let t = Instant::now();
        assert_eq!(control_flow(Next::Now, t), ControlFlow::Poll);
        assert_eq!(control_flow(Next::Idle, t), ControlFlow::Wait);
        let at = Duration::from_millis(250);
        assert_eq!(
            control_flow(Next::At(at), t),
            ControlFlow::WaitUntil(t + at)
        );
    }

    /// An app that asks for a timer and an animation from `view`.
    struct Timed {
        wake: Option<Duration>,
        animate: bool,
        seen_focus: Option<Id>,
    }

    impl App for Timed {
        fn view(&mut self, cx: &mut Cx) -> Node {
            self.seen_focus = cx.focus;
            if let Some(at) = self.wake {
                cx.frames.wake_at(cx.now + at);
            }
            cx.frames.animating(self.animate);
            Node::row().id(1).focusable().height(10.0)
        }
        fn update(&mut self, _: Msg, _: &mut Cx) {}
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
    }

    fn timed(wake: Option<Duration>, animate: bool) -> Timed {
        Timed {
            wake,
            animate,
            seen_focus: None,
        }
    }

    #[test]
    fn an_app_can_schedule_a_timer_and_an_animation_through_view() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let t0 = Duration::from_millis(100);

        let mut app = timed(Some(Duration::from_millis(250)), false);
        render(&mut host, &mut app, &mut Io::default(), &font, t0);
        host.frames.drawn(t0);
        assert_eq!(host.frames.next(t0), Next::At(Duration::from_millis(350)));

        let mut app = timed(None, true);
        render(&mut host, &mut app, &mut Io::default(), &font, t0);
        host.frames.drawn(t0);
        assert_eq!(
            host.frames.next(t0),
            Next::Now,
            "an animation draws every frame"
        );
    }

    #[test]
    fn a_timer_rearmed_from_view_survives_its_own_firing() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let period = Duration::from_millis(250);
        let mut app = timed(Some(period), false);

        let t0 = Duration::from_millis(100);
        render(&mut host, &mut app, &mut Io::default(), &font, t0);
        host.frames.drawn(t0);
        let t1 = t0 + period;
        assert_eq!(host.frames.next(t1), Next::Now, "the timer is due");
        render(&mut host, &mut app, &mut Io::default(), &font, t1);
        host.frames.drawn(t1);
        assert_eq!(host.frames.next(t1), Next::At(t1 + period));
    }

    #[test]
    fn a_timer_armed_by_update_after_a_deadline_survives_the_redraw() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let mut app = timed(None, false);
        let t0 = Duration::from_millis(0);
        host.frames.wake_at(Duration::from_millis(100));
        host.frames.drawn(t0);

        let t1 = Duration::from_millis(110);
        let mut io = Io::default();
        let c = cx(&mut host, &mut io, t1);
        c.frames.wake_at(Duration::from_millis(500));
        render(&mut host, &mut app, &mut Io::default(), &font, t1);
        host.frames.drawn(t1);
        assert_eq!(host.frames.next(t1), Next::At(Duration::from_millis(500)));
    }

    #[test]
    fn view_sees_the_focus_owner_after_tab() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let mut app = timed(None, false);
        let frame = render(
            &mut host,
            &mut app,
            &mut Io::default(),
            &font,
            Duration::ZERO,
        );
        assert_eq!(app.seen_focus, None);
        host.handle(HostEvent::Key(HostKey::Tab), &frame);
        render(
            &mut host,
            &mut app,
            &mut Io::default(),
            &font,
            Duration::ZERO,
        );
        assert_eq!(app.seen_focus, Some(1));
    }

    #[test]
    fn the_app_copies_and_pastes_through_cx() {
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let mut io = Io::default();
        let c = cx(&mut host, &mut io, Duration::ZERO);
        c.clipboard.set_text("hello").unwrap();
        assert_eq!(c.clipboard.get_text(), Ok(Some("hello".into())));
        assert_eq!(io.clipboard.get_text(), Ok(Some("hello".into())));
    }

    #[test]
    fn the_app_reaches_dialogs_through_cx_and_they_cancel_by_default() {
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let mut io = Io::default();
        let c = cx(&mut host, &mut io, Duration::ZERO);
        assert_eq!(c.dialogs.open_file("Open", &[]), None);
    }

    /// An app that records the files dropped on it.
    #[derive(Default)]
    struct Drops(Vec<PathBuf>);

    impl App for Drops {
        fn view(&mut self, _: &mut Cx) -> Node {
            Node::column()
        }
        fn update(&mut self, _: Msg, _: &mut Cx) {}
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
        fn file_dropped(&mut self, path: PathBuf, _: &mut Cx) {
            self.0.push(path);
        }
    }

    #[test]
    fn dropped_files_reach_the_app_in_order_and_schedule_a_frame() {
        let mut shell = Shell {
            config: Config {
                title: String::new(),
                size: (50.0, 50.0),
                flags: Flags::default(),
                decorations: true,
            },
            app: Drops::default(),
            font: UiText::embedded().expect("fonts"),
            start: Instant::now(),
            window: None,
            host: Host::new((50.0, 50.0), 1.0, Flags::default()),
            frame: Frame::default(),
            cursor: (0.0, 0.0),
            edge: None,
            mods: ModifiersState::empty(),
            failed: None,
            io: Io::default(),
            closing: false,
            composition: Composition::default(),
        };
        shell.host.frames.drawn(Duration::ZERO);
        assert_ne!(shell.host.frames.next(Duration::ZERO), Next::Now);
        shell.drop_file(PathBuf::from("a.md"));
        shell.drop_file(PathBuf::from("b.md"));
        assert_eq!(shell.app.0, [PathBuf::from("a.md"), PathBuf::from("b.md")]);
        assert_eq!(shell.host.frames.next(Duration::ZERO), Next::Now);
    }

    #[test]
    fn commands_queued_by_update_wait_for_the_shell_and_close_is_deferred() {
        let mut host = Host::new((50.0, 50.0), 1.0, Flags::default());
        let mut io = Io::default();
        let c = cx(&mut host, &mut io, Duration::ZERO);
        c.window.drag();
        c.window.close();
        assert_eq!(io.commands.take(), [Command::Drag, Command::Close]);
    }

    /// An app whose second button is clipped out of sight by a short scroll box.
    struct Clipped {
        routed: Vec<Id>,
    }

    impl App for Clipped {
        fn view(&mut self, _: &mut Cx) -> Node {
            Node::column().child(
                Node::column()
                    .id(9)
                    .scroll(0.0)
                    .height(30.0)
                    .child(Node::row().id(1).focusable().height(30.0))
                    .child(Node::row().id(2).focusable().height(30.0)),
            )
        }
        fn update(&mut self, msg: Msg, _: &mut Cx) {
            self.routed.push(msg.id);
        }
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
    }

    #[test]
    fn tab_skips_and_enter_cannot_activate_a_clipped_control() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((100.0, 100.0), 1.0, Flags::default());
        let mut app = Clipped { routed: vec![] };
        let frame = render(
            &mut host,
            &mut app,
            &mut Io::default(),
            &font,
            Duration::ZERO,
        );
        assert_eq!(frame.focus, [1]);
        for _ in 0..3 {
            host.handle(HostEvent::Key(HostKey::Tab), &frame);
            assert_eq!(host.focus.owner(), Some(1));
        }
        host.focus.set(2);
        assert_eq!(host.handle(HostEvent::Key(HostKey::Enter), &frame), None);
    }

    /// `Clipped`, but a scrolling dialog that reveals focus itself.
    struct Revealing(Clipped);

    impl App for Revealing {
        fn view(&mut self, cx: &mut Cx) -> Node {
            self.0.view(cx)
        }
        fn update(&mut self, msg: Msg, cx: &mut Cx) {
            self.0.update(msg, cx);
        }
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
        fn reveals_focus(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_scrolling_dialog_keeps_clipped_controls_in_the_tab_order() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((100.0, 100.0), 1.0, Flags::default());
        let mut app = Revealing(Clipped { routed: vec![] });
        let frame = render(
            &mut host,
            &mut app,
            &mut Io::default(),
            &font,
            Duration::ZERO,
        );
        assert_eq!(frame.focus, [1, 2]);
        for want in [1, 2, 1] {
            host.handle(HostEvent::Key(HostKey::Tab), &frame);
            assert_eq!(host.focus.owner(), Some(want));
        }
    }

    /// A dialog of three 28px buttons in a 56px scroll layer that scrolls the
    /// focused one into view while it builds its tree, as `rusty_ui::layer_scroll`
    /// asks of its caller.
    #[derive(Default)]
    struct Dialog {
        offset: f32,
        routed: Vec<Id>,
    }

    impl Dialog {
        const AT: Rect = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 56.0,
        };
        fn content() -> Node {
            (1..=3).fold(Node::column(), |c, id| {
                c.child(Node::row().id(id).focusable().height(28.0))
            })
        }
    }

    impl App for Dialog {
        fn view(&mut self, cx: &mut Cx) -> Node {
            let font = UiText::embedded().expect("fonts");
            self.offset = rusty_ui::settle(
                &Self::content(),
                &font,
                Self::AT.w,
                Self::AT.h,
                self.offset,
                cx.focus,
            );
            rusty_ui::layer_scroll(cx.size, Self::AT, 90, (91, self.offset), Self::content())
        }
        fn update(&mut self, msg: Msg, _: &mut Cx) {
            self.routed.push(msg.id);
        }
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
        fn reveals_focus(&self) -> bool {
            true
        }
    }

    #[test]
    fn tab_reveals_the_next_dialog_button_and_enter_before_the_redraw_presses_nothing() {
        let font = UiText::embedded().expect("fonts");
        let mut host = Host::new((100.0, 100.0), 1.0, Flags::default());
        let mut app = Dialog::default();
        let draw = |host: &mut Host, app: &mut Dialog| {
            render(host, app, &mut Io::default(), &font, Duration::ZERO)
        };
        let mut frame = draw(&mut host, &mut app);
        assert_eq!(frame.focus, [1, 2, 3], "the hidden one stays tabbable");
        for want in [1, 2, 3] {
            // Tab lands on the next control; the recompose scrolls it into view.
            let msg = host.handle(HostEvent::Key(HostKey::Tab), &frame);
            assert_eq!((msg.is_none(), host.focus.owner()), (true, Some(want)));
            if want == 3 {
                // The stale frame does not show button 3: Enter presses nothing.
                assert_eq!(host.handle(HostEvent::Key(HostKey::Enter), &frame), None);
            }
            frame = draw(&mut host, &mut app);
        }
        assert!(
            frame.hits.iter().any(|h| h.id == 3),
            "button 3 was revealed"
        );
        let msg = host.handle(HostEvent::Key(HostKey::Enter), &frame);
        assert_eq!(msg.map(|m| m.id), Some(3));
        // Shift-Tab goes back to 2 and reveals it again; the scrim is never focused.
        host.handle(HostEvent::Key(HostKey::BackTab), &frame);
        assert_eq!(host.focus.owner(), Some(2));
        assert!(!frame.focus.contains(&90));
    }

    /// An app that records what it is typed and what is routed to it, and can
    /// refuse to close. Its view has one button, id 1.
    #[derive(Default)]
    struct Editor {
        target: Option<Id>,
        uses: bool,
        dirty: bool,
        heard: Vec<(Id, Typed)>,
        routed: Vec<Id>,
    }

    impl App for Editor {
        fn view(&mut self, _: &mut Cx) -> Node {
            Node::column().child(Node::row().id(1).focusable().height(30.0))
        }
        fn update(&mut self, msg: Msg, _: &mut Cx) {
            self.routed.push(msg.id);
        }
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
        fn text_target(&self) -> Option<Id> {
            self.target
        }
        fn typed(&mut self, typed: &Typed, _: &mut Cx) -> bool {
            if let Some(target) = self.target {
                self.heard.push((target, typed.clone()));
            }
            self.uses
        }
        fn close_requested(&mut self, _: &mut Cx) -> bool {
            !self.dirty
        }
    }

    fn editing(uses: bool) -> Editor {
        Editor {
            target: Some(7),
            uses,
            ..Editor::default()
        }
    }

    fn shell(app: Editor) -> Shell<Editor> {
        let mut shell = Shell {
            config: Config {
                title: String::new(),
                size: (50.0, 50.0),
                flags: Flags::default(),
                decorations: true,
            },
            app,
            font: UiText::embedded().expect("fonts"),
            start: Instant::now(),
            window: None,
            host: Host::new((50.0, 50.0), 1.0, Flags::default()),
            frame: Frame::default(),
            cursor: (0.0, 0.0),
            edge: None,
            mods: ModifiersState::empty(),
            failed: None,
            io: Io::default(),
            closing: false,
            composition: Composition::default(),
        };
        shell.frame = render(
            &mut shell.host,
            &mut shell.app,
            &mut shell.io,
            &shell.font,
            Duration::ZERO,
        );
        shell.host.frames.drawn(Duration::ZERO);
        shell
    }

    /// Focus the button, then press Enter and Space.
    fn activate(shell: &mut Shell<Editor>) {
        shell.key(&Key::Named(NamedKey::Tab), None, false);
        shell.key(&Key::Named(NamedKey::Enter), Some("\r"), false);
        shell.key(&Key::Named(NamedKey::Space), Some(" "), false);
    }

    fn preedit(text: &str) -> Ime {
        Ime::Preedit(text.into(), None)
    }

    fn text(t: &str) -> Typed {
        Typed::Text(t.into())
    }

    fn character(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn keys_type_text_editing_keys_or_commands() {
        let none = ModifiersState::empty();
        let text = |t: &str| Some(Typed::Text(t.into()));
        assert_eq!(typed_key(&character("é"), Some("é"), none), text("é"));
        let space = Key::Named(NamedKey::Space);
        assert_eq!(typed_key(&space, Some(" "), none), text(" "));
        let shift = ModifiersState::SHIFT;
        let held = Mods {
            shift: true,
            command: false,
        };
        assert_eq!(
            typed_key(&Key::Named(NamedKey::ArrowLeft), None, shift),
            Some(Typed::Key(EditKey::Left, held))
        );
        // A control character in the text is not text to insert.
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(
            typed_key(&enter, Some("\r"), none),
            Some(Typed::Key(EditKey::Enter, Mods::default()))
        );
        let command = Mods {
            shift: false,
            command: true,
        };
        let save = Some(Typed::Command('s', command));
        let control = ModifiersState::CONTROL;
        assert_eq!(typed_key(&character("S"), Some("\u{13}"), control), save);
        assert_eq!(
            typed_key(&character("s"), None, ModifiersState::SUPER),
            save
        );
        let alt_gr = control | ModifiersState::ALT;
        assert_eq!(typed_key(&character("@"), Some("@"), alt_gr), text("@"));
        assert_eq!(typed_key(&Key::Named(NamedKey::Shift), None, shift), None);
    }

    #[test]
    fn an_app_that_takes_no_text_is_offered_none_and_keys_route() {
        let mut shell = shell(Editor::default());
        shell.input_method(Ime::Commit("b".into()));
        activate(&mut shell);
        assert_eq!(shell.app.heard, []);
        assert_eq!(shell.app.routed, [1, 1]);
    }

    #[test]
    fn a_used_key_is_not_also_routed_and_an_unused_one_is() {
        let mut used = shell(editing(true));
        activate(&mut used);
        assert_eq!(used.app.heard.len(), 3);
        assert!(used.app.routed.is_empty());

        let mut unused = shell(editing(false));
        activate(&mut unused);
        assert_eq!(unused.app.heard.len(), 3);
        assert_eq!(unused.app.routed, [1, 1]);
    }

    #[test]
    fn a_synthetic_press_neither_types_nor_routes() {
        let mut shell = shell(editing(false));
        shell.mods = ModifiersState::CONTROL;
        shell.key(&character("s"), None, true);
        shell.mods = ModifiersState::empty();
        shell.key(&character("a"), Some("a"), true);
        shell.key(&Key::Named(NamedKey::Tab), None, true);
        shell.key(&Key::Named(NamedKey::Enter), None, true);
        assert_eq!(shell.app.heard, []);
        assert!(shell.app.routed.is_empty());
        assert_eq!(shell.host.focus.owner(), None);
    }

    #[test]
    fn composing_owns_the_keys_and_commits_once() {
        let mut shell = shell(editing(true));
        shell.input_method(preedit("に"));
        shell.key(&character("n"), Some("n"), false);
        shell.input_method(preedit(""));
        shell.input_method(Ime::Commit("日".into()));
        shell.key(&character("b"), Some("b"), false);
        assert_eq!(shell.app.heard, [(7, text("日")), (7, text("b"))]);
    }

    /// An editor whose composition is in progress.
    fn composing() -> Shell<Editor> {
        let mut shell = shell(editing(true));
        shell.follow_text_target();
        shell.input_method(Ime::Enabled);
        shell.input_method(preedit("に"));
        shell
    }

    fn switch(shell: &mut Shell<Editor>, target: Option<Id>) {
        shell.app.target = target;
        shell.follow_text_target();
    }

    /// What an abandoned composition may still have queued.
    fn late(shell: &mut Shell<Editor>) {
        shell.input_method(preedit("にほ"));
        shell.input_method(preedit(""));
        shell.input_method(Ime::Commit("日".into()));
    }

    #[test]
    fn leaving_the_editor_drops_the_composition_and_frees_the_keys() {
        let mut shell = composing();
        switch(&mut shell, None);
        activate(&mut shell);
        late(&mut shell);
        assert_eq!(shell.app.routed, [1, 1]);
        assert_eq!(shell.app.heard, []);
    }

    #[test]
    fn a_late_commit_reaches_no_editor_even_after_a_key() {
        for back in [false, true] {
            let mut shell = composing();
            switch(&mut shell, Some(8));
            if back {
                switch(&mut shell, Some(7));
            }
            let now = if back { 7 } else { 8 };
            shell.key(&character("a"), Some("a"), false);
            late(&mut shell);
            assert_eq!(shell.app.heard, [(now, text("a"))], "back: {back}");

            // The method reports the end, and a new composition is taken.
            shell.input_method(Ime::Disabled);
            shell.input_method(Ime::Enabled);
            shell.input_method(preedit("ご"));
            shell.input_method(Ime::Commit("語".into()));
            assert_eq!(shell.app.heard[1], (now, text("語")));
            assert_eq!(shell.app.heard.len(), 2);
        }
    }

    #[test]
    fn a_commit_after_focus_loss_is_dropped_while_keys_still_type() {
        let mut shell = composing();
        shell.abandon_composition(Some(7));
        late(&mut shell);
        shell.key(&character("b"), Some("b"), false);
        late(&mut shell);
        assert_eq!(shell.app.heard, [(7, text("b"))]);
        shell.input_method(Ime::Enabled);
        shell.input_method(Ime::Commit("直".into()));
        assert_eq!(shell.app.heard[1], (7, text("直")), "a direct commit");
    }

    #[test]
    fn the_app_decides_whether_the_window_closes() {
        let mut shell = shell(Editor {
            dirty: true,
            ..Editor::default()
        });
        assert!(!shell.tell(|app, cx| app.close_requested(cx)));
        shell.app.dirty = false;
        assert!(shell.tell(|app, cx| app.close_requested(cx)));
    }
}
