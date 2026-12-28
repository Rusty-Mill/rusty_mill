//! Window commands an app queues through `Cx::window`: the pure half of a
//! custom title bar. The shell runs them after the call that queued them.

/// One thing the app asks of its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Start moving the window with the pointer (call on a press in the bar).
    Drag,
    Minimize,
    /// Maximize, or restore when already maximized.
    ToggleMaximize,
    /// Close the window; the loop ends when the last one closes.
    Close,
}

/// The commands queued since the shell last ran them, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commands(Vec<Command>);

impl Commands {
    pub fn drag(&mut self) {
        self.0.push(Command::Drag);
    }

    pub fn minimize(&mut self) {
        self.0.push(Command::Minimize);
    }

    pub fn toggle_maximize(&mut self) {
        self.0.push(Command::ToggleMaximize);
    }

    pub fn close(&mut self) {
        self.0.push(Command::Close);
    }

    /// Take the queued commands, leaving the queue empty.
    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.0)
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
}
