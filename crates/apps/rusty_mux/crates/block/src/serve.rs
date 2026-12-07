//! The plugin side: implement [`Plugin`] and call [`run`] from `main`.

use std::io::{self, Read, Write};

use crate::frame::{Describe, Error, Frame, VERSION, read_frame, write_frame};

/// Where a plugin draws and raises events.
pub struct Out<'a>(&'a mut dyn Write);

impl Out<'_> {
    /// Sends VT bytes for the block's screen.
    pub fn draw(&mut self, bytes: &[u8]) -> Result<(), Error> {
        write_frame(&mut self.0, &Frame::Draw(bytes.to_vec()))
    }

    /// Raises one of the events the plugin described.
    pub fn event(&mut self, name: &str, value: &str) -> Result<(), Error> {
        let frame = Frame::Event {
            name: name.into(),
            value: value.into(),
        };
        write_frame(&mut self.0, &frame)
    }
}

/// A block type. Only [`describe`](Plugin::describe) and
/// [`call`](Plugin::call) are required.
pub trait Plugin {
    /// The block type: its name, methods and events.
    fn describe(&self) -> Describe;

    /// The plugin's own version, shown by `plugin list`.
    fn version(&self) -> String {
        String::from("0")
    }

    /// The block exists: its size, and whether a client owns it.
    fn start(
        &mut self,
        _out: &mut Out<'_>,
        _cols: u16,
        _rows: u16,
        _owner: bool,
    ) -> Result<(), Error> {
        Ok(())
    }

    /// A call of a described method. `Err` is the reason a caller sees.
    fn call(
        &mut self,
        out: &mut Out<'_>,
        method: &str,
        args: &[(String, String)],
    ) -> Result<String, String>;

    /// Typing from the block's lease holder.
    fn input(&mut self, _out: &mut Out<'_>, _bytes: &[u8]) -> Result<(), Error> {
        Ok(())
    }

    /// The block's size changed.
    fn resize(&mut self, _out: &mut Out<'_>, _cols: u16, _rows: u16) -> Result<(), Error> {
        Ok(())
    }
}

/// Runs `plugin` on `input` and `output` until the host closes the block or
/// the stream ends.
pub fn serve(
    plugin: &mut impl Plugin,
    input: &mut impl Read,
    output: &mut impl Write,
) -> Result<(), Error> {
    announce(plugin, output)?;
    let mut out = Out(output);
    while let Some(frame) = read_frame(input)? {
        match frame {
            Frame::Welcome { cols, rows, owner } => plugin.start(&mut out, cols, rows, owner)?,
            Frame::Input(bytes) => plugin.input(&mut out, &bytes)?,
            Frame::Resize { cols, rows } => plugin.resize(&mut out, cols, rows)?,
            Frame::Call { call, method, args } => {
                let result = plugin.call(&mut out, &method, &args);
                write_frame(out.0, &Frame::Reply { call, result })?;
            }
            Frame::Close => {
                write_frame(out.0, &Frame::Exit(0))?;
                return Ok(());
            }
            // Frames a plugin never receives, and ones from a newer host.
            _ => {}
        }
    }
    Ok(())
}

fn announce(plugin: &impl Plugin, output: &mut impl Write) -> Result<(), Error> {
    let describe = plugin.describe();
    let hello = Frame::Hello {
        sdk: VERSION,
        name: describe.ty.clone(),
        version: plugin.version(),
    };
    write_frame(output, &hello)?;
    write_frame(output, &Frame::Describe(describe))
}

/// A plugin's `main`: with `--describe` it announces its type and exits;
/// otherwise it serves on stdin and stdout.
pub fn run(plugin: &mut impl Plugin) -> Result<(), Error> {
    let mut stdout = io::stdout().lock();
    if std::env::args().any(|a| a == "--describe") {
        return announce(plugin, &mut stdout);
    }
    serve(plugin, &mut io::stdin().lock(), &mut stdout)
}
