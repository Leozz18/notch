//! Icona vicino all'orologio: dice che Notch è aperto e porta alle impostazioni.

use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Messaggio con cui l'icona racconta i clic.
pub const WM_TRAY: u32 = WM_APP + 4;
const ID: u32 = 1;
/// Invio o spazio sull'icona; `windows` non ha questa costante.
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

pub enum Click {
    Open,
    Menu,
}

/// Messaggio che Windows manda quando la barra riparte: l'icona va rimessa.
pub fn restarted() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ID, ..Default::default() }
}

pub fn add(hwnd: HWND) {
    unsafe {
        let mut d = data(hwnd);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        for (to, from) in d.szTip.iter_mut().zip("Notch".encode_utf16()) {
            *to = from;
        }
        // L'icona del programma, nella misura giusta per lo schermo.
        let side = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        let me = GetModuleHandleW(None).ok().map(|m| m.into());
        let Ok(icon) = LoadImageW(me, PCWSTR(1 as _), IMAGE_ICON, side, side, LR_DEFAULTCOLOR) else { return };
        d.hIcon = HICON(icon.0);
        if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        // Windows ne tiene una copia sua.
        let _ = DestroyIcon(d.hIcon);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

/// Cosa chiede un clic sull'icona, da mouse o da tastiera.
pub fn click(l: LPARAM) -> Option<Click> {
    match l.0 as u32 & 0xFFFF {
        NIN_SELECT | NIN_KEYSELECT => Some(Click::Open),
        WM_CONTEXTMENU => Some(Click::Menu),
        _ => None,
    }
}
