//! Event-driven process exit monitoring with kqueue.
use std::io;

pub(crate) struct Watcher(i32);

impl Watcher {
    pub(crate) fn new() -> io::Result<Self> {
        let fd = unsafe { libc::kqueue() };
        if fd < 0 { return Err(io::Error::last_os_error()); }
        let watcher = Self(fd);
        watcher.user(libc::EV_ADD | libc::EV_CLEAR, 0)?;
        Ok(watcher)
    }

    fn user(&self, flags: u16, fflags: u32) -> io::Result<()> {
        let event = libc::kevent { ident: 0, filter: libc::EVFILT_USER, flags, fflags, data: 0, udata: std::ptr::null_mut() };
        if unsafe { libc::kevent(self.0, &event, 1, std::ptr::null_mut(), 0, std::ptr::null()) } == 0 {
            Ok(())
        } else { Err(io::Error::last_os_error()) }
    }

    pub(crate) fn watch(&self, pid: i32) -> bool {
        let event = libc::kevent { ident: pid as usize, filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT, fflags: libc::NOTE_EXIT, data: 0, udata: std::ptr::null_mut() };
        (unsafe { libc::kevent(self.0, &event, 1, std::ptr::null_mut(), 0, std::ptr::null()) }) == 0
            || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }

    pub(crate) fn wait(&self) -> io::Result<Option<i32>> {
        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        let count = unsafe { libc::kevent(self.0, std::ptr::null(), 0, &mut event, 1, std::ptr::null()) };
        if count < 0 { return Err(io::Error::last_os_error()); }
        Ok((count == 1 && event.filter == libc::EVFILT_PROC).then_some(event.ident as i32))
    }

    pub(crate) fn shutdown(&self) { let _ = self.user(0, libc::NOTE_TRIGGER); }
}

impl Drop for Watcher {
    fn drop(&mut self) { unsafe { libc::close(self.0); } }
}
