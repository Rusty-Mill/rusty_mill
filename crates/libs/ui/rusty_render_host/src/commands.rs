//! Window commands an app queues through `Cx::window`: the pure half of a
//! custom title bar and of opening more windows. The shell runs them after the
//! call that queued them, on the window that made the call.

use crate::window::{Config, WindowKey};

/// One thing the app asks of its window.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Start moving the window with the pointer (call on a press in the bar).
    Drag,
    Minimize,
    /// Maximize, or restore when already maximized.
    ToggleMaximize,
    /// Close the window; the loop ends when the last one closes.
    Close,
    /// Close another window; nothing happens if it is already closed.
    CloseWindow(WindowKey),
    /// Open a window under the key `Commands::open` handed out.
    Open(WindowKey, Config),
    /// Draw a window again: the way to show another window a change made in
    /// this one. `None`: every window.
    Redraw(Option<WindowKey>),
}

/// The commands queued since the shell last ran them, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Commands {
    queue: Vec<Command>,
    /// Windows asked for so far: the next key is one past it (`MAIN` is 0).
    opened: u32,
}

impl Commands {
    pub fn drag(&mut self) {
        self.queue.push(Command::Drag);
    }

    pub fn minimize(&mut self) {
        self.queue.push(Command::Minimize);
    }

    pub fn toggle_maximize(&mut self) {
        self.queue.push(Command::ToggleMaximize);
    }

    pub fn close(&mut self) {
        self.queue.push(Command::Close);
    }

    /// Ask for another window. Its key is yours at once; the window appears
    /// after this call returns, and `App::window_closed` says if it never does.
    pub fn open(&mut self, config: Config) -> WindowKey {
        self.opened += 1;
        let key = WindowKey(self.opened);
        self.queue.push(Command::Open(key, config));
        key
    }

    /// Close another window (this one: [`close`](Self::close)).
    pub fn close_window(&mut self, key: WindowKey) {
        self.queue.push(Command::CloseWindow(key));
    }

    /// Draw window `key` again, for state shared between windows. (This
    /// window is drawn again after every call anyway.)
    pub fn redraw_window(&mut self, key: WindowKey) {
        self.queue.push(Command::Redraw(Some(key)));
    }

    /// Draw every window again.
    pub fn redraw_all(&mut self) {
        self.queue.push(Command::Redraw(None));
    }

    /// Take the queued commands, leaving the queue empty.
    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.queue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_come_out_in_the_order_queued_and_only_once() {
        let mut c = Commands::default();
        c.drag();
        c.toggle_maximize();
        c.minimize();
        c.close();
        assert_eq!(
            c.take(),
            [
                Command::Drag,
                Command::ToggleMaximize,
                Command::Minimize,
                Command::Close
            ]
        );
        assert!(c.take().is_empty());
    }

    fn config() -> Config {
        Config {
            title: "side".into(),
            size: (10.0, 10.0),
            flags: rusty_render::Flags::default(),
            decorations: true,
        }
    }

    #[test]
    fn each_open_gets_its_own_key_that_is_never_the_main_one() {
        let mut c = Commands::default();
        let a = c.open(config());
        let b = c.open(config());
        assert_ne!(a, b);
        assert!(a != WindowKey::MAIN && b != WindowKey::MAIN);
        c.close_window(a);
        c.redraw_window(b);
        c.redraw_all();
        assert_eq!(
            c.take(),
            [
                Command::Open(a, config()),
                Command::Open(b, config()),
                Command::CloseWindow(a),
                Command::Redraw(Some(b)),
                Command::Redraw(None)
            ]
        );
        assert_ne!(c.open(config()), b, "keys go on after a take");
    }
}
