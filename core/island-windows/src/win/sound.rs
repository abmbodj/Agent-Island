//! Cues for a new request and a finished session, from the system's own sound scheme so they follow the
//! user's Sounds settings. Off when the "sounds" setting is false.
use super::util::wide;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

pub enum Cue {
    Attention,
    Done,
}

pub fn play(cue: Cue) {
    if !super::settings::flag("sounds", true) {
        return;
    }
    let alias = match cue {
        Cue::Attention => "Notification.Default",
        Cue::Done => "SystemAsterisk",
    };
    unsafe { PlaySoundW(wide(alias).as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
}
