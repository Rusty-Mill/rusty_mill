//! The winit window shell: one window, driven by [`Host`] and [`Frames`].
//!
//! The shell owns the OS side only. The app builds the view tree, hears the
//! messages and presents the composed frame (a CPU or wgpu presenter, a later
//! slice), so nothing here draws and no GPU is needed to build it.

use std::time::{Duration, Instant};

use rusty_render::{Flags, Frame, Msg, Node, Rect, UiText, compose};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::{Host, HostEvent, HostKey, Next};

/// Device px one wheel notch scrolls.
const LINE_PX: f32 = 40.0;

/// What the shell asks of an application. Wheelhouse and the gallery are the
/// two intended implementors.
pub trait App {
    /// The tree for a window of `size` physical px at `scale`.
    fn view(&mut self, size: (f32, f32), scale: f32) -> Node;
    /// A routed message: change state. The shell draws again afterwards.
    fn update(&mut self, msg: Msg);
    /// Draw `frame` (already resolved against the host's flags) into `window`.
    fn present(&mut self, window: &Window, frame: &Frame, font: &mut UiText);
}

/// How to open the window.
#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    /// Initial inner size in logical px.
    pub size: (f64, f64),
    /// Accessibility flags winit cannot read from the OS.
    pub flags: Flags,
}

/// Why the shell stopped.
#[derive(Debug)]
pub enum Error {
    /// The embedded interface fonts did not parse.
    Fonts,
    Loop(winit::error::EventLoopError),
}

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
        mods: ModifiersState::empty(),
    };
    event_loop.run_app(&mut shell).map_err(Error::Loop)
}

struct Shell<A: App> {
    config: Config,
    app: A,
    font: UiText,
    start: Instant,
    window: Option<Window>,
    host: Host,
    /// The last composed frame: what input is routed against.
    frame: Frame,
    cursor: (f32, f32),
    mods: ModifiersState,
}

impl<A: App> Shell<A> {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn send(&mut self, event: HostEvent) {
        if let Some(msg) = self.host.handle(event, &self.frame) {
            self.app.update(msg);
            self.host.frames.request();
        }
    }

    fn redraw(&mut self) {
        let Some(window) = &self.window else { return };
        let (w, h) = self.host.size;
        let tree = self.app.view((w, h), self.host.scale);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        self.frame = compose(&tree, whole, &self.font).with_flags(self.host.flags);
        self.app.present(window, &self.frame, &mut self.font);
        let now = self.now();
        self.host.frames.drawn(now);
    }
}

impl<A: App> ApplicationHandler for Shell<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(winit::dpi::LogicalSize::new(
                self.config.size.0,
                self.config.size.1,
            ));
        let Ok(window) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let size = window.inner_size();
        self.host = Host::new(
            (size.width as f32, size.height as f32),
            window.scale_factor() as f32,
            self.config.flags,
        );
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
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
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved {
                position: PhysicalPosition { x, y },
                ..
            } => {
                self.cursor = (x as f32, y as f32);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let (x, y) = self.cursor;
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
                self.send(HostEvent::Key(host_key(
                    &event.logical_key,
                    self.mods.shift_key(),
                )));
            }
            _ => {}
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
}
