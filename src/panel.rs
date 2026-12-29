//! Finestra delle impostazioni. Esiste solo mentre è aperta.

use crate::anim::Spring;
use crate::app::I_CLOSE;
use crate::gfx::*;
use crate::lang::{self, Text, tr};
use crate::settings::{self, ACCENTS, Settings};
use std::cell::RefCell;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

const SIZE: (f32, f32) = (760.0, 420.0);
const LEFT: f32 = 204.0;
const RIGHT: f32 = 732.0;
const SECTIONS: [Text; 3] = [["Aspetto", "Appearance"], ["Funzioni", "Features"], ["Telefono", "Phone"]];
const THEMES: [Text; 4] = [["Nero", "Black"], ["Grafite", "Graphite"], ["Chiaro", "Light"], ["Come Windows", "Match Windows"]];
const FEATURES: [(Text, Text); 7] = [
    (["Cuffie", "Earbuds"], ["Batteria e controllo del rumore", "Battery and noise control"]),
    (["Musica", "Music"], ["Brano in riproduzione e volume", "Current track and volume"]),
    (["File", "Files"], ["Ripiano per trascinare i file", "A shelf for dragging files"]),
    (["Appunti", "Clipboard"], ["Ultimi 30 elementi copiati", "Last 30 copied items"]),
    (["Video", "Video"], ["Player sopra le altre finestre", "Player on top of other windows"]),
    (["Timer", "Timer"], ["Conto alla rovescia", "Countdown"]),
    (["Avvio con Windows", "Start with Windows"], ["Si apre da solo quando accendi il PC", "Opens by itself when you turn on the PC"]),
];
/// Scelte in fila: nome, posizione verticale, larghezza di una cella, voci.
const CHOICES: [(Text, f32, f32, &[Text]); 5] = [
    (["Dimensione", "Size"], 228.0, 82.0, &[["Piccolo", "Small"], ["Medio", "Medium"], ["Grande", "Large"]]),
    (["Posizione", "Position"], 274.0, 82.0, &[["Sinistra", "Left"], ["Centro", "Center"], ["Destra", "Right"]]),
    (["Apertura", "Opens"], 320.0, 104.0, &[["Con un clic", "On click"], ["Al passaggio", "On hover"]]),
    (["Chi può trovarmi", "Who can find me"], 72.0, 82.0, &[["Sempre", "Always"], ["10 minuti", "10 minutes"], ["Mai", "Never"]]),
    (["Lingua", "Language"], 366.0, 82.0, &[[lang::NAMES[0]; 2], [lang::NAMES[1]; 2]]),
];
/// Interruttori della sezione Telefono: riga, nome, spiegazione.
const PHONE: [(usize, Text, Text); 3] = [
    (0, ["Ricevi dal telefono", "Receive from phone"], ["Usa Quick Share, già presente su Android", "Uses Quick Share, built into Android"]),
    (2, ["Chiedi conferma", "Ask first"], ["Se la spegni, accetta da chiunque nella tua rete", "If off, accepts from anyone on your network"]),
    (3, ["Link ricevuti", "Received links"], ["Se è un video, propone di guardarlo", "If it is a video, offers to play it"]),
];
const FOLDER: Rect = rect(RIGHT - 84.0, 221.0, 84.0, 34.0);

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Section(usize),
    Close,
    Theme(usize),
    Accent(usize),
    Choice(usize, usize),
    Toggle(usize),
    Folder,
}

struct Panel {
    hwnd: HWND,
    gfx: Option<Gfx>,
    set: Settings,
    auto: bool,
    section: usize,
    hover: Option<Act>,
    focus: Option<usize>,
    tracking: bool,
    /// Cinque scelte, poi sette interruttori delle funzioni e tre del telefono.
    knobs: [Spring; 15],
    dirty: bool,
    last: Option<Instant>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    PANEL.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

fn segment(i: usize) -> Rect {
    let (_, y, cell, items) = CHOICES[i];
    let w = cell * items.len() as f32;
    rect(RIGHT - w, y + 5.0, w, 34.0)
}

fn card(i: usize) -> Rect {
    rect(LEFT + i as f32 * 135.0, 58.0, 123.0, 74.0)
}

fn swatch(i: usize) -> Rect {
    rect(RIGHT - 24.0 - (ACCENTS.len() - 1 - i) as f32 * 36.0, 194.0, 24.0, 24.0)
}

fn row(i: usize) -> f32 {
    24.0 + i as f32 * 48.0
}

fn controls(section: usize) -> Vec<(Rect, Act)> {
    let mut v: Vec<_> =
        (0..SECTIONS.len()).map(|i| (rect(16.0, 66.0 + i as f32 * 40.0, 152.0, 36.0), Act::Section(i))).collect();
    if section == 0 {
        v.extend((0..4).map(|i| {
            let r = card(i);
            (rect(r.x, r.y, r.w, 98.0), Act::Theme(i))
        }));
        v.extend((0..ACCENTS.len()).map(|i| {
            let r = swatch(i);
            (rect(r.x - 6.0, r.y - 6.0, 36.0, 36.0), Act::Accent(i))
        }));
    } else if section == 1 {
        v.extend((0..FEATURES.len()).map(|i| (rect(LEFT, row(i), RIGHT - LEFT, 44.0), Act::Toggle(i))));
    } else {
        let line = |(k, p): (usize, &(usize, Text, Text))| (rect(LEFT, row(p.0), RIGHT - LEFT, 44.0), Act::Toggle(7 + k));
        v.extend(PHONE.iter().enumerate().map(line));
        v.push((FOLDER, Act::Folder));
    }
    for (k, c) in CHOICES.iter().enumerate().filter(|(k, _)| section == if *k == 3 { 2 } else { 0 }) {
        let r = segment(k);
        v.extend((0..c.3.len()).map(|i| (rect(r.x + i as f32 * c.2, r.y, c.2, r.h), Act::Choice(k, i))));
    }
    v.push((rect(16.0, SIZE.1 - 52.0, 152.0, 36.0), Act::Close));
    v
}

impl Panel {
    fn targets(&mut self) {
        let s = &self.set;
        let lang = s.lang.unwrap_or_else(lang::now);
        for (k, v) in [s.size, s.pos, s.hover, s.seen, lang].into_iter().enumerate() {
            self.knobs[k].target = v as f32;
        }
        for i in 0..10 {
            let on = match i {
                0..6 => self.set.on[i],
                6 => self.auto,
                _ => self.set.phone[i - 7],
            };
            self.knobs[5 + i].target = on as u8 as f32;
        }
        self.dirty = true;
    }

    fn press(&mut self, a: Act) {
        match a {
            Act::Section(i) => {
                self.section = i;
                self.hover = None;
            }
            Act::Close | Act::Folder => {}
            Act::Theme(i) => self.set.theme = i,
            Act::Accent(i) => self.set.accent = i,
            Act::Choice(4, i) => self.set.lang = Some(i),
            Act::Choice(k, i) => *[&mut self.set.size, &mut self.set.pos, &mut self.set.hover, &mut self.set.seen][k] = i,
            Act::Toggle(6) => {
                settings::set_autostart(!self.auto);
                // Rilegge: l'interruttore mostra ciò che Windows ha davvero salvato.
                self.auto = settings::autostart();
            }
            Act::Toggle(i @ 7..) => self.set.phone[i - 7] = !self.set.phone[i - 7],
            Act::Toggle(i) => self.set.on[i] = !self.set.on[i],
        }
        self.targets();
    }

    fn frame(&mut self) -> bool {
        let now = Instant::now();
        let moving = self.knobs.iter().any(|k| !k.settled());
        if moving {
            let dt = self.last.map_or(1.0 / 144.0, |t| now.duration_since(t).as_secs_f32());
            self.knobs.iter_mut().for_each(|k| k.step(dt.min(0.034), 0.002));
            self.last = Some(now);
        } else {
            self.last = None;
        }
        if moving || self.dirty {
            self.dirty = false;
            if self.gfx.is_none() {
                self.rebuild();
            }
            if let Some(mut g) = self.gfx.take() {
                g.begin();
                self.draw(&mut g);
                if g.end().is_ok() {
                    self.gfx = Some(g);
                }
            }
        }
        moving
    }

    fn rebuild(&mut self) {
        unsafe {
            let scale = GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0;
            let (w, h) = ((SIZE.0 * scale).ceil() as u32, (SIZE.1 * scale).ceil() as u32);
            self.gfx = Gfx::new(self.hwnd, w, h, scale).ok();
        }
    }

    fn draw(&self, g: &mut Gfx) {
        let ink = |a: Act, normal: Color, over: Color| if self.hover == Some(a) { over } else { normal };
        g.fill(rect(0.0, 0.0, SIZE.0, SIZE.1), 24.0, bg());
        // Un filo di contorno: il tema scuro si distingue anche su uno sfondo scuro.
        g.stroke(rect(0.0, 0.0, SIZE.0, SIZE.1), 24.0, 1.0, false, surface());
        g.text(tr(["Impostazioni", "Settings"]), rect(28.0, 22.0, 150.0, 28.0), 17.0, true, Align::Left, fg());
        for (r, a) in controls(self.section) {
            match a {
                Act::Section(i) => {
                    if i == self.section {
                        g.fill(r, 14.0, surface());
                    }
                    let c = if i == self.section { fg() } else { ink(a, muted(), fg()) };
                    g.text(tr(SECTIONS[i]), rect(28.0, r.y, 130.0, r.h), 13.0, true, Align::Left, c);
                }
                Act::Close => {
                    let c = ink(a, muted(), fg());
                    g.icon(&I_CLOSE, 34.0, r.y + 18.0, 2.2, c);
                    g.text(tr(["Chiudi", "Close"]), rect(48.0, r.y, 100.0, r.h), 13.0, true, Align::Left, c);
                }
                _ => {}
            }
        }
        match self.section {
            0 => self.draw_look(g),
            1 => self.draw_features(g),
            _ => self.draw_phone(g),
        }
        if let Some((r, _)) = self.focus.and_then(|i| controls(self.section).into_iter().nth(i)) {
            g.stroke(rect(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0), 14.0, 2.0, false, accent());
        }
    }

    fn label(&self, g: &mut Gfx, y: f32, title: &str, hint: &str) {
        let h = if hint.is_empty() { 44.0 } else { 26.0 };
        g.text(title, rect(LEFT, y, 280.0, h), 14.0, true, Align::Left, fg());
        if !hint.is_empty() {
            g.text(hint, rect(LEFT, y + 22.0, 320.0, 18.0), 12.0, false, Align::Left, muted());
        }
    }

    fn draw_look(&self, g: &mut Gfx) {
        g.text(tr(["Tema", "Theme"]), rect(LEFT, 26.0, 200.0, 24.0), 14.0, true, Align::Left, fg());
        for (i, name) in THEMES.into_iter().enumerate() {
            let r = card(i);
            let on = self.set.theme == i;
            g.fill(r, 16.0, Color::hex(0x9DA1A9));
            let look = |theme| Settings { theme, ..self.set.clone() }.palette();
            let (a, b) = if i == 3 { (look(0), look(2)) } else { (look(i), look(i)) };
            let q = rect(r.x + 14.0, r.y + 12.0, r.w - 28.0, 42.0);
            g.fill(q, 13.0, a.bg);
            if i == 3 {
                g.fill(rect(q.x + q.w / 2.0, q.y, q.w / 2.0, q.h), 13.0, b.bg);
                g.fill(rect(q.x + q.w / 2.0, q.y, 14.0, q.h), 0.0, b.bg);
            }
            g.dot(q.x + 12.0, q.y + 12.0, 6.0, a.accent);
            g.fill(rect(q.x + 8.0, q.y + 22.0, q.w - 16.0, 12.0), 6.0, a.surface);
            g.fill(rect(q.x + q.w - 38.0, q.y + 22.0, 30.0, 12.0), 6.0, b.fg);
            if on {
                g.stroke(rect(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), 19.0, 2.0, false, fg());
            }
            let over = self.hover == Some(Act::Theme(i));
            let c = if on || over { fg() } else { muted() };
            g.text(tr(name), rect(r.x, r.y + 80.0, r.w, 18.0), 12.0, on, Align::Center, c);
        }
        self.label(g, 184.0, tr(["Colore di accento", "Accent color"]), tr(["Spie, avvisi e batteria scarica", "Lights, alerts and low battery"]));
        for (i, c) in ACCENTS.into_iter().enumerate() {
            let r = swatch(i);
            g.dot(r.x + 12.0, r.y + 12.0, 24.0, Color::hex(c));
            if self.set.accent == i {
                g.stroke(rect(r.x - 4.0, r.y - 4.0, 32.0, 32.0), 16.0, 2.0, false, fg());
            }
        }
        for k in [0, 1, 2, 4] {
            self.label(g, CHOICES[k].1, tr(CHOICES[k].0), "");
            self.choice(g, k);
        }
    }

    fn choice(&self, g: &mut Gfx, k: usize) {
        let (_, _, cell, items) = CHOICES[k];
        {
            let r = segment(k);
            let at = self.knobs[k].x.clamp(0.0, items.len() as f32 - 1.0);
            g.fill(r, 17.0, surface());
            g.fill(rect(r.x + at * cell, r.y, cell, r.h), 17.0, fg());
            for (i, item) in items.iter().enumerate() {
                let near = 1.0 - (at - i as f32).abs();
                let c = fg().mix(bg(), near);
                g.text(tr(*item), rect(r.x + i as f32 * cell, r.y, cell, r.h), 12.0, true, Align::Center, c);
            }
        }
    }

    fn draw_features(&self, g: &mut Gfx) {
        for (i, (name, hint)) in FEATURES.into_iter().enumerate() {
            self.label(g, row(i), tr(name), tr(hint));
            self.switch(g, row(i), i);
        }
        let note = tr(["Ciò che spegni non viene caricato e non consuma nulla.", "What you turn off is not loaded and uses nothing."]);
        g.text(note, rect(LEFT, 372.0, 500.0, 24.0), 12.0, false, Align::Left, muted());
    }

    fn switch(&self, g: &mut Gfx, y: f32, i: usize) {
        let r = rect(RIGHT - 46.0, y + 9.0, 46.0, 26.0);
        let t = self.knobs[5 + i].x.clamp(0.0, 1.0);
        g.fill(r, 13.0, surface().mix(fg(), t));
        g.dot(r.x + 13.0 + 20.0 * t, r.y + 13.0, 18.0, muted().mix(bg(), t));
    }

    fn draw_phone(&self, g: &mut Gfx) {
        for (k, (line, name, hint)) in PHONE.into_iter().enumerate() {
            self.label(g, row(line), tr(name), tr(hint));
            self.switch(g, row(line), 7 + k);
        }
        self.label(g, row(1), tr(CHOICES[3].0), tr(["Solo dispositivi nella stessa rete", "Only devices on the same network"]));
        self.choice(g, 3);
        let folder = self.set.folder.clone().unwrap_or_else(crate::share::downloads);
        self.label(g, row(4), tr(["Salva in", "Save to"]), &folder.to_string_lossy());
        let c = if self.hover == Some(Act::Folder) { raised() } else { surface() };
        g.fill(FOLDER, 17.0, c);
        g.text(tr(["Cambia", "Change"]), FOLDER, 12.0, true, Align::Center, fg());
        for (i, note) in [
            tr(["Telefono e PC devono essere collegati allo stesso router.", "Phone and PC must be connected to the same router."]),
            tr(["Se Windows chiede il permesso di usare la rete, consentilo: senza non può ricevere.", "If Windows asks for network access, allow it: Notch can't receive without it."]),
        ]
        .into_iter()
        .enumerate()
        {
            g.text(note, rect(LEFT, 350.0 + i as f32 * 20.0, 520.0, 20.0), 12.0, false, Align::Left, muted());
        }
    }
}

/// Da chiamare a ogni giro: disegna se serve. `true` finché qualcosa si muove.
pub fn frame() -> bool {
    with(Panel::frame).unwrap_or(false)
}

/// Il tema è cambiato fuori da qui (per esempio da Windows).
pub fn repaint() {
    with(|p| p.dirty = true);
}

/// Le preferenze sono cambiate da sole (per esempio sono passati i 10 minuti).
pub fn sync(set: &Settings) {
    with(|p| {
        p.set = set.clone();
        p.targets();
    });
}

/// Fa scegliere una cartella a Windows.
fn pick_folder(owner: HWND) -> Option<std::path::PathBuf> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.SetTitle(&HSTRING::from(tr(["Dove salvare i file ricevuti", "Where to save received files"]))).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

pub fn close() {
    if let Some(h) = with(|p| p.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn act(a: Act) {
    if a == Act::Close {
        return close();
    }
    if a == Act::Folder {
        let Some(owner) = with(|p| p.hwnd) else { return };
        crate::modal(true);
        let picked = pick_folder(owner);
        crate::modal(false);
        if picked.is_none() || with(|p| p.set.folder = picked).is_none() {
            return;
        }
    }
    if let Some(s) = with(|p| {
        p.press(a);
        p.set.clone()
    }) {
        crate::apply(s);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = |lp: LPARAM, screen: bool| unsafe {
        let mut p = POINT { x: (lp.0 as i16) as i32, y: ((lp.0 >> 16) as i16) as i32 };
        if screen {
            let _ = ScreenToClient(hwnd, &mut p);
        }
        let k = with(|p| p.gfx.as_ref().map(|g| g.scale)).flatten().unwrap_or(1.0);
        let (x, y) = (p.x as f32 / k, p.y as f32 / k);
        with(|p| controls(p.section).into_iter().find(|c| c.0.has(x, y)).map(|c| c.1)).flatten()
    };
    match msg {
        // Tutto ciò che non è un comando serve a spostare la finestra.
        WM_NCHITTEST => return LRESULT(if at(lp, true).is_some() { HTCLIENT } else { HTCAPTION } as isize),
        WM_MOUSEMOVE => {
            let a = at(lp, false);
            with(|p| {
                if !p.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    p.tracking = unsafe { TrackMouseEvent(&mut t) }.is_ok();
                }
                p.dirty |= p.hover != a;
                p.hover = a;
            });
        }
        WM_MOUSELEAVE => {
            with(|p| {
                p.tracking = false;
                p.dirty |= p.hover.take().is_some();
            });
        }
        WM_LBUTTONDOWN => {
            with(|p| p.focus = None);
            if let Some(a) = at(lp, false) {
                act(a);
            }
        }
        WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
            VK_ESCAPE => close(),
            VK_TAB => {
                let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                with(|p| {
                    let n = controls(p.section).len();
                    let step = if back { n - 1 } else { 1 };
                    p.focus = Some(p.focus.map_or(if back { n - 1 } else { 0 }, |f| (f + step) % n));
                    p.dirty = true;
                });
            }
            VK_RETURN | VK_SPACE => {
                let a = with(|p| controls(p.section).into_iter().nth(p.focus?).map(|c| c.1)).flatten();
                if let Some(a) = a {
                    act(a);
                }
            }
            _ => {}
        },
        WM_ENTERSIZEMOVE => crate::modal(true),
        WM_EXITSIZEMOVE => crate::modal(false),
        WM_DPICHANGED => unsafe {
            let r = *(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER);
            with(|p| {
                p.gfx = None;
                p.dirty = true;
            });
        },
        WM_DESTROY => {
            // Libera subito anche la memoria della scheda grafica.
            let old = PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take()));
            drop(old);
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

pub fn open(set: Settings) -> Result<()> {
    unsafe {
        if let Some(h) = with(|p| p.hwnd) {
            let _ = SetForegroundWindow(h);
            return Ok(());
        }
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("NotchImpostazioni"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut mi);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0;
        let (w, h) = ((SIZE.0 * k).ceil() as i32, (SIZE.1 * k).ceil() as i32);
        let r = mi.rcWork;
        let away = std::env::args().any(|a| a == "--offscreen");
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            class.lpszClassName,
            &HSTRING::from(tr(["Impostazioni di Notch", "Notch settings"])),
            WS_POPUP,
            r.left + (r.right - r.left - w) / 2 - if away { 20_000 } else { 0 },
            r.top + (r.bottom - r.top - h) / 2,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        let mut p = Panel {
            hwnd,
            gfx: None,
            set,
            auto: settings::autostart(),
            section: 0,
            hover: None,
            focus: None,
            tracking: false,
            knobs: [Spring::new(0.0); 15],
            dirty: true,
            last: None,
        };
        p.targets();
        p.knobs.iter_mut().for_each(Spring::snap);
        p.frame();
        PANEL.with(|s| *s.borrow_mut() = Some(p));
        let _ = ShowWindow(hwnd, if away { SW_SHOWNA } else { SW_SHOW });
        if !away {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i_comandi_non_si_sovrappongono() {
        for s in 0..SECTIONS.len() {
            let c = controls(s);
            for (i, (a, _)) in c.iter().enumerate() {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= SIZE.0 && a.y + a.h <= SIZE.1);
                for (b, _) in &c[i + 1..] {
                    let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
    }
}
