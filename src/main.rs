#![windows_subsystem = "windows"]
//! Notch flottante per Windows: cuffie CMF, musica, volume e timer.

mod anim;
mod app;
mod audio;
mod buds;
mod calendar;
mod chime;
mod clip;
mod crypto;
mod dots;
mod files;
mod gfx;
mod lang;
mod link;
mod media;
mod mixer;
mod panel;
mod proto;
mod quick;
mod radar;
mod samsung;
mod sessions;
mod settings;
mod share;
mod sony;
mod timer;
mod tray;
mod video;

use app::{Action, App, CANVAS, Cover, Effect, Zone};
use gfx::Gfx;
use lang::tr;
use settings::Settings;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, RevokeDragDrop};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Result, w};

/// Durata della visibilità a tempo.
const SEEN: Duration = Duration::from_secs(600);
const WM_EVENT: u32 = WM_APP + 1;
const WM_FOREGROUND: u32 = WM_APP + 2;
const WM_SETTINGS: u32 = WM_APP + 3;

/// La finestra del notch, raggiungibile anche dalle altre.
static NOTCH: AtomicIsize = AtomicIsize::new(0);

fn notch() -> HWND {
    HWND(NOTCH.load(Ordering::Relaxed) as _)
}

pub enum Event {
    Buds(buds::Buds),
    Media(media::Media),
    Art(Option<Vec<u8>>),
    Volume,
    AudioDevice,
    Apps(Vec<sessions::Found>),
    Levels(f32, Vec<(u64, f32)>),
    Clip(clip::Data),
    Share(quick::News),
    Phone(radar::Seen),
}

/// Canale verso la finestra, utilizzabile da qualsiasi thread.
#[derive(Clone)]
pub struct Ui {
    tx: Sender<Event>,
    hwnd: isize,
}

impl Ui {
    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    pub fn send(&self, e: Event) {
        if self.tx.send(e).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_EVENT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

struct Shell {
    hwnd: HWND,
    app: App,
    gfx: Option<Gfx>,
    art: Option<Vec<u8>>,
    events: Receiver<Event>,
    ui: Ui,
    demo: bool,
    // Le funzioni spente non hanno né thread né avvisi di Windows.
    buds: Option<Sender<buds::Command>>,
    media: Option<Sender<media::Command>>,
    clip: Option<Sender<clip::Command>>,
    share: Option<share::Receiver>,
    look: Option<radar::Look>,
    me: quick::Me,
    volume: Option<audio::Volume>,
    /// Vivo solo mentre si vedono i volumi delle app.
    sessions: Option<Sender<sessions::Command>>,
    dragging: bool,
    /// File premuto e punto della pressione: diventa clic o trascinamento.
    press: Option<(usize, f32, f32)>,
    /// Video da aprire appena il notch è fermo: avviare il motore costa qualche fotogramma.
    waiting: Option<link::Video>,
    tracking: bool,
    /// Finestra che aveva la tastiera prima che si iniziasse a scrivere.
    typing: Option<HWND>,
    animate: bool,
    watched: (HWND, Option<HWINEVENTHOOK>),
    region: Option<(gfx::Rect, bool)>,
    last: Option<Instant>,
    stats: Option<Vec<f32>>,
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

/// Azioni che aprono finestre o cicli di Windows: vanno fatte a stato libero.
enum Later {
    Pair,
    Settings,
    ShowVideo,
    Watch(link::Video),
    OpenFile(PathBuf),
    DragOut(PathBuf),
}

fn perform(l: Later) {
    let start = |what: &HSTRING| unsafe {
        ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL);
    };
    match l {
        Later::Pair => start(&"ms-settings:bluetooth".into()),
        Later::OpenFile(p) => start(&HSTRING::from(p.as_path())),
        Later::DragOut(p) => {
            modal(true);
            let _ = files::drag_out(notch(), &p);
            modal(false);
        }
        Later::Settings => {
            if let Some(s) = with(|s| s.app.set.clone()) {
                let _ = panel::open(s);
            }
        }
        Later::ShowVideo => video::show(),
        Later::Watch(v) => {
            if let Some(s) = with(|s| s.app.set.clone()) {
                video::open(v, s.video, s.palette());
            }
        }
    }
}

/// Mentre Windows gestisce un trascinamento il ciclo principale è fermo:
/// un timer tiene vive le animazioni.
pub fn modal(on: bool) {
    unsafe {
        if on {
            SetTimer(Some(notch()), 1, 8, None);
        } else {
            let _ = KillTimer(Some(notch()), 1);
        }
    }
}

pub fn apply(new: Settings) {
    with(|s| s.apply(new));
}

pub fn notice(text: &str) {
    with(|s| s.app.notice(text, Instant::now()));
}

pub fn video_reduced(title: Option<String>) {
    with(|s| s.app.set_video(title, Instant::now()));
}

pub fn video_moved(at: [i32; 3]) {
    with(|s| {
        s.app.set.video = Some(at);
        s.app.set.save();
    });
}

/// Qualcosa è stato lasciato in una delle zone del notch.
pub fn dropped(_: HWND, z: Zone, p: files::Payload) {
    let now = Instant::now();
    match (z, p) {
        (Zone::Keep, files::Payload::Files(list)) => {
            with(|s| {
                s.app.add_files(list, now);
                files::save(&s.app.files);
            });
        }
        (Zone::Phone, files::Payload::Files(list)) => {
            with(|s| s.app.choose_phone(list.into_iter().filter_map(files::Item::new).collect(), now));
        }
        (Zone::Watch, files::Payload::Text(t)) => {
            with(|s| s.waiting = link::video(&t));
        }
        (Zone::Save, files::Payload::Text(t)) => {
            with(|s| {
                s.app.add_clip(clip::Data::Text(t.trim().into()));
                s.app.notice(tr(["Salvato negli appunti", "Saved to clipboard"]), now);
            });
        }
        _ => {}
    }
}

/// Esegue `f` se lo stato è libero: i messaggi annidati vengono ignorati.
fn with<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    SHELL.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Ora, tempo al prossimo minuto e data di oggi.
fn clock() -> ((u16, u16), Duration, i32) {
    let t = unsafe { GetLocalTime() };
    let passed = t.wSecond as u64 * 1000 + t.wMilliseconds as u64;
    let today = calendar::day(t.wYear as i32, t.wMonth as i32 - 1, t.wDay as i32);
    ((t.wHour, t.wMinute), Duration::from_millis(60_000u64.saturating_sub(passed) + 5), today)
}

impl Shell {
    /// Accende e spegne le parti che lavorano in sottofondo.
    fn services(&mut self) {
        let on = self.app.set.on;
        if on[settings::BUDS] != self.buds.is_some() {
            self.buds = match self.buds.take() {
                Some(b) => {
                    let _ = b.send(buds::Command::Stop);
                    None
                }
                None if self.demo => Some(buds::spawn_demo(self.ui.clone())),
                None => Some(buds::spawn(self.ui.clone())),
            };
        }
        if on[settings::MUSIC] != self.media.is_some() {
            self.media = match self.media.take() {
                Some(m) => {
                    let _ = m.send(media::Command::Stop);
                    self.set_art(None);
                    None
                }
                None if self.demo => Some(media::spawn_demo(self.ui.clone())),
                None => Some(media::spawn(self.ui.clone())),
            };
        }
        if on[settings::CLIP] != self.clip.is_some() {
            unsafe {
                self.clip = match self.clip.take() {
                    Some(c) => {
                        let _ = RemoveClipboardFormatListener(self.hwnd);
                        let _ = c.send(clip::Command::Stop);
                        None
                    }
                    None => {
                        // In prova gli appunti veri restano fuori.
                        if !self.demo {
                            let _ = AddClipboardFormatListener(self.hwnd);
                        }
                        self.app.clips = clip::load();
                        Some(clip::spawn(self.ui.clone()))
                    }
                };
            }
        }
        let s = &self.app.set;
        let welcome = quick::Welcome {
            ask: s.phone[1],
            text: s.on[settings::CLIP],
            folder: s.folder.clone().unwrap_or_else(share::downloads),
        };
        if !s.phone[0] || s.seen == 2 {
            self.share = None;
        } else if let Some(r) = &self.share {
            if let Ok(mut w) = r.welcome.lock() {
                *w = welcome;
            }
        } else {
            self.share = share::Receiver::start(self.ui.clone(), &self.me, welcome, self.demo);
        }
    }

    /// Cerca i telefoni solo mentre si sta scegliendo a chi inviare.
    fn search(&mut self, moving: bool) {
        if self.app.view != app::View::Send {
            self.look = None;
            self.app.qr = None;
        } else if self.demo {
            if self.app.phones.is_empty() {
                let info = quick::Info { name: Some(tr(["Telefono di prova", "Test phone"]).into()), qr: None };
                self.app.add_phone(radar::Seen { id: "prova".into(), at: ([127, 0, 0, 1], 9).into(), info });
            }
        } else if self.look.is_none() && !moving {
            let ui = self.ui.clone();
            self.look = radar::Look::new(move |s| ui.send(Event::Phone(s)));
        }
    }

    fn phone(&mut self, s: radar::Seen, now: Instant) {
        if self.app.view != app::View::Send || s.id == self.me.instance() {
            return;
        }
        // Chi ha inquadrato il codice ha già scelto: si parte subito.
        if let Some(name) = self.app.qr.as_ref().and_then(|q| q.matches(&s.info)) {
            let qr = self.app.qr.take();
            self.send(radar::Seen { info: quick::Info { name: Some(name), qr: None }, ..s }, qr, now);
        } else if s.info.name.is_some() {
            self.app.add_phone(s);
        }
    }

    fn send(&mut self, to: radar::Seen, qr: Option<quick::Qr>, now: Instant) {
        let items = std::mem::take(&mut self.app.sending);
        let started = share::send(self.ui.clone(), self.me.clone(), to.at, items, qr);
        let name = to.info.name.unwrap_or_default();
        self.app.notice(&if started { format!("{} {name}", tr(["Mi collego a", "Connecting to"])) } else { tr(["C'è già uno scambio", "A transfer is already running"]).into() }, now);
    }

    fn news(&mut self, n: quick::News, now: Instant) {
        use app::Talk;
        use quick::{End, News};
        match n {
            News::Ask { who, what, code, reply } => {
                self.app.set_talk(Some(Talk::Ask { title: format!("{what} {} {who}", tr(["da", "from"])), code, reply }), now);
            }
            News::Waiting { code, reply } => self.app.set_talk(Some(Talk::Waiting { code, reply }), now),
            News::Progress(p) => self.app.progress(p, now),
            News::Sent(_) => self.app.talk_over(tr(["Inviato al telefono", "Sent to phone"]), false, now),
            News::Ended(e) => self.app.talk_over(e.text(), e == End::Refused, now),
            News::Received { files, texts } => {
                let (n, on) = (files.len(), self.app.set.on);
                if on[settings::FILES] && n > 0 {
                    files::add(&mut self.app.files, files);
                    files::save(&self.app.files);
                }
                let video = texts.iter().find_map(|t| link::video(t));
                let video = video.filter(|_| self.app.set.phone[2] && on[settings::VIDEO]);
                if self.clip.is_some() {
                    texts.into_iter().for_each(|t| self.app.add_clip(clip::Data::Text(t)));
                }
                match (video, n) {
                    (Some(v), 0) => self.app.set_talk(Some(Talk::Watch(v)), now),
                    (_, 0) => self.app.talk_over(tr(["Salvato negli appunti", "Saved to clipboard"]), false, now),
                    (_, 1) => self.app.talk_over(tr(["File ricevuto", "File received"]), false, now),
                    _ => self.app.talk_over(&format!("{n} {}", tr(["file ricevuti", "files received"])), false, now),
                }
            }
        }
    }

    fn apply(&mut self, mut new: Settings) {
        new.video = self.app.set.video;
        new.timer = self.app.set.timer;
        if new == self.app.set {
            return;
        }
        let old = std::mem::replace(&mut self.app.set, new.clone());
        if new.seen != old.seen {
            self.app.seen_until = (new.seen == 1).then(|| Instant::now() + SEEN);
        }
        new.save();
        gfx::set_palette(new.palette());
        if new.lang != old.lang {
            lang::set(new.lang);
            self.app.clips.iter_mut().for_each(clip::Clip::relabel);
        }
        self.app.set_settings(new.clone(), Instant::now());
        self.services();
        if (old.size, old.pos) != (new.size, new.pos) {
            self.app.snap();
            self.place();
        }
    }

    fn set_art(&mut self, a: Option<Vec<u8>>) {
        self.art = a;
        if let Some(g) = &mut self.gfx {
            g.set_art(self.art.as_deref());
        }
        self.app.dirty = true;
    }

    /// Mette la finestra in alto nello schermo principale, nel punto scelto.
    fn place(&mut self) {
        unsafe {
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut mi);
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let scale = dx as f32 / 96.0 * self.app.set.scale();
            let (w, h) = ((CANVAS.0 * scale).ceil() as i32, (CANVAS.1 * scale).ceil() as i32);
            let r = mi.rcMonitor;
            // Le immagini per la documentazione si fanno fuori dallo schermo.
            let away = if self.demo && std::env::args().any(|a| a == "--offscreen") { 20_000 } else { 0 };
            let x = r.left + (r.right - r.left - w) * self.app.set.pos as i32 / 2 - away;
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, r.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            self.gfx = None;
            self.gfx = Gfx::new(self.hwnd, w as u32, h as u32, scale).ok();
            if let Some(g) = &mut self.gfx {
                g.set_art(self.art.as_deref());
            }
        }
        self.region = None;
        self.app.dirty = true;
    }

    fn scale(&self) -> f32 {
        self.gfx.as_ref().map_or(1.0, |g| g.scale)
    }

    fn update_region(&mut self, moving: bool) {
        // In movimento la zona copre partenza e arrivo: si imposta una volta sola.
        let area = self.app.area(moving);
        let same = match self.region {
            Some((r, m)) if moving && m => {
                area.x >= r.x && area.y >= r.y && area.x + area.w <= r.x + r.w && area.y + area.h <= r.y + r.h
            }
            Some((r, m)) => !moving && !m && r == area,
            None => false,
        };
        if same {
            return;
        }
        self.region = Some((area, moving));
        let s = self.scale();
        unsafe {
            let rgn = CreateRectRgn(
                (area.x * s).floor() as i32,
                (area.y * s).floor() as i32,
                ((area.x + area.w) * s).ceil() as i32,
                ((area.y + area.h) * s).ceil() as i32,
            );
            SetWindowRgn(self.hwnd, Some(rgn), false);
        }
    }

    /// Un giro completo: scadenze, movimento, disegno. Restituisce quanto dormire.
    fn frame(&mut self) -> Duration {
        let now = Instant::now();
        let (time, minute, today) = clock();
        self.app.today = today;
        self.app.tick(now, time);
        if self.app.seen_until.is_some_and(|t| now >= t) {
            self.app.seen_until = None;
            self.app.set.seen = 2;
            self.app.set.save();
            self.services();
            panel::sync(&self.app.set);
        }
        if std::mem::take(&mut self.app.ring) {
            let ok = chime::play();
            if self.stats.is_some() {
                println!("suono: {ok}");
            }
        }
        self.keep_time(false);
        self.keyboard();
        self.mixer();
        if !self.animate {
            self.app.snap();
        }
        let moving = self.app.moving(now);
        if moving {
            let raw = self.last.map_or(1.0 / 144.0, |t| now.duration_since(t).as_secs_f32());
            if let (Some(s), Some(_)) = (&mut self.stats, self.last) {
                s.push(raw * 1000.0);
            }
            self.app.step(raw.min(0.034));
            self.last = Some(now);
        } else if self.last.take().is_some() {
            self.app.dirty = true;
            if let Some(s) = self.stats.as_mut().filter(|s| s.len() > 4) {
                s.sort_by(f32::total_cmp);
                let at = |p: f32| s[((s.len() - 1) as f32 * p) as usize];
                println!(
                    "{:?}: {} fotogrammi, mediana {:.2} ms, 99% {:.2} ms, massimo {:.2} ms",
                    self.app.view, s.len(), at(0.5), at(0.99), at(1.0)
                );
                s.clear();
            }
        }
        if moving || self.app.dirty {
            self.app.dirty = false;
            self.update_region(moving);
            if self.gfx.is_none() {
                self.place();
                self.update_region(moving);
            }
            if let Some(g) = &mut self.gfx {
                g.begin();
                self.app.draw(g, now);
                if g.end().is_err() {
                    // Scheda grafica persa (aggiornamento driver, sospensione): si ricrea.
                    self.gfx = None;
                    self.app.dirty = true;
                    return Duration::from_millis(500);
                }
            }
        }
        self.search(moving);
        if moving { Duration::ZERO } else { self.app.sleep(now, minute) }
    }

    /// La tastiera arriva qui solo mentre si scrive un nome, poi torna a chi l'aveva.
    fn keyboard(&mut self) {
        let writing = self.app.timer.editing();
        if writing == self.typing.is_some() || (self.demo && std::env::args().any(|a| a == "--offscreen")) {
            return;
        }
        unsafe {
            if writing {
                self.typing = Some(GetForegroundWindow());
                if SetForegroundWindow(self.hwnd).as_bool() {
                    let _ = SetFocus(Some(self.hwnd));
                } else {
                    // Senza tastiera il notch resterebbe aperto ad aspettare.
                    self.typing = None;
                    self.app.timer.end_edit();
                }
            } else if let Some(before) = self.typing.take()
                && GetForegroundWindow() == self.hwnd
                && IsWindow(Some(before)).as_bool()
            {
                let _ = SetForegroundWindow(before);
            }
        }
    }

    /// Ricorda la durata scelta per il timer.
    fn keep_time(&mut self, closing: bool) {
        if let Some(n) = self.app.chosen_time(closing) {
            self.app.set.timer = n;
            self.app.set.save();
        }
    }

    fn drain(&mut self) {
        let now = Instant::now();
        while let Ok(e) = self.events.try_recv() {
            match e {
                Event::Buds(b) if self.buds.is_some() => self.app.set_buds(b, now),
                Event::Media(m) if self.media.is_some() => self.app.set_media(m, now),
                // Un avviso può arrivare subito dopo aver spento la sua funzione.
                Event::Art(a) if self.media.is_some() => self.set_art(a),
                Event::Clip(d) if self.clip.is_some() => self.app.add_clip(d),
                Event::Share(n) => self.news(n, now),
                Event::Phone(s) => self.phone(s, now),
                Event::Art(_) | Event::Clip(_) | Event::Buds(_) | Event::Media(_) => {}
                Event::Apps(list) => {
                    self.app.mixer.set_apps(list, now);
                    self.app.dirty |= self.app.view == app::View::Mixer;
                }
                Event::Levels(pc, apps) => {
                    if self.app.view == app::View::Mixer {
                        self.app.mixer.set_levels(pc, &apps);
                        self.app.dirty = true;
                    }
                }
                Event::Volume | Event::AudioDevice => {
                    if let Some(v) = &mut self.volume {
                        if matches!(e, Event::AudioDevice) {
                            v.rebind();
                        }
                        let (x, mute) = v.get();
                        self.app.set_volume(x, mute, now);
                    }
                }
            }
        }
    }

    fn set_volume(&mut self, x: f32) {
        if let Some(v) = &self.volume {
            v.set(x);
        }
        self.app.set_volume(x, false, Instant::now());
    }

    /// Ascolta le app solo mentre si vedono, e riferisce a Windows i volumi scelti.
    fn mixer(&mut self) {
        let open = self.app.view == app::View::Mixer;
        if open && self.sessions.is_none() {
            let size = (22.0 * self.scale()).round() as u32;
            let start = if self.demo { sessions::spawn_demo } else { sessions::spawn };
            self.sessions = Some(start(self.ui.clone(), size));
        }
        for c in self.app.mixer.take() {
            match c {
                sessions::Command::Volume(sessions::PC, x) => self.set_volume(x),
                sessions::Command::Mute(sessions::PC, on) => {
                    if let Some(v) = &self.volume {
                        v.mute(on);
                    }
                    self.app.volume = self.app.mixer.pc_volume();
                }
                c => _ = self.sessions.as_ref().map(|s| s.send(c)),
            }
        }
        if !open && self.sessions.take().is_some() && let Some(g) = &mut self.gfx {
            g.forget_pictures();
        }
    }

    fn click(&mut self, x: f32, y: f32) -> Option<Later> {
        chime::stop();
        let (action, effect) = self.app.click(x, y, Instant::now())?;
        if let Action::File(i) = action {
            self.press = Some((i, x, y));
            unsafe { SetCapture(self.hwnd) };
        }
        if action == Action::Timer(timer::Touch::Ruler) || matches!(action, Action::Mix(mixer::Touch::Bar(_))) {
            unsafe { SetCapture(self.hwnd) };
        }
        if action == Action::Volume {
            self.dragging = true;
            unsafe { SetCapture(self.hwnd) };
        }
        match effect? {
            Effect::Buds(c) => _ = self.buds.as_ref()?.send(c),
            Effect::Media(c) => _ = self.media.as_ref()?.send(c),
            Effect::Copy(d) => _ = self.clip.as_ref()?.send(clip::Command::Write(d)),
            Effect::Volume(v) => self.set_volume(v),
            Effect::SaveFiles => files::save(&self.app.files),
            Effect::SaveClips => clip::save(&self.app.clips),
            Effect::Pair => return Some(Later::Pair),
            Effect::Settings => return Some(Later::Settings),
            Effect::Language(i) => {
                self.apply(Settings { lang: Some(i), ..self.app.set.clone() });
                panel::sync(&self.app.set);
            }
            Effect::ShowVideo => return Some(Later::ShowVideo),
            Effect::Watch(v) => self.waiting = Some(v),
            Effect::Send(to) => self.send(to, None, Instant::now()),
        }
        None
    }

    fn file(&self, i: usize) -> Option<PathBuf> {
        self.app.files.get(i).map(|f| f.path.clone())
    }
    /// Guarda se la finestra in primo piano è ingrandita o a tutto schermo.
    fn check_foreground(&mut self) {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() || fg == self.hwnd || self.demo {
                return;
            }
            let mut name = [0u16; 64];
            let n = GetClassNameW(fg, &mut name) as usize;
            let class = String::from_utf16_lossy(&name[..n]);
            if class.starts_with("Shell_") || class.starts_with("XamlExplorerHost") {
                return;
            }
            if fg != self.watched.0 {
                if let Some(h) = self.watched.1.take() {
                    let _ = UnhookWinEvent(h);
                }
                // Segue solo questa finestra: niente avvisi dal resto del sistema.
                let mut pid = 0;
                let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
                let h = SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(on_win_event),
                    pid,
                    tid,
                    WINEVENT_OUTOFCONTEXT,
                );
                self.watched = (fg, (!h.is_invalid()).then_some(h));
            }
            let desktop = class == "Progman" || class == "WorkerW";
            let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let mut r = RECT::default();
            let _ = GetMonitorInfoW(primary, &mut mi);
            let _ = GetWindowRect(fg, &mut r);
            let m = mi.rcMonitor;
            let here = !desktop && MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) == primary;
            let zoomed = IsZoomed(fg).as_bool();
            let fills = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
            // Una finestra ingrandita con la barra a scomparsa riempie lo schermo ma ha ancora il titolo.
            let titled = GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            let cover = match () {
                _ if here && fills && !(zoomed && titled) => Cover::Fullscreen,
                _ if here && zoomed => Cover::Maximized,
                _ => Cover::Free,
            };
            self.app.set_cover(cover, Instant::now());
        }
    }
}

unsafe extern "system" fn on_win_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let ours = event == EVENT_SYSTEM_FOREGROUND || (object == OBJID_WINDOW.0 && hwnd == unsafe { GetForegroundWindow() });
    if ours {
        with(|s| s.check_foreground());
    }
}

fn point(l: LPARAM, scale: f32) -> (f32, f32) {
    ((l.0 as i16) as f32 / scale, ((l.0 >> 16) as i16) as f32 / scale)
}

fn menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 2, &HSTRING::from(tr(["Impostazioni", "Settings"])));
        let _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(tr(["Chiudi Notch", "Quit Notch"])));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, None, hwnd, None);
        // Senza questo, il menu dell'icona a volte resta aperto.
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match picked.0 {
            1 => _ = DestroyWindow(hwnd),
            2 => perform(Later::Settings),
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_EVENT => _ = with(Shell::drain),
        WM_FOREGROUND => _ = with(Shell::check_foreground),
        WM_MOUSEMOVE => {
            let out = with(|s| {
                if !s.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    s.tracking = unsafe { TrackMouseEvent(&mut t) }.is_ok();
                }
                let (x, y) = point(lp, s.scale());
                if let Some((i, px, py)) = s.press {
                    if (x - px).hypot(y - py) < 5.0 {
                        return None;
                    }
                    s.press = None;
                    return s.file(i);
                }
                if s.app.dragging() {
                    s.app.drag_move(x, Instant::now());
                } else if s.dragging {
                    s.set_volume(s.app.volume_at(x));
                } else {
                    s.app.mouse_move(x, y, Instant::now());
                }
                None
            });
            if let Some(p) = out.flatten() {
                let _ = unsafe { ReleaseCapture() };
                perform(Later::DragOut(p));
            }
        }
        WM_MOUSELEAVE => {
            with(|s| {
                s.tracking = false;
                // Nelle prove fuori schermo il mouse vero non è mai qui sopra: conta solo quello finto.
                if wp.0 == 1 || !(s.demo && std::env::args().any(|a| a == "--offscreen")) {
                    s.app.mouse_leave(Instant::now());
                }
            });
        }
        WM_LBUTTONDOWN => {
            let later = with(|s| {
                let (x, y) = point(lp, s.scale());
                s.click(x, y)
            });
            if let Some(l) = later.flatten() {
                perform(l);
            }
        }
        WM_LBUTTONUP => {
            let (held, open) = with(|s| {
                let press = s.press.take();
                let held = s.app.dragging();
                if held {
                    let (x, y) = point(lp, s.scale());
                    s.app.drag_up(x, y, Instant::now());
                }
                (std::mem::take(&mut s.dragging) || held || press.is_some(), press.and_then(|p| s.file(p.0)))
            })
            .unwrap_or_default();
            if held {
                let _ = unsafe { ReleaseCapture() };
            }
            if let Some(p) = open {
                perform(Later::OpenFile(p));
            }
        }
        WM_CHAR => {
            with(|s| {
                s.app.timer.key(wp.0 as u16, Instant::now());
                s.app.dirty = true;
            });
        }
        // Si è passati a un'altra finestra: il nome scritto fin qui va bene.
        WM_KILLFOCUS => {
            with(|s| {
                s.app.timer.end_edit();
                s.typing = None;
                s.app.dirty = true;
            });
        }
        // Un'altra finestra si è presa il mouse: ciò che si trascinava non resta appeso.
        WM_CAPTURECHANGED => {
            with(|s| s.app.release(Instant::now()));
        }
        WM_CLIPBOARDUPDATE => {
            with(|s| s.clip.as_ref().map(|c| c.send(clip::Command::Read)));
        }
        WM_TIMER => {
            with(Shell::frame);
            panel::frame();
        }
        WM_SETTINGS => perform(Later::Settings),
        WM_RBUTTONUP => menu(hwnd),
        tray::WM_TRAY => match tray::click(lp) {
            Some(tray::Click::Open) => perform(Later::Settings),
            Some(tray::Click::Menu) => menu(hwnd),
            None => {}
        },
        m if m == tray::restarted() => tray::add(hwnd),
        WM_MOUSEWHEEL => {
            with(|s| {
                let notches = ((wp.0 >> 16) as i16) as f32 / 120.0;
                if let Some(v) = s.app.wheel(notches) {
                    s.set_volume(v);
                }
            });
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE | WM_DPICHANGED => _ = with(Shell::place),
        WM_SETTINGCHANGE => {
            with(|s| {
                s.animate = animations_on();
                gfx::set_palette(s.app.set.palette());
                s.app.dirty = true;
            });
            panel::repaint();
        }
        WM_DESTROY => {
            tray::remove(hwnd);
            with(|s| s.keep_time(true));
            video::close();
            panel::close();
            unsafe {
                let _ = RevokeDragDrop(hwnd);
                PostQuitMessage(0);
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Rispetta "Effetti di animazione" nelle impostazioni di accessibilità.
fn animations_on() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    on.as_bool()
}

fn main() -> Result<()> {
    let has = |f: &str| std::env::args().any(|a| a == f);
    unsafe {
        // La prova può stare accanto al programma vero.
        let (lock, name) = if has("--demo") {
            (w!("Local\\NotchDemo"), w!("NotchDemo"))
        } else {
            (w!("Local\\NotchCMF"), w!("NotchCMF"))
        };
        let _mutex = CreateMutexW(None, false, lock)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // È già aperto: chi lo riavvia probabilmente cerca le impostazioni.
            if let Ok(h) = FindWindowW(name, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(Some(h), WM_SETTINGS, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        OleInitialize(None)?;

        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Notch"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;

        let (tx, events) = channel();
        let ui = Ui { tx, hwnd: hwnd.0 as isize };
        NOTCH.store(hwnd.0 as isize, Ordering::Relaxed);
        let mut set = Settings::load();
        lang::set(set.lang);
        if set.seen == 1 {
            // I 10 minuti valgono da quando li scegli, non da ogni avvio.
            set.seen = 2;
        }
        let pc = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        gfx::set_palette(set.palette());
        let mut app = App::new(Instant::now(), clock().0, set);
        app.files = files::load();
        app.pinned = has("--pin");
        // In prova il volume vero non si tocca.
        let volume = if has("--demo") { None } else { audio::Volume::new(ui.clone()).ok() };
        let (x, mute) = if has("--demo") { (0.7, false) } else { volume.as_ref().map_or((0.0, false), |v| v.get()) };
        app.set_volume(x, mute, Instant::now());
        let mut shell = Shell {
            hwnd,
            app,
            gfx: None,
            art: None,
            events,
            ui,
            demo: has("--demo"),
            buds: None,
            media: None,
            clip: None,
            share: None,
            look: None,
            me: quick::Me::new(&pc),
            volume,
            sessions: None,
            dragging: false,
            press: None,
            waiting: None,
            tracking: false,
            typing: None,
            animate: animations_on(),
            watched: Default::default(),
            region: None,
            last: None,
            stats: has("--stats").then(Vec::new),
        };
        shell.services();
        shell.place();
        SHELL.with(|s| *s.borrow_mut() = Some(shell));
        let _ = files::accept(hwnd);
        tray::add(hwnd);
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _ = PostMessageW(Some(hwnd), WM_FOREGROUND, WPARAM(0), LPARAM(0));

        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    SHELL.with(|s| s.borrow_mut().take());
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let mut wait = with(Shell::frame).unwrap_or_default();
            if panel::frame() {
                wait = Duration::ZERO;
            }
            if !wait.is_zero()
                && let Some(v) = with(|s| s.waiting.take()).flatten()
            {
                perform(Later::Watch(v));
                continue;
            }
            if !wait.is_zero() {
                // Qui il programma dorme davvero, finché succede qualcosa.
                MsgWaitForMultipleObjectsEx(None, wait.as_millis() as u32 + 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}

