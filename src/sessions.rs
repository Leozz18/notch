//! Le app che usano l'audio: elenco, volume e quanto suonano adesso.
//! Lavora in un thread a parte, vivo solo mentre il pannello dei volumi è aperto.

use crate::{Event, Ui};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PWSTR, Result, w};

/// Il volume generale e i suoni di Windows, che non sono app.
pub const PC: u64 = 0;
pub const SYSTEM: u64 = 1;

/// Ogni quanto si legge il suono, e ogni quanto si cercano app nuove.
const BEAT: Duration = Duration::from_millis(33);
const SCAN: Duration = Duration::from_millis(1000);

pub struct Picture {
    pub size: u32,
    /// BGRA con trasparenza già applicata.
    pub px: Vec<u8>,
}

#[derive(Clone)]
pub struct Found {
    pub id: u64,
    pub name: String,
    pub icon: Option<Arc<Picture>>,
    pub vol: f32,
    pub mute: bool,
    /// Ha un suono in corso.
    pub active: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Volume(u64, f32),
    Mute(u64, bool),
}

/// Parte il thread; si ferma da solo quando il canale si chiude.
pub fn spawn(ui: Ui, size: u32) -> Sender<Command> {
    let (tx, rx) = channel();
    std::thread::spawn(move || unsafe {
        let ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let _ = watch(&ui, &rx, size);
        if ok {
            CoUninitialize();
        }
    });
    tx
}

/// Un'app può avere più sessioni, anche su dispositivi diversi.
struct Group {
    found: Found,
    sessions: Vec<(ISimpleAudioVolume, IAudioMeterInformation)>,
}

/// Da dove vengono nome e icona.
#[derive(Clone)]
struct Who {
    id: u64,
    name: String,
    item: Option<HSTRING>,
}

#[derive(Default)]
struct Known {
    who: HashMap<u32, Option<Who>>,
    icons: HashMap<u64, Option<Arc<Picture>>>,
}

fn watch(ui: &Ui, rx: &Receiver<Command>, size: u32) -> Result<()> {
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut known = Known::default();
    let (mut groups, mut pc) = (Vec::new(), None);
    let (mut next_scan, mut next_beat) = (Instant::now(), Instant::now());
    let mut quiet = false;
    loop {
        let now = Instant::now();
        if now >= next_scan {
            groups = scan(&devices, &mut known, false);
            pc = master(&devices);
            send(ui, &groups);
            if draw_icons(&mut groups, &mut known, size) {
                send(ui, &groups);
            }
            next_scan = Instant::now() + SCAN;
        }
        if now >= next_beat {
            let peak = |m: &IAudioMeterInformation| unsafe { m.GetPeakValue().unwrap_or(0.0) };
            let all: Vec<_> =
                groups.iter().map(|g| (g.found.id, g.sessions.iter().map(|s| peak(&s.1)).fold(0.0, f32::max))).collect();
            let top = pc.as_ref().map_or(0.0, peak);
            // Nel silenzio non c'è niente da ridisegnare: basta dirlo finché i punti si spengono.
            let now_quiet = top < 0.0005 && all.iter().all(|a| a.1 < 0.0005);
            if !(quiet && now_quiet) {
                ui.send(Event::Levels(top, all));
            }
            quiet = now_quiet;
            next_beat = now + BEAT;
        }
        let first = match rx.recv_timeout(next_beat.saturating_duration_since(Instant::now())) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // Trascinando ne arrivano tanti: conta solo l'ultimo per ogni app.
        let mut list = vec![first];
        for c in rx.try_iter() {
            if let (Some(Command::Volume(a, _)), Command::Volume(b, _)) = (list.last(), c)
                && *a == b
            {
                list.pop();
            }
            list.push(c);
        }
        list.into_iter().for_each(|c| apply(&groups, c));
    }
}

fn send(ui: &Ui, groups: &[Group]) {
    ui.send(Event::Apps(groups.iter().map(|g| g.found.clone()).collect()));
}

fn apply(groups: &[Group], c: Command) {
    let (Command::Volume(id, _) | Command::Mute(id, _)) = c;
    for (v, _) in groups.iter().filter(|g| g.found.id == id).flat_map(|g| &g.sessions) {
        unsafe {
            let _ = match c {
                Command::Volume(_, x) => {
                    v.SetMasterVolume(x.clamp(0.0, 1.0), std::ptr::null()).and_then(|_| v.SetMute(false, std::ptr::null()))
                }
                Command::Mute(_, m) => v.SetMute(m, std::ptr::null()),
            };
        }
    }
}

fn master(devices: &IMMDeviceEnumerator) -> Option<IAudioMeterInformation> {
    unsafe { devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.Activate(CLSCTX_ALL, None).ok() }
}

/// Le app con una sessione aperta, su tutti i dispositivi accesi. `own` serve alle prove.
fn scan(devices: &IMMDeviceEnumerator, known: &mut Known, own: bool) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let Ok(list) = (unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }) else { return out };
    for i in 0..unsafe { list.GetCount() }.unwrap_or(0) {
        let sessions = unsafe {
            list.Item(i).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)).and_then(|m| m.GetSessionEnumerator())
        };
        let Ok(sessions) = sessions else { continue };
        for k in 0..unsafe { sessions.GetCount() }.unwrap_or(0) {
            if let Ok(c) = unsafe { sessions.GetSession(k) } {
                let _ = add(&mut out, &c, known, own);
            }
        }
    }
    out
}

fn add(out: &mut Vec<Group>, c: &IAudioSessionControl, known: &mut Known, own: bool) -> Result<()> {
    unsafe {
        let state = c.GetState()?;
        if state == AudioSessionStateExpired {
            return Ok(());
        }
        let c2: IAudioSessionControl2 = c.cast()?;
        let who = if c2.IsSystemSoundsSession() == S_OK {
            Some(Who { id: SYSTEM, name: String::new(), item: None })
        } else {
            let pid = c2.GetProcessId()?;
            known.who.entry(pid).or_insert_with(|| identify(pid, own)).clone()
        };
        let Some(who) = who else { return Ok(()) };
        let volume: ISimpleAudioVolume = c.cast()?;
        let meter: IAudioMeterInformation = c.cast()?;
        let active = state == AudioSessionStateActive;
        let (vol, mute) = (volume.GetMasterVolume()?, volume.GetMute()?.as_bool());
        match out.iter_mut().find(|g| g.found.id == who.id) {
            Some(g) => {
                // Tra più sessioni vale quella che sta suonando.
                if active && !g.found.active {
                    (g.found.vol, g.found.mute, g.found.active) = (vol, mute, true);
                }
                g.sessions.push((volume, meter));
            }
            None => {
                let icon = known.icons.get(&who.id).cloned().flatten();
                let found = Found { id: who.id, name: who.name, icon, vol, mute, active };
                out.push(Group { found, sessions: vec![(volume, meter)] });
            }
        }
    }
    Ok(())
}

// ---- Nome e icona ----

fn identify(pid: u32, own: bool) -> Option<Who> {
    let mut host = pid;
    let mut exe = program(pid);
    // Le app web suonano da un motore in comune: conta il programma che lo usa.
    let engine = |e: &Option<String>| e.as_ref().is_some_and(|e| e.to_lowercase().ends_with("msedgewebview2.exe"));
    if engine(&exe) || exe.is_none() {
        let all = processes();
        for _ in 0..6 {
            if !engine(&exe) {
                break;
            }
            let Some(p) = all.iter().find(|p| p.0 == host) else { break };
            host = p.1;
            exe = program(host);
        }
        if exe.is_none() {
            // I programmi protetti non dicono dove sono, ma il nome si vede.
            exe = all.into_iter().find(|p| p.0 == host).map(|p| p.2);
        }
    }
    let exe = exe?;
    if host == std::process::id() && !own {
        // Il suono di fine timer no; il player di YouTube sì.
        return (host != pid).then(|| Who { id: key(&exe), name: "YouTube · Notch".into(), item: Some(exe.as_str().into()) });
    }
    if let Some(app) = store_app(host) {
        let item = HSTRING::from(format!("shell:AppsFolder\\{app}"));
        if let Some(name) = shell_name(&item) {
            return Some(Who { id: key(&app), name, item: Some(item) });
        }
    }
    let stem = || Path::new(&exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = description(Path::new(&exe)).unwrap_or_else(stem);
    Some(Who { id: key(&exe), name, item: exe.contains('\\').then(|| exe.as_str().into()) })
}

fn key(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.to_lowercase().hash(&mut h);
    h.finish().max(SYSTEM + 1)
}

/// Apre un processo solo per sapere chi è.
fn with_process<R>(pid: u32, f: impl FnOnce(HANDLE) -> Option<R>) -> Option<R> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = f(h);
        let _ = CloseHandle(h);
        r
    }
}

fn program(pid: u32) -> Option<String> {
    with_process(pid, |h| {
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()? };
        Some(String::from_utf16_lossy(&b[..n as usize]))
    })
}

/// Identificativo delle app del Microsoft Store.
fn store_app(pid: u32) -> Option<String> {
    with_process(pid, |h| {
        let mut b = [0u16; 256];
        let mut n = b.len() as u32;
        let e = unsafe { GetApplicationUserModelId(h, &mut n, Some(PWSTR(b.as_mut_ptr()))) };
        (e == ERROR_SUCCESS && n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
    })
}

/// Numero, padre e nome di ogni processo.
fn processes() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}

fn shell_name(item: &HSTRING) -> Option<String> {
    unsafe {
        let i: IShellItem = SHCreateItemFromParsingName(item, None).ok()?;
        let p = i.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.trim().is_empty())
    }
}

/// La descrizione scritta dentro il programma, come "Google Chrome".
fn description(exe: &Path) -> Option<String> {
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let path = windows::core::PCWSTR(path.as_ptr());
    unsafe {
        let n = GetFileVersionInfoSizeW(path, None);
        if n == 0 {
            return None;
        }
        let mut data = vec![0u8; n as usize];
        GetFileVersionInfoW(path, None, n, data.as_mut_ptr().cast()).ok()?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(data.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut p, &mut len).as_bool() || len < 4 {
            return None;
        }
        let lang = std::slice::from_raw_parts(p.cast::<u16>(), 2);
        let field = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang[0], lang[1]));
        if !VerQueryValueW(data.as_ptr().cast(), &field, &mut p, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.cast::<u16>(), len as usize));
        let s = s.split('\0').next().unwrap_or_default().trim();
        (!s.is_empty()).then(|| s.into())
    }
}

/// Cerca le icone che mancano; `true` se ne ha trovate.
fn draw_icons(groups: &mut [Group], known: &mut Known, size: u32) -> bool {
    let mut new = false;
    for g in groups.iter_mut().filter(|g| g.found.icon.is_none() && g.found.id != SYSTEM) {
        let id = g.found.id;
        g.found.icon = known
            .icons
            .entry(id)
            .or_insert_with(|| {
                let item = known.who.values().flatten().find(|w| w.id == id)?.item.as_ref()?;
                picture(item, size).map(Arc::new)
            })
            .clone();
        new |= g.found.icon.is_some();
    }
    new
}

fn picture(item: &HSTRING, size: u32) -> Option<Picture> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(item, None).ok()?;
        let bmp = f.GetImage(SIZE { cx: size as i32, cy: size as i32 }, SIIGBF_ICONONLY).ok()?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (size * size * 4) as usize];
        let dc = GetDC(None);
        let rows = GetDIBits(dc, bmp, 0, size, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        if rows != size as i32 {
            return None;
        }
        // Le icone vecchie non hanno trasparenza: si vedrebbe niente.
        if px.chunks(4).all(|p| p[3] == 0) {
            px.chunks_mut(4).for_each(|p| p[3] = 255);
        }
        // Alcune arrivano senza la trasparenza già applicata ai colori.
        if px.chunks(4).any(|p| p[..3].iter().any(|c| *c > p[3])) {
            px.chunks_mut(4).for_each(|p| (0..3).for_each(|i| p[i] = (p[i] as u32 * p[3] as u32 / 255) as u8));
        }
        Some(Picture { size, px })
    }
}

// ---- Prova ----

/// Dati finti: in prova i volumi veri non si toccano.
pub fn spawn_demo(ui: Ui, size: u32) -> Sender<Command> {
    let (tx, rx) = channel::<Command>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let list = [
            ("Google Chrome", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", 0.8, 0.75),
            ("Spotify", "", 0.45, 0.0),
            ("Discord", "", 1.0, 0.35),
            ("Media Player", "C:\\Program Files\\Windows Media Player\\wmplayer.exe", 0.6, 0.0),
            ("", "", 0.3, 0.0),
        ];
        let mut apps: Vec<Found> = list
            .iter()
            .map(|(name, exe, vol, loud)| Found {
                id: if name.is_empty() { SYSTEM } else { key(name) },
                name: name.to_string(),
                icon: (!exe.is_empty()).then(|| picture(&HSTRING::from(*exe), size)).flatten().map(Arc::new),
                vol: *vol,
                mute: false,
                active: *loud > 0.0,
            })
            .collect();
        ui.send(Event::Apps(apps.clone()));
        // Con NOTCH_APP=1 dopo un po' se ne apre una sesta, per provare lo scorrimento.
        let start = Instant::now();
        let mut more = std::env::var("NOTCH_APP").is_ok();
        loop {
            match rx.recv_timeout(BEAT) {
                Ok(c) => println!("{c:?}"),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let t = start.elapsed().as_secs_f32();
            if more && t > 2.0 {
                more = false;
                apps.push(Found { id: 77, name: "Steam".into(), icon: None, vol: 0.5, mute: false, active: false });
                ui.send(Event::Apps(apps.clone()));
            }
            let beat = 0.4 + 0.6 * ((t * 5.1).sin() * (t * 2.3).sin()).abs();
            let all: Vec<_> = apps.iter().zip(&list).map(|(a, l)| (a.id, l.3 * beat)).collect();
            ui.send(Event::Levels(0.6 * beat, all));
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn devices() -> IMMDeviceEnumerator {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap()
        }
    }

    #[test]
    fn nome_e_icona_di_un_programma() {
        devices();
        let exe = program(std::process::id()).unwrap();
        assert!(exe.to_lowercase().contains("notch"));
        assert_eq!(store_app(std::process::id()), None);
        let p = picture(&"C:\\Windows\\explorer.exe".into(), 32).unwrap();
        assert_eq!(p.px.len(), 32 * 32 * 4);
        assert!(p.px.chunks(4).any(|p| p[3] == 255) && p.px.chunks(4).any(|p| p[3] == 0));
        assert!(p.px.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "trasparenza già applicata");
        assert!(description(Path::new("C:\\Windows\\explorer.exe")).is_some());
        assert_eq!(key("C:\\A.exe"), key("c:\\a.EXE"));
    }

    /// Solo lettura: elenca le app vere.
    #[test]
    #[ignore]
    fn app_vere() {
        let d = devices();
        let mut known = Known::default();
        let t = Instant::now();
        let mut g = scan(&d, &mut known, false);
        let first = t.elapsed();
        draw_icons(&mut g, &mut known, 32);
        println!("elenco {first:?}, con le icone {:?}", t.elapsed());
        let t = Instant::now();
        scan(&d, &mut known, false);
        println!("di nuovo {:?}", t.elapsed());
        for g in &g {
            let f = &g.found;
            println!("{:?} vol {:.2} muto {} attiva {} icona {} sessioni {}", f.name, f.vol, f.mute, f.active, f.icon.is_some(), g.sessions.len());
        }
    }

    /// Quanto costa ascoltare le app vere, senza disegno.
    #[test]
    #[ignore]
    fn costo_ascolto() {
        devices();
        let cpu = || unsafe {
            let mut t = [FILETIME::default(); 4];
            let [a, b, kernel, user] = &mut t;
            GetProcessTimes(GetCurrentProcess(), a, b, kernel, user).unwrap();
            (t[2].dwLowDateTime as u64 + t[3].dwLowDateTime as u64) / 10_000
        };
        let (tx, rx) = channel();
        let stop = spawn(Ui { tx, hwnd: 0 }, 32);
        std::thread::sleep(Duration::from_millis(500));
        let start = cpu();
        std::thread::sleep(Duration::from_secs(8));
        println!("8 s di ascolto: {} ms di CPU, {} avvisi", cpu() - start, rx.try_iter().count());
        drop(stop);
        std::thread::sleep(Duration::from_millis(200));
        rx.try_iter().for_each(drop);
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)), "chiudendo il thread finisce");
    }

    /// Cambia solo il volume di questa prova, che suona così piano da non sentirsi.
    #[test]
    #[ignore]
    fn volume_proprio() {
        let d = devices();
        let rate = 48_000u32;
        let data: Vec<u8> = (0..rate * 4).flat_map(|i| (((i as f32 * 0.13).sin() * 60.0) as i16).to_le_bytes()).collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend([rate, rate * 2].into_iter().flat_map(u32::to_le_bytes));
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        unsafe {
            assert!(PlaySoundW(windows::core::PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT).as_bool());
        }
        let id = key(&program(std::process::id()).unwrap());
        let mut known = Known::default();
        std::thread::sleep(Duration::from_millis(600));
        let mut look = |c| {
            let g = scan(&d, &mut known, true);
            apply(&g, c);
            std::thread::sleep(Duration::from_millis(300));
            let g = scan(&d, &mut known, true);
            let g = g.iter().find(|g| g.found.id == id).expect("la prova non si vede");
            let peak = g.sessions.iter().map(|s| unsafe { s.1.GetPeakValue().unwrap() }).fold(0.0, f32::max);
            println!("{c:?}: volume {:.2} muto {} picco {peak:.5}", g.found.vol, g.found.mute);
            (g.found.vol, g.found.mute)
        };
        assert_eq!(look(Command::Volume(id, 0.25)), (0.25, false));
        assert_eq!(look(Command::Mute(id, true)), (0.25, true));
        assert_eq!(look(Command::Volume(id, 1.0)), (1.0, false), "cambiare volume toglie il muto");
        unsafe {
            let _ = PlaySoundW(windows::core::PCWSTR::null(), None, SND_ASYNC);
        }
    }
}
