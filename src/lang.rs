//! Le due lingue dell'interfaccia. Ogni scritta sta accanto alla sua traduzione.

use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// La stessa scritta in italiano e in inglese.
pub type Text = [&'static str; 2];

/// Nomi delle lingue, sempre scritti nella propria.
pub const NAMES: [&str; 2] = ["Italiano", "English"];

static NOW: AtomicUsize = AtomicUsize::new(0);

pub fn tr(t: Text) -> &'static str {
    t[now()]
}

pub fn now() -> usize {
    NOW.load(Ordering::Relaxed)
}

/// Finché non c'è una scelta vale la lingua di Windows.
pub fn set(chosen: Option<usize>) {
    NOW.store(chosen.unwrap_or_else(system).min(1), Ordering::Relaxed);
}

pub fn system() -> usize {
    const ITALIAN: u16 = 0x10;
    let id = unsafe { GetUserDefaultUILanguage() };
    (id & 0x3FF != ITALIAN) as usize
}
