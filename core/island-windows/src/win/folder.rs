//! The folder a new chat runs in, from the shell's folder picker.
use super::util::{from_wide, wide};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW, SHGetPathFromIDListW};

pub fn pick(owner: HWND) -> Option<String> {
    let title = wide("Choose the folder the chat works in");
    let info = BROWSEINFOW {
        hwndOwner: owner,
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..unsafe { std::mem::zeroed() }
    };
    let list = unsafe { SHBrowseForFolderW(&info) };
    if list.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let ok = unsafe { SHGetPathFromIDListW(list, buf.as_mut_ptr()) } != 0;
    unsafe { CoTaskMemFree(list as *const _) };
    ok.then(|| from_wide(&buf)).filter(|s| !s.is_empty())
}
