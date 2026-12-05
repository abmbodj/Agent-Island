//! The local stream socket the hook and the core talk over. macOS uses `std`'s Unix sockets; Windows uses
//! AF_UNIX sockets through Winsock (Windows 10 1803+), so both sides keep one byte-stream model everywhere.
#[cfg(unix)]
pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Listener, Stream};
