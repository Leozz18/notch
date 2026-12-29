//! Cronologia degli appunti. Resta in memoria: su disco vanno solo i testi fissati.
//!
//! Windows avvisa quando qualcosa viene copiato; la lettura avviene su un altro
//! thread, così un programma lento a rispondere non blocca il notch.

use crate::lang::tr;
use crate::{Event, Ui, files, link, settings};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_BITFIELDS};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{DROPFILES, HDROP, SHCreateMemStream};
use windows::core::{Result, w};

pub const LIMIT: usize = 30;
const IMAGES: usize = 24 << 20;
const TEXT: usize = 1 << 20;

#[derive(Clone, PartialEq)]
pub enum Data {
    Text(String),
    Image { png: Arc<Vec<u8>>, w: u32, h: u32 },
    Files(Vec<PathBuf>),
}

/// Giorno progressivo, ore e minuti locali.
pub type Stamp = (i64, u16, u16);

pub struct Clip {
    pub data: Data,
    pub label: String,
    pub at: Stamp,
    pub pinned: bool,
}

pub fn now() -> Stamp {
    let t = unsafe { GetLocalTime() };
    (days(t.wYear as i64, t.wMonth as i64, t.wDay as i64), t.wHour, t.wMinute)
}

/// Giorni dal 1970 (calendario gregoriano).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn ago(at: Stamp, now: Stamp) -> String {
    match now.0 - at.0 {
        0 if at == now => tr(["ora", "now"]).into(),
        0 => format!("{:02}:{:02}", at.1, at.2),
        1 => tr(["ieri", "yesterday"]).into(),
        n => format!("{n} {}", tr(["giorni", "days"])),
    }
}

fn label(data: &Data) -> String {
    match data {
        Data::Text(t) => {
            let line = t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
            let line = if link::is_url(line) { line.split_once("://").map_or(line, |l| l.1) } else { line };
            line.strip_prefix("www.").unwrap_or(line).chars().take(120).collect()
        }
        Data::Image { w, h, .. } => format!("{}, {w} × {h}", tr(["Immagine", "Image"])),
        Data::Files(f) => {
            let first = f.first().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
            if f.len() > 1 { format!("{first} {} {}", tr(["e altri", "and"]), f.len() - 1) + tr(["", " more"]) } else { first.into_owned() }
        }
    }
}

impl Clip {
    /// Riscrive il nome dopo un cambio di lingua.
    pub fn relabel(&mut self) {
        self.label = label(&self.data);
    }

    pub fn new(data: Data, at: Stamp) -> Self {
        Self { label: label(&data), data, at, pinned: false }
    }

    pub fn text(&self) -> Option<&str> {
        if let Data::Text(t) = &self.data { Some(t) } else { None }
    }
}

/// Aggiunge in testa; se c'era già, la voce risale e resta fissata.
pub fn push(list: &mut Vec<Clip>, data: Data, at: Stamp) {
    let mut new = Clip::new(data, at);
    if let Some(i) = list.iter().position(|c| c.data == new.data) {
        new.pinned = list.remove(i).pinned;
    }
    list.insert(0, new);
    let (mut count, mut bytes) = (0, 0);
    list.retain(|c| {
        if c.pinned {
            return true;
        }
        count += 1;
        if let Data::Image { png, .. } = &c.data {
            bytes += png.len();
            // La più recente resta sempre, anche se è enorme.
            if bytes > IMAGES && count > 1 {
                return false;
            }
        }
        count <= LIMIT
    });
}

pub fn load() -> Vec<Clip> {
    parse(&settings::read("appunti.txt"))
}

pub fn save(list: &[Clip]) {
    settings::store("appunti.txt", &print(list));
}

fn print(list: &[Clip]) -> String {
    list.iter()
        .filter(|c| c.pinned)
        .filter_map(|c| Some(format!("{},{},{}\t{}\n", c.at.0, c.at.1, c.at.2, escape(c.text()?))))
        .collect()
}

fn parse(text: &str) -> Vec<Clip> {
    text.split('\n')
        .filter_map(|l| {
            let (at, t) = l.split_once('\t')?;
            let mut n = at.split(',');
            let at = (n.next()?.parse().ok()?, n.next()?.parse().ok()?, n.next()?.parse().ok()?);
            Some(Clip { pinned: true, ..Clip::new(Data::Text(unescape(t)), at) })
        })
        .collect()
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        out.push(match c {
            '\\' => match it.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some(c) => c,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

// ---- Appunti di Windows ----

pub enum Command {
    Read,
    Write(Data),
    Stop,
}

pub fn spawn(ui: Ui) -> Sender<Command> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        while let Ok(mut cmd) = rx.recv() {
            // Molti programmi scrivono più volte di fila: conta solo l'ultima.
            if matches!(cmd, Command::Read) {
                std::thread::sleep(Duration::from_millis(60));
                while let (Command::Read, Ok(next)) = (&cmd, rx.try_recv()) {
                    cmd = next;
                }
            }
            match cmd {
                Command::Read => {
                    if let Some(d) = read(ui.hwnd()) {
                        ui.send(Event::Clip(d));
                    }
                }
                Command::Write(d) => _ = write(ui.hwnd(), &d),
                Command::Stop => return,
            }
        }
    });
    tx
}

struct Open;

impl Open {
    /// Gli appunti sono di uno solo alla volta: se occupati riprova per poco.
    fn new(hwnd: HWND) -> Option<Self> {
        (0..10).find_map(|i| unsafe {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(15));
            }
            OpenClipboard(Some(hwnd)).ok().map(|_| Open)
        })
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

unsafe fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let h = HGLOBAL(GetClipboardData(format).ok()?.0);
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
        let _ = GlobalUnlock(h);
        Some(v)
    }
}

/// I gestori di password marcano ciò che copiano perché nessuno lo conservi.
unsafe fn private() -> bool {
    unsafe {
        let has = |f| IsClipboardFormatAvailable(f).is_ok();
        let allowed = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        has(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")))
            || has(RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")))
            || (has(allowed) && bytes(allowed).is_some_and(|b| b.iter().take(4).all(|x| *x == 0)))
    }
}

fn read(hwnd: HWND) -> Option<Data> {
    enum Raw {
        Png(Vec<u8>),
        Dib(Vec<u8>),
    }
    let raw = unsafe {
        let _open = Open::new(hwnd)?;
        if private() {
            return None;
        }
        let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        let png = RegisterClipboardFormatW(w!("PNG"));
        if has(CF_HDROP.0 as u32) {
            let list = files::paths(HDROP(GetClipboardData(CF_HDROP.0 as u32).ok()?.0));
            return (!list.is_empty()).then_some(Data::Files(list));
        }
        // Un foglio di calcolo offre testo e immagine insieme: conta il testo.
        if has(CF_UNICODETEXT.0 as u32) {
            let h = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
            if GlobalSize(h) > TEXT * 2 {
                return None;
            }
            let t = files::wide(h)?;
            return (!t.trim().is_empty()).then_some(Data::Text(t));
        }
        if has(png) {
            Raw::Png(bytes(png)?)
        } else if has(CF_DIB.0 as u32) {
            Raw::Dib(bytes(CF_DIB.0 as u32)?)
        } else {
            return None;
        }
    };
    // La conversione si fa ad appunti già liberati.
    match raw {
        Raw::Png(p) => recode(&p, &GUID_ContainerFormatPng).ok(),
        Raw::Dib(d) => recode(&bmp(&d)?, &GUID_ContainerFormatPng).ok(),
    }
    .map(|(png, w, h)| Data::Image { png: Arc::new(png), w, h })
}

/// Mette davanti a un'immagine degli appunti l'intestazione di un file BMP.
fn bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?));
    let head = u32_at(0)? as usize;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let masks = if head == size_of::<BITMAPINFOHEADER>() && u32_at(16)? == BI_BITFIELDS.0 { 12 } else { 0 };
    let used = u32_at(32)? as usize;
    let colors = if used == 0 && bits <= 8 { 1usize << bits } else { used.min(256) };
    let start = 14 + head + masks + colors * 4;
    if head < 40 || start > dib.len() + 14 {
        return None;
    }
    let mut out = Vec::with_capacity(dib.len() + 14);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(dib.len() as u32 + 14).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(start as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// Riscrive un'immagine in un altro formato; ritorna anche le dimensioni.
fn recode(data: &[u8], to: *const windows::core::GUID) -> Result<(Vec<u8>, u32, u32)> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let src = SHCreateMemStream(Some(data)).ok_or(windows::core::Error::from(E_OUTOFMEMORY))?;
        let frame = wic.CreateDecoderFromStream(&src, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let out = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let enc = wic.CreateEncoder(to, std::ptr::null())?;
        enc.Initialize(&out, WICBitmapEncoderNoCache)?;
        let mut page = None;
        enc.CreateNewFrame(&mut page, std::ptr::null_mut())?;
        let page = page.ok_or(windows::core::Error::from(E_FAIL))?;
        page.Initialize(None)?;
        page.WriteSource(&frame, std::ptr::null())?;
        page.Commit()?;
        enc.Commit()?;
        let mut stat = STATSTG::default();
        out.Stat(&mut stat, STATFLAG_NONAME)?;
        let mem = GetHGlobalFromStream(&out)?;
        let p = GlobalLock(mem) as *const u8;
        let v = std::slice::from_raw_parts(p, (stat.cbSize as usize).min(GlobalSize(mem))).to_vec();
        let _ = GlobalUnlock(mem);
        Ok((v, w, h))
    }
}

unsafe fn put(format: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
        let p = GlobalLock(h) as *mut u8;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(h);
        if let Err(e) = SetClipboardData(format, Some(HANDLE(h.0))) {
            let _ = GlobalFree(Some(h));
            return Err(e);
        }
    }
    Ok(())
}

fn write(hwnd: HWND, data: &Data) -> Result<()> {
    let le = |s: Vec<u16>| s.into_iter().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let mut blocks: Vec<(u32, Vec<u8>)> = Vec::new();
    match data {
        Data::Text(t) => blocks.push((CF_UNICODETEXT.0 as u32, le(t.encode_utf16().chain([0]).collect()))),
        Data::Image { png, .. } => {
            blocks.push((unsafe { RegisterClipboardFormatW(w!("PNG")) }, png.to_vec()));
            let (bmp, ..) = recode(png, &GUID_ContainerFormatBmp)?;
            blocks.push((CF_DIB.0 as u32, bmp[14..].to_vec()));
        }
        Data::Files(list) => {
            let mut b = vec![0u8; size_of::<DROPFILES>()];
            b[0] = size_of::<DROPFILES>() as u8;
            // Ultimo campo: i percorsi che seguono sono in UTF-16.
            b[size_of::<DROPFILES>() - 4] = 1;
            for p in list {
                let w = <std::ffi::OsStr as std::os::windows::ffi::OsStrExt>::encode_wide(p.as_os_str());
                b.extend(le(w.chain([0]).collect()));
            }
            b.extend([0, 0]);
            blocks.push((CF_HDROP.0 as u32, b));
        }
    }
    unsafe {
        let _open = Open::new(hwnd).ok_or(windows::core::Error::from(E_ACCESSDENIED))?;
        EmptyClipboard()?;
        for (f, b) in blocks {
            put(f, &b)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Data {
        Data::Text(s.into())
    }

    #[test]
    fn i_doppioni_risalgono_e_il_limite_vale() {
        let mut l = Vec::new();
        push(&mut l, text("fisso"), (0, 0, 0));
        l[0].pinned = true;
        for i in 0..40 {
            push(&mut l, text(&i.to_string()), (0, 0, 1));
        }
        assert_eq!(l.len(), LIMIT + 1);
        assert_eq!(l.last().unwrap().label, "fisso");
        push(&mut l, text("fisso"), (0, 0, 2));
        assert!(l[0].pinned && l[0].label == "fisso" && l.len() == LIMIT + 1);
    }

    #[test]
    fn le_immagini_non_riempiono_la_memoria() {
        let mut l = Vec::new();
        for i in 0..5 {
            push(&mut l, Data::Image { png: Arc::new(vec![i; 10 << 20]), w: 1, h: 1 }, (0, 0, 0));
        }
        assert_eq!(l.len(), 2);
    }

    #[test]
    fn i_fissati_si_rileggono() {
        let mut l = vec![Clip::new(text("a\r\nb\\n\tc"), (20000, 9, 5)), Clip::new(text("no"), (1, 1, 1))];
        l[0].pinned = true;
        let back = parse(&print(&l));
        assert_eq!(back.len(), 1);
        assert!(back[0].data == l[0].data && back[0].at == (20000, 9, 5) && back[0].pinned);
        assert!(parse("rotto\n1,2\tx\n").is_empty());
    }

    #[test]
    fn etichette_e_tempi() {
        assert_eq!(Clip::new(text("\n  https://www.youtube.com/watch?v=1\n"), (0, 0, 0)).label, "youtube.com/watch?v=1");
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2026, 12, 28) - days(2026, 2, 28), 303);
        assert_eq!(ago((5, 9, 3), (5, 9, 3)), "ora");
        assert_eq!(ago((5, 9, 3), (5, 10, 3)), "09:03");
        assert_eq!(ago((4, 9, 3), (5, 9, 3)), "ieri");
    }

    #[test]
    fn immagini_andata_e_ritorno() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // DIB 2x1 a 24 bit: rosso e blu.
        let mut dib = vec![0u8; 40];
        dib[0] = 40;
        dib[4] = 2;
        dib[8] = 1;
        dib[12] = 1;
        dib[14] = 24;
        dib.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        let (png, w, h) = recode(&bmp(&dib).unwrap(), &GUID_ContainerFormatPng).unwrap();
        assert_eq!((w, h, &png[1..4]), (2, 1, &b"PNG"[..]));
        let (back, ..) = recode(&png, &GUID_ContainerFormatBmp).unwrap();
        assert_eq!(&back[back.len() - 8..back.len() - 2], &[0, 0, 255, 255, 0, 0]);
        assert!(bmp(&[1, 2, 3]).is_none());
    }
}
