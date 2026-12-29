//! Ripiano dei file e trascinamento da e verso le altre finestre.
//!
//! I file non vengono mai copiati né spostati: il ripiano ricorda solo dove sono.

use crate::{app::DropKind, settings, with};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Ref, Result, implement, w};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Archive,
    Document,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub kind: Kind,
}

impl Item {
    pub fn new(path: PathBuf) -> Option<Self> {
        let meta = std::fs::metadata(&path).ok()?;
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let kind = if meta.is_dir() { Kind::Folder } else { kind(&path) };
        Some(Self { size: if meta.is_dir() { 0 } else { meta.len() }, path, name, kind })
    }
}

fn kind(p: &Path) -> Kind {
    let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "bmp" | "svg" | "tif" | "tiff" | "avif" | "raw" => Kind::Image,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" => Kind::Video,
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "opus" | "aac" | "wma" => Kind::Audio,
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "iso" => Kind::Archive,
        _ => Kind::Document,
    }
}

pub fn human(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} kB", bytes / 1_000),
        1_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9).replace('.', crate::lang::tr([",", "."])),
    }
}

pub fn load() -> Vec<Item> {
    settings::read("file.txt").lines().filter_map(|l| Item::new(l.into())).collect()
}

pub fn save(items: &[Item]) {
    let text: Vec<_> = items.iter().map(|i| i.path.to_string_lossy()).collect();
    settings::store("file.txt", &text.join("\n"));
}

/// Aggiunge in testa ciò che non c'è già.
pub fn add(items: &mut Vec<Item>, paths: Vec<PathBuf>) {
    for p in paths.into_iter().rev() {
        if let Some(i) = Item::new(p) {
            items.retain(|x| x.path != i.path);
            items.insert(0, i);
        }
    }
}

// ---- Verso il notch ----

thread_local! {
    /// Un file del ripiano è in viaggio: il notch non deve offrirsi di riprenderlo.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

pub enum Payload {
    Files(Vec<PathBuf>),
    Text(String),
}

fn get(data: &IDataObject, format: u16) -> Result<STGMEDIUM> {
    let f = FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    unsafe { data.GetData(&f) }
}

/// Testo UTF-16 dentro un blocco di memoria, fermo al primo zero.
pub unsafe fn wide(h: HGLOBAL) -> Option<String> {
    unsafe {
        let p = GlobalLock(h) as *const u16;
        if p.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(p, GlobalSize(h) / 2);
        let n = all.iter().position(|c| *c == 0).unwrap_or(all.len());
        let s = String::from_utf16_lossy(&all[..n]);
        let _ = GlobalUnlock(h);
        Some(s)
    }
}

pub unsafe fn paths(drop: HDROP) -> Vec<PathBuf> {
    unsafe {
        let n = DragQueryFileW(drop, u32::MAX, None);
        (0..n)
            .map(|i| {
                let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let len = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                PathBuf::from(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&buf[..len]))
            })
            .collect()
    }
}

fn payload(data: &IDataObject) -> Option<Payload> {
    unsafe {
        if let Ok(mut m) = get(data, CF_HDROP.0) {
            let list = paths(HDROP(m.u.hGlobal.0));
            ReleaseStgMedium(&mut m);
            if !list.is_empty() {
                return Some(Payload::Files(list));
            }
        }
        let url = RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16;
        for f in [url, CF_UNICODETEXT.0] {
            if let Ok(mut m) = get(data, f) {
                let text = wide(m.u.hGlobal);
                ReleaseStgMedium(&mut m);
                if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
                    return Some(Payload::Text(t));
                }
            }
        }
        None
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    known: Cell<bool>,
}

impl Target {
    /// Accetta solo una copia o un collegamento: mai "sposta", o l'originale verrebbe cancellato.
    fn answer(&self, pt: &POINTL, effect: *mut DROPEFFECT) {
        let mut p = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
            let over = self.known.get()
                && with(|s| {
                    let k = s.scale();
                    s.app.drag_over(p.x as f32 / k, p.y as f32 / k)
                }) == Some(true);
            *effect = match *effect {
                e if over && e.contains(DROPEFFECT_COPY) => DROPEFFECT_COPY,
                e if over && e.contains(DROPEFFECT_LINK) => DROPEFFECT_LINK,
                _ => DROPEFFECT_NONE,
            };
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let kind = data.as_ref().filter(|_| !OURS.get()).and_then(payload).map(|p| match p {
            Payload::Files(_) => DropKind::Files,
            Payload::Text(t) if crate::link::video(&t).is_some() => DropKind::Video,
            Payload::Text(_) => DropKind::Text,
        });
        self.known.set(kind.is_some_and(|k| with(|s| s.app.drag_enter(k, Instant::now())) == Some(true)));
        self.answer(pt, effect);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.answer(pt, effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        with(|s| s.app.drag_leave(Instant::now()));
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.answer(pt, effect);
        let zone = with(|s| s.app.drag_end(Instant::now())).flatten();
        if let (Some(z), Some(p)) = (zone, data.as_ref().and_then(payload)) {
            crate::dropped(self.hwnd, z, p);
        }
        Ok(())
    }
}

pub fn accept(hwnd: HWND) -> Result<()> {
    let t: IDropTarget = Target { hwnd, known: Cell::new(false) }.into();
    unsafe { RegisterDragDrop(hwnd, &t) }
}

// ---- Dal notch ----

/// Trascina un file fuori dal ripiano. Ritorna quando l'utente lo lascia.
pub fn drag_out(hwnd: HWND, path: &Path) -> Result<()> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        OURS.set(true);
        let done = SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK);
        OURS.set(false);
        done.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misure_leggibili() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(1_500), "1 kB");
        assert_eq!(human(86_000_000), "86 MB");
        assert_eq!(human(1_250_000_000), "1,2 GB");
    }

    #[test]
    fn niente_doppioni_e_niente_fantasmi() {
        let here = std::env::current_dir().unwrap();
        let (a, b) = (here.join("Cargo.toml"), here.join("Cargo.lock"));
        let mut v = Vec::new();
        add(&mut v, vec![a.clone(), b.clone(), here.join("non-esiste.txt")]);
        add(&mut v, vec![b.clone()]);
        assert_eq!(v.iter().map(|i| i.path.clone()).collect::<Vec<_>>(), [b, a]);
        assert_eq!(Item::new(here.join("src")).unwrap().kind, Kind::Folder);
    }
}
