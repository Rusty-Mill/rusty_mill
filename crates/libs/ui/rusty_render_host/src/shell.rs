//! The winit window shell: one window, driven by [`Host`] and [`Frames`].
//!
//! The shell owns the OS side only. The app builds the view tree, hears the
//! messages and presents the composed frame (a CPU or wgpu presenter, a later
//! slice), so nothing here draws and no GPU is needed to build it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusty_render::{Flags, Frame, Id, Node, Rect, UiText, compose};
use rusty_ui::Msg;
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::clipboard::{Clipboard, Memory};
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
    /// Ask the window to move, minimize, maximize or close: what a custom
    /// title bar (`Config::decorations` off) needs. Run after this call.
    pub window: &'a mut Commands,
}

/// What the shell lends the app besides the host's own state.
pub(crate) struct Io {
    clipboard: Box<dyn Clipboard>,
    commands: Commands,
}

impl Default for Io {
    fn default() -> Self {
        Self {
            clipboard: Box::new(Memory::default()),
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
    /// Whether the app is editing text now. While it is, keys are offered to
    /// [`typed`](Self::typed) and the OS input method is on. No by default.
    fn takes_text(&self) -> bool {
        false
    }
    /// Something typed, offered before it is routed. True when the app used it;
    /// otherwise Tab, Enter and Space route as usual.
    fn typed(&mut self, _typed: &Typed, _cx: &mut Cx) -> bool {
        false
    }
    /// The primary button went down at `at`, in the frame's pixels: called
    /// before the message the press routes to, for an app that needs the place.
    fn pressed(&mut self, _at: (f32, f32), _cx: &mut Cx) {}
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
            commands: Commands::default(),
        },
        closing: false,
        text_input: false,
        composing: false,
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
    /// Whether the OS input method is on.
    text_input: bool,
    /// An input method is composing: it owns the keys.
    composing: bool,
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
        self.app.takes_text() && self.tell(|app, cx| app.typed(&typed, cx))
    }

    fn key(&mut self, key: &Key, text: Option<&str>) {
        if self.composing {
            return;
        }
        if typed_key(key, text, self.mods).is_some_and(|typed| self.offer(typed)) {
            return;
        }
        self.send(HostEvent::Key(host_key(key, self.mods.shift_key())));
    }

    fn input_method(&mut self, ime: Ime) {
        match ime {
            Ime::Preedit(text, _) => self.composing = !text.is_empty(),
            Ime::Commit(text) => {
                self.composing = false;
                self.offer(Typed::Text(text));
            }
            Ime::Enabled => {}
            Ime::Disabled => self.composing = false,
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
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = self.cursor;
                self.send(HostEvent::Wheel {
                    x,
                    y,
                    dy: wheel_dy(delta),
                });
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.text.as_deref());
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
        let wanted = self.app.takes_text();
        if wanted != self.text_input {
            window.set_ime_allowed(wanted);
            self.text_input = wanted;
            self.composing = false;
        }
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

/// Build the app's tree and compose it for the host's window, with the flags
/// applied: the part of a redraw that needs no window.
fn render(host: &mut Host, app: &mut impl App, io: &mut Io, font: &UiText, now: Duration) -> Frame {
    let (w, h) = host.size;
    let tree = app.view(&mut cx(host, io, now));
    compose(
        &tree,
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        },
        font,
    )
    .with_flags(host.flags)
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
            HostKey::Other
        );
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
            text_input: false,
            composing: false,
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

    /// An app that records what it is typed, and can refuse to close.
    #[derive(Default)]
    struct Editor {
        editing: bool,
        uses: bool,
        dirty: bool,
        heard: Vec<Typed>,
    }

    impl App for Editor {
        fn view(&mut self, _: &mut Cx) -> Node {
            Node::column()
        }
        fn update(&mut self, _: Msg, _: &mut Cx) {}
        fn present(&mut self, _: &Arc<Window>, _: &Frame, _: &mut UiText) {}
        fn takes_text(&self) -> bool {
            self.editing
        }
        fn typed(&mut self, typed: &Typed, _: &mut Cx) -> bool {
            self.heard.push(typed.clone());
            self.uses
        }
        fn close_requested(&mut self, _: &mut Cx) -> bool {
            !self.dirty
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
            text_input: false,
            composing: false,
        };
        shell.host.frames.drawn(Duration::ZERO);
        shell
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
    fn an_app_that_takes_no_text_is_not_offered_any() {
        let mut shell = shell(Editor::default());
        shell.key(&character("a"), Some("a"));
        shell.input_method(Ime::Commit("b".into()));
        assert_eq!(shell.app.heard, []);
    }

    #[test]
    fn used_text_is_not_also_routed_and_composing_owns_the_keys() {
        let mut shell = shell(Editor {
            editing: true,
            uses: true,
            ..Editor::default()
        });
        shell.key(&character("a"), Some("a"));
        shell.input_method(Ime::Preedit("に".into(), None));
        shell.key(&character("n"), Some("n"));
        shell.input_method(Ime::Commit("日".into()));
        shell.key(&character("b"), Some("b"));
        let text = |t: &str| Typed::Text(t.into());
        assert_eq!(shell.app.heard, [text("a"), text("日"), text("b")]);
        assert_eq!(shell.host.frames.next(Duration::ZERO), Next::Now);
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
