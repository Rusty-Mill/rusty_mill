//! The Mill Board tab's host (card #1706). The pure tab (the read and write enums, parsers,
//! controller and painter) lives in `rusty_board_ui`; this module keeps what
//! touches the window and the board client.

pub use host::BoardHost;
pub(crate) use rusty_board_ui::{Read, Write};

mod host;
mod raster;

#[cfg(test)]
mod tests {
    /// The host runs ops by name from the closed enums; it never spells one.
    #[test]
    fn the_host_names_no_board_op() {
        let src = include_str!("host.rs");
        let code = src.split("#[cfg(test)]").next().unwrap_or(src);
        for op in ["\"card_", "\"board_", "\"inbox_", "\"approval_"] {
            assert!(!code.contains(op), "host.rs names an op ({op})");
        }
    }
}
