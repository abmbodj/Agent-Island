//! Cues for a new request and a finished session, from the system's own sound scheme so they follow the
//! user's Sounds settings. Each can be turned off, under the macOS app's setting names.
use super::util::wide;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

pub enum Cue {
    Attention,
    Done,
}

pub fn play(cue: Cue) {
    let (setting, alias) = match cue {
        Cue::Attention => ("chimeNeedsInput", "Notification.Default"),
        Cue::Done => ("chimeFinished", "SystemAsterisk"),
    };
    if !super::settings::flag(setting, true) {
        return;
    }
    unsafe { PlaySoundW(wide(alias).as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
}
