//! Event-driven process exit monitoring using Windows registered waits.
use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{mpsc, Mutex};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn RegisterWaitForSingleObject(wait: *mut *mut c_void, object: *mut c_void,
        callback: unsafe extern "system" fn(*mut c_void, u8), context: *mut c_void,
        timeout: u32, flags: u32) -> i32;
    fn UnregisterWaitEx(wait: *mut c_void, completion: *mut c_void) -> i32;
}

struct Context { sender: mpsc::Sender<Option<i32>>, pid: i32 }

unsafe extern "system" fn exited(context: *mut c_void, _timed_out: u8) {
    let context = unsafe { &*(context as *const Context) };
    let _ = context.sender.send(Some(context.pid));
}

struct Registration {
    wait: usize,
    context: usize,
    process: Option<OwnedHandle>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        // Wait for an in-flight callback before freeing its context and process handle.
        if unsafe { UnregisterWaitEx(self.wait as *mut c_void, !0usize as *mut c_void) } != 0 {
            drop(unsafe { Box::from_raw(self.context as *mut Context) });
        } else if let Some(process) = self.process.take() {
            // If Windows cannot confirm cancellation, retain both objects to avoid a use-after-free.
            std::mem::forget(process);
        }
    }
}

pub(crate) struct Watcher {
    sender: mpsc::Sender<Option<i32>>,
    receiver: Mutex<mpsc::Receiver<Option<i32>>>,
    registrations: Mutex<HashMap<i32, Registration>>,
}

impl Watcher {
    pub(crate) fn new() -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        Ok(Self { sender, receiver: Mutex::new(receiver), registrations: Mutex::new(HashMap::new()) })
    }

    /// False only when Windows reports that the process has already exited.
    pub(crate) fn watch(&self, pid: i32) -> bool {
        if pid <= 0 { return true; }
        let raw = unsafe { OpenProcess(0x0010_0000, 0, pid as u32) }; // SYNCHRONIZE
        if raw.is_null() { return io::Error::last_os_error().raw_os_error() != Some(87); } // ERROR_INVALID_PARAMETER
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut registrations = self.registrations.lock().unwrap_or_else(|e| e.into_inner());
        if registrations.contains_key(&pid) { return true; }
        let context = Box::into_raw(Box::new(Context { sender: self.sender.clone(), pid }));
        let mut wait = std::ptr::null_mut();
        let ok = unsafe { RegisterWaitForSingleObject(&mut wait, process.as_raw_handle(), exited,
            context.cast(), u32::MAX, 0x8) }; // INFINITE, WT_EXECUTEONLYONCE
        if ok == 0 {
            drop(unsafe { Box::from_raw(context) });
            return true; // An unwatchable process is not assumed dead.
        }
        registrations.insert(pid, Registration { wait: wait as usize, context: context as usize, process: Some(process) });
        true
    }

    pub(crate) fn wait(&self) -> io::Result<Option<i32>> {
        let event = self.receiver.lock().unwrap_or_else(|e| e.into_inner()).recv()
            .map_err(|_| io::Error::other("process watcher stopped"))?;
        if let Some(pid) = event {
            self.registrations.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid);
        }
        Ok(event)
    }

    pub(crate) fn shutdown(&self) { let _ = self.sender.send(None); }
}
