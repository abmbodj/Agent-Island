//! Windows AF_UNIX sockets behind the same local-stream interface as Unix.
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::windows::io::{AsRawSocket, FromRawSocket, OwnedSocket};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

type Socket = usize;
const INVALID_SOCKET: Socket = !0;

#[repr(C)]
struct Address {
    family: u16,
    path: [u8; 108],
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut c_void) -> i32;
    fn WSAGetLastError() -> i32;
    fn WSASocketW(af: i32, kind: i32, protocol: i32, info: *const c_void, group: u32, flags: u32) -> Socket;
    fn connect(socket: Socket, address: *const Address, len: i32) -> i32;
    fn bind(socket: Socket, address: *const Address, len: i32) -> i32;
    fn listen(socket: Socket, backlog: i32) -> i32;
    fn accept(socket: Socket, address: *mut c_void, len: *mut i32) -> Socket;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
}

fn error() -> io::Error { io::Error::from_raw_os_error(unsafe { WSAGetLastError() }) }

fn new_socket() -> io::Result<OwnedSocket> {
    static START: OnceLock<i32> = OnceLock::new();
    let status = *START.get_or_init(|| {
        // WSADATA fits in this aligned buffer on supported Windows architectures.
        let mut data = [0u64; 64];
        unsafe { WSAStartup(0x0202, data.as_mut_ptr().cast()) }
    });
    if status != 0 { return Err(io::Error::from_raw_os_error(status)); }
    // WSA_FLAG_NO_HANDLE_INHERIT prevents subprocesses retaining hook sockets.
    let raw = unsafe { WSASocketW(1, 1, 0, std::ptr::null(), 0, 0x81) }; // AF_UNIX, SOCK_STREAM, OVERLAPPED | NO_HANDLE_INHERIT
    if raw == INVALID_SOCKET { return Err(error()); }
    Ok(unsafe { OwnedSocket::from_raw_socket(raw as _) })
}

fn address(path: &Path) -> io::Result<Address> {
    let value = path.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "socket path is not Unicode"))?.as_bytes();
    if value.contains(&0) || value.len() >= 108 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "socket path is invalid or too long"));
    }
    let mut address = Address { family: 1, path: [0; 108] };
    address.path[..value.len()].copy_from_slice(value);
    Ok(address)
}

pub struct Stream(Arc<TcpStream>);

impl Stream {
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        let address = address(path.as_ref())?;
        let socket = new_socket()?;
        if unsafe { connect(socket.as_raw_socket() as _, &address, std::mem::size_of::<Address>() as i32) } != 0 {
            return Err(error());
        }
        Ok(Self(Arc::new(TcpStream::from(socket))))
    }

    pub fn try_clone(&self) -> io::Result<Self> { Ok(Self(Arc::clone(&self.0))) }
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> { self.0.set_read_timeout(timeout) }
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> { self.0.set_write_timeout(timeout) }
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> { self.0.shutdown(how) }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { (&*self.0).read(buf) }
}
impl Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { (&*self.0).write(buf) }
    fn flush(&mut self) -> io::Result<()> { (&*self.0).flush() }
}
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { (&*self).read(buf) }
}
impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { (&*self).write(buf) }
    fn flush(&mut self) -> io::Result<()> { (&*self).flush() }
}

pub struct Listener(OwnedSocket);

impl Listener {
    pub fn bind(path: impl AsRef<Path>) -> io::Result<Self> {
        let address = address(path.as_ref())?;
        let socket = new_socket()?;
        let raw = socket.as_raw_socket() as _;
        if unsafe { bind(raw, &address, std::mem::size_of::<Address>() as i32) } != 0 { return Err(error()); }
        if unsafe { listen(raw, 128) } != 0 { return Err(error()); }
        Ok(Self(socket))
    }

    pub fn incoming(&self) -> Incoming<'_> { Incoming(self) }
}

pub struct Incoming<'a>(&'a Listener);

impl Iterator for Incoming<'_> {
    type Item = io::Result<Stream>;
    fn next(&mut self) -> Option<Self::Item> {
        let raw = unsafe { accept(self.0.0.as_raw_socket() as _, std::ptr::null_mut(), std::ptr::null_mut()) };
        Some(if raw == INVALID_SOCKET { Err(error()) } else {
            let socket = unsafe { TcpStream::from_raw_socket(raw as _) };
            // Some Winsock providers can return inheritable accepted handles.
            if unsafe { SetHandleInformation(raw as *mut c_void, 1, 0) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(Stream(Arc::new(socket)))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetHandleInformation(handle: *mut c_void, flags: *mut u32) -> i32;
    }

    fn assert_not_inheritable(socket: Socket) {
        let mut flags = 0;
        assert_ne!(unsafe { GetHandleInformation(socket as *mut c_void, &mut flags) }, 0);
        assert_eq!(flags & 1, 0, "socket handle must not be inherited");
    }

    #[test]
    fn local_socket_handles_are_not_inheritable() {
        let path = std::env::temp_dir().join(format!("island-inherit-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = Listener::bind(&path).unwrap();
        assert_not_inheritable(listener.0.as_raw_socket() as _);
        let server = std::thread::spawn(move || {
            let stream = listener.incoming().next().unwrap().unwrap();
            assert_not_inheritable(stream.0.as_raw_socket() as _);
            assert_not_inheritable(stream.try_clone().unwrap().0.as_raw_socket() as _);
        });
        let client = Stream::connect(&path).unwrap();
        assert_not_inheritable(client.0.as_raw_socket() as _);
        assert_not_inheritable(client.try_clone().unwrap().0.as_raw_socket() as _);
        server.join().unwrap();
        let _ = std::fs::remove_file(path);
    }
}
