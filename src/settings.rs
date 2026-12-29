//! Preferenze dell'utente, salvate in un piccolo file di testo.

use crate::gfx::{Color, Palette};
use crate::timer;
use std::path::PathBuf;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR, w};

pub const BUDS: usize = 0;
pub const MUSIC: usize = 1;
pub const FILES: usize = 2;
pub const CLIP: usize = 3;
pub const VIDEO: usize = 4;
pub const TIMER: usize = 5;

pub const ACCENTS: [u32; 5] = [0xD71921, 0xFF6A13, 0xF2C200, 0x2FB56A, 0x3D7BFF];

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    /// Italiano o inglese; manca finché non si sceglie, al primo avvio.
    pub lang: Option<usize>,
    /// Nero, grafite, chiaro, come Windows.
    pub theme: usize,
    pub accent: usize,
    /// Piccolo, medio, grande.
    pub size: usize,
    /// Sinistra, centro, destra.
    pub pos: usize,
    /// Apertura: con un clic o al passaggio del mouse.
    pub hover: usize,
    pub on: [bool; 6],
    /// Ultima posizione del video: x, y, larghezza in pixel.
    pub video: Option<[i32; 3]>,
    /// Ricevere dal telefono; chiedere conferma; proporre i video ricevuti.
    pub phone: [bool; 3],
    /// Chi può trovare il PC: sempre, 10 minuti, mai.
    pub seen: usize,
    /// Dove salvare i file ricevuti; se manca, Download.
    pub folder: Option<PathBuf>,
    /// Ultima durata scelta per il timer, in secondi.
    pub timer: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: None,
            theme: 0,
            accent: 0,
            size: 1,
            pos: 1,
            hover: 0,
            on: [true; 6],
            video: None,
            phone: [true; 3],
            seen: 0,
            folder: None,
            timer: 25 * 60,
        }
    }
}

/// Cartella dei dati del programma.
pub fn dir() -> PathBuf {
    std::env::var_os("NOTCH_DATI").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("Notch")
    })
}

/// Scrive un file intero o niente: un'interruzione non lascia mai dati a metà.
pub fn store(name: &str, text: &str) {
    let d = dir();
    let tmp = d.join(format!("{name}.tmp"));
    let _ = std::fs::create_dir_all(&d);
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, d.join(name));
    }
}

pub fn read(name: &str) -> String {
    std::fs::read_to_string(dir().join(name)).unwrap_or_default()
}

impl Settings {
    pub fn load() -> Self {
        Self::parse(&read("impostazioni.txt"))
    }

    pub fn save(&self) {
        store("impostazioni.txt", &self.print());
    }

    fn print(&self) -> String {
        let bits = |v: &[bool]| v.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>();
        let (on, phone) = (bits(&self.on), bits(&self.phone));
        let folder = self.folder.as_ref().map_or(String::new(), |f| format!("cartella={}\n", f.display()));
        let lang = self.lang.map_or(String::new(), |l| format!("lingua={l}\n"));
        let video = self.video.map_or(String::new(), |v| format!("video={},{},{}\n", v[0], v[1], v[2]));
        format!(
            "tema={}\naccento={}\ndimensione={}\nposizione={}\napertura={}\nfunzioni={on}\ntelefono={phone}\nvisibile={}\ntimer={}\n{lang}{folder}{video}",
            self.theme, self.accent, self.size, self.pos, self.hover, self.seen, self.timer
        )
    }

    /// Le righe sconosciute o sbagliate si ignorano: resta il valore predefinito.
    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            let pick = |slot: &mut usize, n: usize| {
                if let Some(x) = v.parse().ok().filter(|x| *x < n) {
                    *slot = x;
                }
            };
            match k.trim() {
                "lingua" => s.lang = v.parse().ok().filter(|x| *x < 2),
                "tema" => pick(&mut s.theme, 4),
                "accento" => pick(&mut s.accent, ACCENTS.len()),
                "dimensione" => pick(&mut s.size, 3),
                "posizione" => pick(&mut s.pos, 3),
                "apertura" => pick(&mut s.hover, 2),
                "visibile" => pick(&mut s.seen, 3),
                "funzioni" => s.on.iter_mut().zip(v.chars()).for_each(|(slot, c)| *slot = c != '0'),
                "telefono" => s.phone.iter_mut().zip(v.chars()).for_each(|(slot, c)| *slot = c != '0'),
                "cartella" => s.folder = Some(PathBuf::from(v)).filter(|p| p.is_absolute()),
                "timer" => s.timer = v.parse().ok().filter(|x| (timer::MIN..=timer::MAX).contains(x)).unwrap_or(s.timer),
                "video" => {
                    let n: Vec<i32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    s.video = n.try_into().ok();
                }
                _ => {}
            }
        }
        s
    }

    pub fn scale(&self) -> f32 {
        [0.88, 1.0, 1.15][self.size]
    }

    pub fn palette(&self) -> Palette {
        let theme = if self.theme == 3 { if windows_light() { 2 } else { 0 } } else { self.theme };
        let c = Color::hex;
        let (bg, surface, raised, dim, muted, fg) = match theme {
            1 => (c(0x1E1F22), c(0x2E3035), c(0x3B3E45), c(0x4A4D55), c(0xA3A7B0), c(0xFFFFFF)),
            2 => (c(0xF4F4F5), c(0xE0E0E4), c(0xD3D3D8), c(0xC2C2C8), c(0x62626A), c(0x0A0A0A)),
            _ => (c(0x000000), c(0x1A1A1A), c(0x2B2B2B), c(0x3D3D3D), c(0x999999), c(0xFFFFFF)),
        };
        Palette { bg, surface, raised, dim, muted, fg, accent: c(ACCENTS[self.accent]) }
    }
}

fn windows_light() -> bool {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut n),
        ) == ERROR_SUCCESS
            && v != 0
    }
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Notch"), RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Notch"));
        } else if let Ok(exe) = std::env::current_exe() {
            let v = HSTRING::from(format!("\"{}\"", exe.display()));
            let bytes = (v.len() as u32 + 1) * 2;
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Notch"), REG_SZ.0, Some(v.as_ptr().cast()), bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_rilegge_come_salvato() {
        let s = Settings {
            lang: Some(1),
            theme: 2,
            accent: 4,
            size: 0,
            pos: 2,
            hover: 1,
            on: [true, false, true, true, false, true],
            video: Some([-20, 40, 480]),
            phone: [true, false, true],
            seen: 2,
            folder: Some("C:\\Foto = mie".into()),
            timer: 95,
        };
        assert_eq!(Settings::parse(&s.print()), s);
    }

    #[test]
    fn un_file_rovinato_non_blocca() {
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("lingua=2\ntema=9\naccento=x\nposizione=-1\nboh\nvideo=1,2\ntimer=4\n"), Settings::default());
    }
}
