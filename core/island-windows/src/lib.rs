//! Agent Island's Windows shell. What it shows and what a click does are decided in plain Rust, so they
//! are tested on every system; `win` draws them with Win32.
pub mod ask;
pub mod editor;
pub mod entries;
pub mod image;
pub mod lines;
pub mod model;
pub mod respond;
pub mod rtf;
pub mod turn;
#[cfg(windows)]
pub mod win;
