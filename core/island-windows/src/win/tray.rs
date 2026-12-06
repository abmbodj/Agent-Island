//! The tray icon stands in for the notch: one mark whose color says the strongest state (amber needs you,
//! green done, white working), with the island's summary as its tooltip. Drawn per DPI with real alpha.
use super::util::wide;
use crate::model::Light;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, ReleaseDC};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const ID: u32 = 1;
pub const CALLBACK: u32 = WM_APP + 1;

/// Premultiplied BGRA pixels for the mark at `size` px: a ring when off, a filled dot otherwise.
pub fn pixels(light: Light, size: usize) -> Vec<u8> {
    let (r, g, b) = match light {
        Light::Off | Light::Quiet => (150, 147, 141),
        Light::Working => (237, 235, 229),
        Light::Done => (94, 220, 129),
        Light::NeedsYou => (255, 179, 48),
    };
    let center = size as f32 / 2.0;
    let outer = size as f32 * 0.36;
    let inner = if light == Light::Off { outer - (size as f32 * 0.12).max(1.5) } else { 0.0 };
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            // 4x4 supersampling for a smooth edge.
            let mut hits = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let dx = x as f32 + (sx as f32 + 0.5) / 4.0 - center;
                    let dy = y as f32 + (sy as f32 + 0.5) / 4.0 - center;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d <= outer && d >= inner {
                        hits += 1;
                    }
                }
            }
            let a = hits as u32 * 255 / 16;
            let i = (y * size + x) * 4;
            out[i] = (b * a / 255) as u8;
            out[i + 1] = (g * a / 255) as u8;
            out[i + 2] = (r * a / 255) as u8;
            out[i + 3] = a as u8;
        }
    }
    out
}

pub fn icon(light: Light) -> HICON {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as usize;
    let px = pixels(light, size);
    unsafe {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let dc = GetDC(std::ptr::null_mut());
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        ReleaseDC(std::ptr::null_mut(), dc);
        if color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast::<u8>(), px.len());
        // The mask is unused with 32-bit alpha but must be defined: all zero, rows padded to 16 bits.
        let zeros = vec![0u8; size.div_ceil(16) * 2 * size];
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, zeros.as_ptr().cast());
        let ii = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = ID;
    d
}

fn set_tip(d: &mut NOTIFYICONDATAW, tip: &str) {
    let w: Vec<u16> = tip.encode_utf16().take(d.szTip.len() - 1).collect();
    d.szTip[..w.len()].copy_from_slice(&w);
    d.szTip[w.len()] = 0;
}

/// Add the icon (again, after Explorer restarts). Version 4 gives the anchor point with each message.
pub fn add(hwnd: HWND, icon: HICON, tip: &str) {
    let mut d = data(hwnd);
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.uCallbackMessage = CALLBACK;
    d.hIcon = icon;
    set_tip(&mut d, tip);
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &d);
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &d);
    }
}

pub fn update(hwnd: HWND, icon: HICON, tip: &str) {
    let mut d = data(hwnd);
    d.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.hIcon = icon;
    set_tip(&mut d, tip);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

pub fn remove(hwnd: HWND) {
    let d = data(hwnd);
    unsafe { Shell_NotifyIconW(NIM_DELETE, &d) };
}

/// The icon's screen rectangle, for placing the panel beside it.
pub fn rect(hwnd: HWND) -> Option<windows_sys::Win32::Foundation::RECT> {
    let id = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: ID, guidItem: unsafe { std::mem::zeroed() } };
    let mut r = unsafe { std::mem::zeroed() };
    (unsafe { Shell_NotifyIconGetRect(&id, &mut r) } == 0).then_some(r)
}

/// A context menu item: id, label, checked. An id of 0 is a separator.
pub type Item<'a> = (u32, &'a str, bool);

/// Show a popup menu at the cursor and return the chosen id (0 for none).
pub fn menu(hwnd: HWND, items: &[Item]) -> u32 {
    unsafe {
        let m = CreatePopupMenu();
        for (id, label, checked) in items {
            if *id == 0 {
                AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            } else {
                let w = wide(label);
                AppendMenuW(m, MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED }, *id as usize, w.as_ptr());
            }
        }
        let mut pt = std::mem::zeroed();
        GetCursorPos(&mut pt);
        // Required so the menu closes when you click elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON) as u32, pt.x, pt.y, hwnd, std::ptr::null());
        DestroyMenu(m);
        // Lets the next click on the icon open the menu again (KB135788).
        PostMessageW(hwnd, WM_NULL, 0, 0);
        chosen as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_a_dot_or_a_ring() {
        let dot = pixels(Light::NeedsYou, 16);
        let ring = pixels(Light::Off, 16);
        let center = (8 * 16 + 8) * 4 + 3;
        assert_eq!(dot[center], 255);
        assert_eq!(ring[center], 0);
        assert_eq!(dot[3], 0, "corners stay transparent");
    }
}
