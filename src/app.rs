//! Stato del notch, disposizione delle schermate e disegno.

use crate::anim::Spring;
use crate::buds::{self, Anc, Buds, Link};
use crate::clip::{self, Clip, Data};
use crate::dots::{self, Dot, FIELD_N, FIELD_W, Noise};
use crate::files::{self, Item, Kind};
use crate::gfx::*;
use crate::lang::{self, Text, tr};
use crate::link;
use crate::media::{self, Media};
use crate::quick::{Qr, Reply};
use crate::radar::Seen;
use crate::settings::{self, Settings};
use crate::calendar::{self, Calendar};
use crate::mixer::{self, Mixer};
use crate::timer::{self, Timers, Touch};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// Area massima occupata, in pixel logici.
pub const CANVAS: (f32, f32) = (520.0, 290.0);
const PANEL: f32 = 480.0;
const TOP: f32 = 8.0;
const LEAVE: Duration = Duration::from_millis(400);
const TOAST: Duration = Duration::from_millis(2400);
/// Attesa prima di aprirsi al passaggio, per non scattare a ogni sfioramento.
const HOVER: Duration = Duration::from_millis(130);
/// Quanto resta aperta la scelta del telefono.
const SENDING: Duration = Duration::from_secs(90);
const EQ_STEP: f32 = 0.4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// Programma a tutto schermo: il notch sparisce del tutto.
    Gone,
    /// Finestra ingrandita: resta una linea.
    Hidden,
    Idle,
    Mini,
    Toast,
    Buds,
    Music,
    Timer,
    Calendar,
    /// Volumi del PC e delle app.
    Mixer,
    Files,
    Clip,
    /// Video ridotto nel notch.
    Video,
    /// Qualcosa viene trascinato qui sopra.
    Drop,
    /// Scelta del telefono a cui inviare.
    Send,
    /// Una domanda con due risposte.
    Ask,
    /// Scambio in corso.
    Moving,
}

impl View {
    pub fn is_panel(self) -> bool {
        matches!(self, View::Buds | View::Music | View::Timer | View::Calendar | View::Mixer | View::Files | View::Clip | View::Send)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cover {
    Free,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Open,
    Tab(View),
    Noise(Noise),
    Level(Anc),
    Connect,
    Previous,
    Toggle,
    Next,
    Seek,
    Volume,
    Timer(Touch),
    /// L'ora in alto: apre e chiude il calendario.
    Clock,
    Day(calendar::Touch),
    /// L'altoparlante in alto: apre e chiude i volumi.
    Speaker,
    Mix(mixer::Touch),
    Settings,
    ShowVideo,
    File(usize),
    FileRemove(usize),
    FilesClear,
    Clip(usize),
    ClipPin(usize),
    ClipWatch(usize),
    ClipClear,
    SendAll,
    Phone(usize),
    Accept,
    Refuse,
    Stop,
}

/// Cosa si sta trascinando sul notch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropKind {
    Files,
    Video,
    Text,
}

/// Dove lo si può lasciare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Keep,
    Watch,
    Save,
    Phone,
}

/// Cosa c'è in ballo con il telefono.
pub enum Talk {
    Ask { title: String, code: String, reply: Sender<Reply> },
    /// È arrivato il link di un video.
    Watch(link::Video),
    Waiting { code: String, reply: Sender<Reply> },
    Moving { percent: u8, reply: Sender<Reply> },
}

/// Cosa deve fare il programma dopo un clic.
pub enum Effect {
    Buds(buds::Command),
    Media(media::Command),
    Volume(f32),
    Pair,
    Settings,
    Language(usize),
    ShowVideo,
    Copy(Data),
    Watch(link::Video),
    SaveFiles,
    SaveClips,
    /// Manda i file scelti a questo dispositivo.
    Send(Seen),
}

pub struct App {
    pub view: View,
    old: View,
    since: Instant,
    last_panel: View,
    cover: Cover,
    peek: bool,
    leave_at: Option<Instant>,
    /// Testo, dato a destra (se manca: la carica delle cuffie), scadenza.
    toast: Option<(String, Option<String>, Instant)>,
    /// Colore del timer di cui parla l'avviso.
    tint: Option<usize>,
    open_at: Option<Instant>,
    pub set: Settings,
    pub files: Vec<Item>,
    pub clips: Vec<Clip>,
    /// Titolo del video ridotto nel notch.
    pub video: Option<String>,
    pub talk: Option<Talk>,
    /// Rifiutato da qui: non serve un avviso.
    refused: bool,
    pub sending: Vec<Item>,
    pub phones: Vec<Seen>,
    pub qr: Option<Qr>,
    qr_rows: Vec<Vec<bool>>,
    /// Fino a quando il PC resta visibile, se a tempo.
    pub seen_until: Option<Instant>,
    drop: DropKind,
    dropping: bool,
    over: Option<usize>,
    files_at: Spring,
    clips_at: Spring,
    hover: Option<Action>,
    pub pinned: bool,

    w: Spring,
    h: Spring,
    y: Spring,
    segment: Spring,
    tab: Spring,
    levels: Spring,
    morph: Spring,
    from: [Dot; FIELD_N],
    to: [Dot; FIELD_N],

    pub buds: Buds,
    level: Anc,
    pub media: Media,
    pub volume: f32,
    /// Il mouse è sul notch; si sta scrivendo un nome.
    inside: bool,
    typing: bool,
    pub timer: Timers,
    calendar: Calendar,
    /// Data di oggi, come numero di giorni.
    pub today: i32,
    /// Quanto è acceso il calendario nell'intestazione.
    day: Spring,
    pub mixer: Mixer,
    /// Lo stesso per i volumi.
    mix: Spring,
    /// Il timer è appena finito: tocca al suono.
    pub ring: bool,
    start: Instant,
    last_tick: Instant,
    clock: (u16, u16),
    shown: [i64; 4],
    pub dirty: bool,
}

/// Scheda, nome, larghezza nelle due lingue, funzione che la accende.
const TABS: [(View, Text, [f32; 2], usize); 5] = [
    (View::Buds, ["Cuffie", "Earbuds"], [54.0, 64.0], settings::BUDS),
    (View::Music, ["Musica", "Music"], [60.0, 52.0], settings::MUSIC),
    (View::Files, ["File", "Files"], [42.0, 46.0], settings::FILES),
    (View::Clip, ["Appunti", "Clipboard"], [68.0, 76.0], settings::CLIP),
    (View::Timer, ["Timer", "Timer"], [52.0, 52.0], settings::TIMER),
];
const GEAR: Rect = rect(362.0, 13.0, 32.0, 28.0);
const SPEAKER: Rect = rect(327.0, 13.0, 32.0, 28.0);
const CLOCK: Rect = rect(402.0, 14.0, 72.0, 26.0);
/// Elementi visibili insieme in File e in Appunti.
const SHOWN: usize = 4;
const FILES_SEND: Rect = rect(326.0, 160.0, 138.0, 36.0);
const FILES_CLEAR: Rect = rect(242.0, 160.0, 76.0, 36.0);
const REFUSE: Rect = rect(288.0, 15.0, 82.0, 36.0);
const ACCEPT: Rect = rect(378.0, 15.0, 88.0, 36.0);
const PHONES: usize = 3;
const CLIPS_CLEAR: Rect = rect(388.0, 208.0, 76.0, 36.0);

const I_FOLDER: [&str; 7] =
    ["####.....", "#...#####", "#.......#", "#.......#", "#.......#", "#.......#", "#########"];
const I_IMAGE: [&str; 7] =
    [".........", "......##.", "......##.", "..#......", ".###..#..", "#####.##.", "#########"];
const I_DOC: [&str; 7] = ["######...", "#....##..", "#.##..##.", "#......#.", "#.####.#.", "#......#.", "########."];
const I_ZIP: [&str; 7] = ["###.####.", "#..#...#.", "#.#....#.", "#..#...#.", "#.#....#.", "#..#...#.", "########."];
const I_AUDIO: [&str; 7] = ["...####", "...#..#", "...#..#", "...#..#", ".###.##", "####.##", ".##...."];
const I_VIDEO: [&str; 7] = ["##.....", "####...", "######.", "#######", "######.", "####...", "##....."];
const I_DOWN: [&str; 7] = ["...#...", "...#...", ".#.#.#.", "..###..", "...#...", ".......", "#######"];
const I_LINK: [&str; 7] = [".###...", "#...#..", "#..##..", ".#.#.#.", "..##..#", "..#...#", "...###."];
const I_PHONE: [&str; 7] = ["#####", "#...#", "#...#", "#...#", "#...#", "#.#.#", "#####"];
const I_WORLD: [&str; 7] = [".#####.", "#..#..#", "#######", "#..#..#", "#######", "#..#..#", ".#####."];
const I_TEXT: [&str; 5] = ["#####", "..#..", "..#..", "..#..", "..#.."];
pub const I_PIN: [&str; 6] = [".###.", ".###.", ".###.", "#####", "..#..", "..#.."];
pub const I_CLOSE: [&str; 5] = ["#...#", ".#.#.", "..#..", ".#.#.", "#...#"];
const I_PLAY: [&str; 5] = ["#...", "###.", "####", "###.", "#..."];

fn tile(slot: f32) -> Rect {
    rect(16.0 + slot * 114.0, 56.0, 106.0, 68.0)
}

fn line(slot: f32) -> Rect {
    rect(16.0, 54.0 + slot * 36.0, 448.0, 36.0)
}

fn phone_row(i: usize) -> Rect {
    rect(172.0, 82.0 + i as f32 * 38.0, 292.0, 34.0)
}

fn zone(i: usize, n: usize) -> Rect {
    let w = (448.0 - 10.0 * (n as f32 - 1.0)) / n as f32;
    rect(16.0 + i as f32 * (w + 10.0), 16.0, w, 124.0)
}
const SEGMENTS: [(Noise, Text); 3] =
    [(Noise::Off, ["Off", "Off"]), (Noise::Transparency, ["Trasparenza", "Transparency"]), (Noise::Cancelling, ["Riduzione", "Noise cancelling"])];
const LEVELS: [(Anc, Text); 4] =
    [(Anc::Low, ["Bassa", "Low"]), (Anc::Mid, ["Media", "Medium"]), (Anc::High, ["Alta", "High"]), (Anc::Adaptive, ["Adattiva", "Adaptive"])];
const SEGMENT: Rect = rect(16.0, 138.0, 448.0, 36.0);
const CONNECT: Rect = rect(360.0, 56.0, 104.0, 40.0);
const BUTTONS: [(Action, Rect); 3] = [
    (Action::Previous, rect(328.0, 68.0, 40.0, 40.0)),
    (Action::Toggle, rect(376.0, 68.0, 40.0, 40.0)),
    (Action::Next, rect(424.0, 68.0, 40.0, 40.0)),
];
const SEEK: Rect = rect(76.0, 134.0, 340.0, 18.0);
const VOLUME: Rect = rect(76.0, 164.0, 340.0, 18.0);

fn noise(a: Anc) -> Noise {
    match a {
        Anc::Off => Noise::Off,
        Anc::Transparency => Noise::Transparency,
        _ => Noise::Cancelling,
    }
}

fn minutes(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

impl App {
    pub fn new(now: Instant, clock: (u16, u16), set: Settings) -> Self {
        let timer = Timers::new(set.timer, set.accent);
        let f = dots::field(Noise::Off);
        Self {
            view: View::Idle,
            old: View::Idle,
            since: now,
            last_panel: View::Buds,
            cover: Cover::Free,
            peek: false,
            leave_at: None,
            toast: None,
            tint: None,
            inside: false,
            typing: false,
            open_at: None,
            set,
            files: Vec::new(),
            clips: Vec::new(),
            video: None,
            talk: None,
            refused: false,
            sending: Vec::new(),
            phones: Vec::new(),
            qr: None,
            qr_rows: Vec::new(),
            seen_until: None,
            drop: DropKind::Files,
            dropping: false,
            over: None,
            files_at: Spring::new(0.0),
            clips_at: Spring::new(0.0),
            hover: None,
            pinned: false,
            w: Spring::new(84.0),
            h: Spring::new(32.0),
            y: Spring::new(TOP),
            segment: Spring::new(0.0),
            tab: Spring::new(0.0),
            levels: Spring::new(0.0),
            morph: Spring::new(1.0),
            from: f,
            to: f,
            buds: Buds::default(),
            level: Anc::High,
            media: Media::default(),
            volume: 0.0,
            timer,
            calendar: Calendar::new(0),
            today: 0,
            day: Spring::new(0.0),
            mixer: Mixer::new(),
            mix: Spring::new(0.0),
            ring: false,
            start: now,
            last_tick: now,
            clock,
            shown: [0; 4],
            dirty: true,
        }
    }

    // ---- Stato ----

    fn connected(&self) -> bool {
        self.buds.link == Link::Connected
    }

    /// Solo le scelte che queste cuffie hanno.
    fn segments(&self) -> Vec<(Noise, Text)> {
        SEGMENTS.into_iter().filter(|s| self.buds.noise.iter().any(|a| noise(*a) == s.0)).collect()
    }

    fn levels(&self) -> Vec<(Anc, Text)> {
        LEVELS.into_iter().filter(|l| self.buds.levels.contains(&l.0)).collect()
    }

    fn resting(&self) -> View {
        match self.cover {
            Cover::Fullscreen => View::Gone,
            _ if matches!(self.talk, Some(Talk::Ask { .. } | Talk::Watch(_))) => View::Ask,
            _ if self.talk.is_some() => View::Moving,
            // Al primo avvio si sceglie la lingua, prima di ogni altra cosa.
            _ if self.set.lang.is_none() => View::Ask,
            Cover::Maximized if !self.peek => View::Hidden,
            _ if self.video.is_some() => View::Video,
            _ if self.media.playing => View::Mini,
            _ => View::Idle,
        }
    }

    fn size(&self, v: View) -> (f32, f32) {
        match v {
            View::Gone => (72.0, 0.0),
            View::Hidden => (72.0, 4.0),
            View::Idle => {
                let long = self.timer.next_end(self.last_tick).is_some_and(|s| s >= 6000);
                let base = if self.buds.lowest().is_some() { 156.0 } else { 92.0 };
                (base + self.marks_width() + if long { 12.6 } else { 0.0 }, 32.0)
            }
            View::Mini | View::Video => (264.0, 32.0),
            View::Files => (PANEL, 212.0),
            View::Clip => (PANEL, 260.0),
            View::Drop => (PANEL, 156.0),
            View::Send => (PANEL, 210.0),
            View::Ask => (PANEL, 66.0),
            View::Moving if matches!(self.talk, Some(Talk::Waiting { .. })) => (320.0, 40.0),
            View::Moving => (264.0, 32.0),
            View::Toast => (248.0, 40.0),
            View::Buds if !self.connected() => (PANEL, 112.0),
            View::Buds if self.buds.noise.is_empty() => (PANEL, 138.0),
            View::Buds if !self.buds.levels.is_empty() && self.buds.anc.map(noise) == Some(Noise::Cancelling) => (PANEL, 230.0),
            View::Buds => (PANEL, 190.0),
            View::Music => (PANEL, 196.0),
            View::Timer => (PANEL, self.timer.height()),
            View::Calendar => (PANEL, calendar::HEIGHT),
            View::Mixer => (PANEL, self.mixer.height()),
        }
    }

    /// Spazio per i punti dei timer nel notch chiuso.
    fn marks_width(&self) -> f32 {
        match self.timer.count() {
            0 => 0.0,
            n => n as f32 * 9.0 + 6.0,
        }
    }

    fn go(&mut self, v: View, now: Instant) {
        if v != self.view {
            self.old = self.view;
            self.since = now;
            self.view = v;
            self.hover = None;
            self.open_at = None;
        }
        if v.is_panel() {
            self.day.target = (v == View::Calendar) as u8 as f32;
            self.mix.target = (v == View::Mixer) as u8 as f32;
            // Calendario e volumi non sono schede: chiudendoli si torna a quella di prima.
            if !matches!(v, View::Calendar | View::Mixer) {
                let v = if v == View::Send { View::Files } else { v };
                self.last_panel = v;
                self.tab.target = self.tabs().iter().position(|t| t.0 == v).unwrap_or(0) as f32;
            }
            if !self.old.is_panel() && self.since == now {
                self.tab.snap();
                self.day.snap();
                self.mix.snap();
            }
        }
        let (w, h) = self.size(v);
        self.w.target = w;
        self.h.target = h;
        self.y.target = if matches!(v, View::Gone | View::Hidden) { 0.0 } else { TOP };
        self.dirty = true;
    }

    /// Torna allo stato giusto, senza chiudere un pannello aperto.
    fn refresh(&mut self, now: Instant) {
        let v = if self.cover == Cover::Fullscreen {
            View::Gone
        } else if self.dropping {
            View::Drop
        } else if self.resting() == View::Ask {
            View::Ask
        } else if self.view.is_panel() {
            self.view
        } else if self.toast.is_some() {
            View::Toast
        } else {
            self.resting()
        };
        self.go(v, now);
    }

    pub fn set_cover(&mut self, c: Cover, now: Instant) {
        if c != self.cover {
            self.cover = c;
            self.peek = false;
            self.refresh(now);
        }
    }

    pub fn set_media(&mut self, m: Media, now: Instant) {
        self.media = m;
        self.refresh(now);
    }

    pub fn set_buds(&mut self, b: Buds, now: Instant) {
        let was = self.connected();
        let old = std::mem::replace(&mut self.buds, b);
        let other = self.buds.noise != old.noise;
        if (other || self.buds.anc != old.anc)
            && let Some(a) = self.buds.anc
        {
            self.show_noise(a, now, was && !other);
        }
        if self.connected() && !was && !self.view.is_panel() {
            self.toast = Some((format!("{} {}", self.buds.name, tr(["collegate", "connected"])), None, now + TOAST));
            self.tint = None;
        }
        self.refresh(now);
    }

    fn show_noise(&mut self, a: Anc, _now: Instant, animate: bool) {
        let n = noise(a);
        let leveled = n == Noise::Cancelling && !self.buds.levels.is_empty();
        if leveled {
            self.level = a;
        }
        // Riparte da ciò che si vede, anche a metà di un'altra trasformazione.
        self.from = std::array::from_fn(|i| self.field_dot(i));
        self.to = dots::field(n);
        self.morph = Spring::new(0.0);
        self.morph.target = 1.0;
        self.segment.target = self.segments().iter().position(|s| s.0 == n).unwrap_or(0) as f32;
        self.levels.target = leveled as u8 as f32;
        if !animate {
            self.morph.snap();
            self.segment.snap();
            self.levels.snap();
        }
    }

    fn field_dot(&self, i: usize) -> Dot {
        let (a, b, t) = (self.from[i], self.to[i], self.morph.x);
        Dot { size: (a.size + (b.size - a.size) * t).max(0.5), light: a.light + (b.light - a.light) * t }
    }

    // ---- Tempo ----

    /// La durata scelta, quando è ora di ricordarla: non a ogni scatto della rotella.
    pub fn chosen_time(&self, closing: bool) -> Option<u32> {
        let n = self.timer.length();
        (n != self.set.timer && (closing || self.view != View::Timer || self.timer.mode() != timer::Mode::Pick)).then_some(n)
    }

    fn over_timer(&self) -> Option<Touch> {
        if let Some(Action::Timer(t)) = self.hover { Some(t) } else { None }
    }

    fn over_mixer(&self) -> Option<mixer::Touch> {
        if let Some(Action::Mix(t)) = self.hover { Some(t) } else { None }
    }

    /// Volume generale di Windows.
    pub fn set_volume(&mut self, x: f32, mute: bool, now: Instant) {
        self.volume = if mute { 0.0 } else { x };
        self.mixer.set_pc(x, mute, now);
        self.dirty |= matches!(self.view, View::Music | View::Mixer);
    }

    /// Fa scattare ciò che è scaduto e segna se serve ridisegnare.
    pub fn tick(&mut self, now: Instant, clock: (u16, u16)) {
        self.clock = clock;
        self.last_tick = now;
        for f in self.timer.expired(now) {
            self.ring = true;
            let (text, right) = if f.name.is_empty() {
                (tr(["Timer finito", "Time's up"]).into(), minutes(f.length as f64))
            } else {
                (format!("{}: {}", f.name, tr(["finito", "done"])), String::new())
            };
            self.toast = Some((text, Some(right), now + TOAST * 2));
            self.tint = Some(f.color);
            self.refresh(now);
        }
        if self.toast.as_ref().is_some_and(|t| now >= t.2) {
            self.toast = None;
            self.tint = None;
            self.refresh(now);
        }
        if self.open_at.is_some_and(|t| now >= t) {
            self.open(now);
        }
        if self.leave_at.is_some_and(|t| now >= t) {
            self.leave_at = None;
            self.peek = false;
            let v = if self.toast.is_some() && self.cover != Cover::Fullscreen { View::Toast } else { self.resting() };
            self.go(v, now);
        }
        self.timer.aim(now, self.view == View::Timer, self.over_timer());
        self.mixer.aim(self.view == View::Mixer, self.over_mixer());
        self.dirty |= self.calendar.aim(self.today, self.view == View::Calendar);
        // Finito di scrivere con il mouse altrove: il notch si richiude.
        let typing = self.timer.editing();
        if self.typing && !typing && !self.inside && self.view.is_panel() && !self.pinned {
            self.leave_at = Some(now + LEAVE);
        }
        self.typing = typing;
        // I timer cambiano numero e altezza anche da soli.
        if self.size(self.view) != (self.w.target, self.h.target) {
            self.go(self.view, now);
        }
        let shown = self.shown_now(now);
        if shown != self.shown {
            self.shown = shown;
            self.dirty = true;
        }
    }

    /// I valori legati al tempo che si vedono in questo momento.
    fn shown_now(&self, now: Instant) -> [i64; 4] {
        let hidden = matches!(self.view, View::Gone | View::Hidden);
        [
            if hidden { -1 } else { self.clock.0 as i64 * 60 + self.clock.1 as i64 },
            if matches!(self.view, View::Timer | View::Idle) { self.timer.stamp(now, self.view == View::Timer) } else { -1 },
            if self.view == View::Music { self.media.now() as i64 } else { -1 },
            if self.view == View::Mini { self.eq_frame(now) as i64 } else { -1 },
        ]
    }

    fn eq_frame(&self, now: Instant) -> u32 {
        (now.duration_since(self.start).as_secs_f32() / EQ_STEP) as u32
    }

    /// Fra quanto serve svegliarsi. Da fermo: al prossimo minuto.
    pub fn sleep(&self, now: Instant, to_next_minute: Duration) -> Duration {
        let mut d = to_next_minute;
        for t in [self.leave_at, self.open_at, self.seen_until, self.toast.as_ref().map(|t| t.2)].into_iter().flatten() {
            d = d.min(t.saturating_duration_since(now));
        }
        if let Some(t) = self.timer.sleep(now, self.view == View::Timer, self.view == View::Idle) {
            d = d.min(t);
        }
        if self.view == View::Music && self.media.playing {
            d = d.min(Duration::from_secs_f64(1.0 - self.media.now().fract() + 0.005));
        }
        if self.view == View::Mini {
            let t = now.duration_since(self.start).as_secs_f32();
            d = d.min(Duration::from_secs_f32(EQ_STEP - t % EQ_STEP + 0.002));
        }
        d
    }

    // ---- Movimento ----

    fn springs(&mut self) -> [(&mut Spring, f32); 11] {
        [
            (&mut self.w, 0.2),
            (&mut self.h, 0.1),
            (&mut self.y, 0.05),
            (&mut self.segment, 0.001),
            (&mut self.tab, 0.001),
            (&mut self.levels, 0.005),
            (&mut self.morph, 0.005),
            (&mut self.files_at, 0.002),
            (&mut self.clips_at, 0.002),
            (&mut self.day, 0.004),
            (&mut self.mix, 0.004),
        ]
    }

    pub fn step(&mut self, dt: f32) {
        for (s, eps) in self.springs() {
            s.step(dt, eps);
        }
        self.timer.step(dt);
        self.calendar.step(dt);
        self.mixer.step(dt);
    }

    pub fn snap(&mut self) {
        for (s, _) in self.springs() {
            s.snap();
        }
        self.timer.snap();
        self.calendar.snap();
        self.mixer.snap();
        self.since = self.since.checked_sub(Duration::from_secs(1)).unwrap_or(self.since);
    }

    pub fn moving(&self, now: Instant) -> bool {
        now.duration_since(self.since).as_secs_f32() < 0.25
            || [&self.w, &self.h, &self.y, &self.segment, &self.tab, &self.levels, &self.morph]
                .into_iter()
                .chain([&self.files_at, &self.clips_at, &self.day, &self.mix])
                .any(|s| !s.settled())
            || self.timer.moving()
            || self.calendar.moving()
            || self.mixer.moving()
    }

    /// Bordo sinistro di una sagoma larga `w`, secondo la posizione scelta.
    fn left(&self, w: f32) -> f32 {
        match self.set.pos {
            0 => 16.0,
            2 => CANVAS.0 - 16.0 - w,
            _ => (CANVAS.0 - w) / 2.0,
        }
    }

    /// Il notch com'è ora.
    fn body(&self) -> Rect {
        let (w, h) = (self.w.x.max(0.0), self.h.x.max(0.0));
        rect(self.left(w), self.y.x, w, h)
    }

    /// Zona che riceve il mouse: fuori da qui i clic vanno alla finestra sotto.
    pub fn area(&self, moving: bool) -> Rect {
        let (w, h) = (self.w.target, self.h.target);
        if self.view == View::Gone && !moving {
            return rect(0.0, 0.0, 0.0, 0.0);
        }
        let mut b = rect(self.left(w), self.y.target, w, h);
        if moving {
            let n = self.body();
            let right = (b.x + b.w).max(n.x + n.w) + 6.0;
            let bottom = (b.y + b.h).max(n.y + n.h) + 6.0;
            b.x = b.x.min(n.x) - 6.0;
            b.y = b.y.min(n.y) - 2.0;
            b.w = right - b.x;
            b.h = bottom - b.y;
        }
        if self.view == View::Hidden {
            b = rect(b.x - 24.0, 0.0, b.w + 48.0, b.h.max(6.0));
        }
        // Con una finestra ingrandita si arriva dal bordo: niente vuoto sopra il notch.
        if self.peek || b.y < 0.0 {
            b.h += b.y;
            b.y = 0.0;
        }
        b
    }

    // ---- Mouse ----

    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        (x - self.left(self.size(self.view).0), y - self.y.target)
    }

    fn hit(&self, x: f32, y: f32) -> Option<Action> {
        let (x, y) = self.local(x, y);
        if !self.view.is_panel() {
            return match self.view {
                View::Video if x < 206.0 => Some(Action::ShowVideo),
                View::Ask if ACCEPT.has(x, y) => Some(Action::Accept),
                View::Ask if REFUSE.has(x, y) => Some(Action::Refuse),
                View::Moving if x > self.size(View::Moving).0 - 34.0 => Some(Action::Stop),
                View::Moving => Some(Action::Open),
                View::Idle | View::Mini | View::Toast | View::Video => Some(Action::Open),
                _ => None,
            };
        }
        if GEAR.has(x, y) {
            return Some(Action::Settings);
        }
        if SPEAKER.has(x, y) {
            return Some(Action::Speaker);
        }
        if CLOCK.has(x, y) {
            return Some(Action::Clock);
        }
        if let Some(t) = self.tabs().iter().find(|t| rect(t.2, 10.0, t.3, 34.0).has(x, y)) {
            return Some(Action::Tab(t.0));
        }
        match self.view {
            View::Buds if !self.connected() => {
                (CONNECT.has(x, y) && self.buds.link != Link::Connecting).then_some(Action::Connect)
            }
            View::Buds => {
                if !(SEGMENT.x..SEGMENT.x + SEGMENT.w).contains(&x) {
                    return None;
                }
                let cell = |n: usize| (((x - SEGMENT.x) / SEGMENT.w * n as f32) as usize).min(n.saturating_sub(1));
                if SEGMENT.has(x, y) {
                    let s = self.segments();
                    return s.get(cell(s.len())).map(|s| Action::Noise(s.0));
                }
                let l = self.levels();
                (self.levels.target > 0.5 && y >= 182.0).then(|| l.get(cell(l.len())).map(|l| Action::Level(l.0)))?
            }
            View::Music => BUTTONS
                .iter()
                .find(|b| b.1.has(x, y))
                .map(|b| b.0)
                .or(SEEK.has(x, y).then_some(Action::Seek))
                .or(VOLUME.has(x, y).then_some(Action::Volume)),
            View::Timer => self.timer.hit(x, y).map(Action::Timer),
            View::Calendar => self.calendar.hit(x, y).map(Action::Day),
            View::Mixer => self.mixer.hit(x, y).map(Action::Mix),
            View::Files => {
                let n = self.files.len();
                if n > 0 && FILES_SEND.has(x, y) {
                    return Some(Action::SendAll);
                }
                if n > 0 && FILES_CLEAR.has(x, y) {
                    return Some(Action::FilesClear);
                }
                let first = self.files_at.target as usize;
                (first..n.min(first + SHOWN)).find_map(|i| {
                    let r = tile((i - first) as f32);
                    if rect(r.x + r.w - 28.0, r.y, 28.0, 28.0).has(x, y) {
                        return Some(Action::FileRemove(i));
                    }
                    rect(r.x, r.y, r.w, 92.0).has(x, y).then_some(Action::File(i))
                })
            }
            View::Send => (0..self.phones.len().min(PHONES)).find(|i| phone_row(*i).has(x, y)).map(Action::Phone),
            View::Clip => {
                if self.clips.iter().any(|c| !c.pinned) && CLIPS_CLEAR.has(x, y) {
                    return Some(Action::ClipClear);
                }
                let first = self.clips_at.target as usize;
                (first..self.clips.len().min(first + SHOWN)).find(|i| line((i - first) as f32).has(x, y)).map(|i| {
                    if x >= 430.0 {
                        Action::ClipPin(i)
                    } else if x >= 356.0 && self.clip_video(i).is_some() {
                        Action::ClipWatch(i)
                    } else {
                        Action::Clip(i)
                    }
                })
            }
            _ => None,
        }
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, now: Instant) {
        self.leave_at = None;
        self.inside = true;
        if self.view == View::Hidden {
            self.peek = true;
            self.refresh(now);
        }
        let closed = matches!(self.view, View::Idle | View::Mini | View::Video);
        if closed && self.set.hover == 1 && self.open_at.is_none() {
            self.open_at = Some(now + HOVER);
        }
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            self.dirty = true;
        }
    }

    /// Righello del timer o un volume: il mouse lo sta tenendo.
    pub fn dragging(&self) -> bool {
        self.timer.dragging() || self.mixer.dragging()
    }

    /// Lascia andare ciò che si stava trascinando.
    pub fn release(&mut self, now: Instant) {
        self.timer.release(now);
        self.mixer.release();
    }

    /// Ciò che si trascina segue il mouse anche fuori dal notch.
    pub fn drag_move(&mut self, x: f32, now: Instant) {
        self.leave_at = None;
        let x = self.local(x, 0.0).0;
        if self.mixer.dragging() { self.mixer.drag(x, now) } else { self.timer.drag(x, now) }
        self.dirty = true;
    }

    pub fn drag_up(&mut self, x: f32, y: f32, now: Instant) {
        self.release(now);
        self.dirty = true;
        if self.area(false).has(x, y) {
            self.mouse_move(x, y, now);
        } else {
            self.mouse_leave(now);
        }
    }

    pub fn mouse_leave(&mut self, now: Instant) {
        if self.dragging() {
            return;
        }
        self.inside = false;
        self.open_at = None;
        if self.hover.take().is_some() {
            self.dirty = true;
        }
        if !self.pinned && !self.timer.editing() && (self.view.is_panel() || self.peek) {
            // Mentre si prende il telefono in mano il mouse va altrove: il codice deve restare.
            self.leave_at = Some(now + if self.view == View::Send { SENDING } else { LEAVE });
        }
    }

    pub fn volume_at(&self, x: f32) -> f32 {
        ((self.local(x, 0.0).0 - VOLUME.x) / (VOLUME.w - 4.0)).clamp(0.0, 1.0)
    }

    pub fn click(&mut self, x: f32, y: f32, now: Instant) -> Option<(Action, Option<Effect>)> {
        let a = self.hit(x, y)?;
        self.dirty = true;
        let effect = match a {
            Action::Open => {
                if self.open(now) { None } else { Some(Effect::Settings) }
            }
            Action::Settings => {
                self.go(self.resting(), now);
                Some(Effect::Settings)
            }
            Action::ShowVideo => Some(Effect::ShowVideo),
            // Il clic su un file si decide al rilascio: potrebbe essere un trascinamento.
            Action::File(_) => None,
            Action::FileRemove(i) => {
                if i < self.files.len() {
                    self.files.remove(i);
                }
                self.fit();
                Some(Effect::SaveFiles)
            }
            Action::FilesClear => {
                self.files.clear();
                self.fit();
                Some(Effect::SaveFiles)
            }
            Action::Clip(i) => self.clips.get(i).map(|c| c.data.clone()).map(|d| {
                self.notice(tr(["Copiato", "Copied"]), now);
                Effect::Copy(d)
            }),
            Action::ClipPin(i) => self.clips.get_mut(i).map(|c| {
                c.pinned = !c.pinned;
                Effect::SaveClips
            }),
            Action::ClipWatch(i) => self.clip_video(i).map(|v| {
                self.go(self.resting(), now);
                Effect::Watch(v)
            }),
            Action::ClipClear => {
                self.clips.retain(|c| c.pinned);
                self.fit();
                None
            }
            Action::SendAll => {
                self.choose_phone(self.files.clone(), now);
                None
            }
            Action::Phone(i) => self.phones.get(i).cloned().map(Effect::Send),
            Action::Accept | Action::Refuse if self.talk.is_none() => {
                self.set.lang.is_none().then_some(Effect::Language((a == Action::Accept) as usize))
            }
            Action::Accept | Action::Refuse => {
                let yes = a == Action::Accept;
                self.refused = !yes;
                let (next, effect) = match self.talk.take() {
                    Some(Talk::Ask { reply, .. }) if yes => {
                        let _ = reply.send(Reply::Accept);
                        (Some(Talk::Moving { percent: 0, reply }), None)
                    }
                    Some(Talk::Ask { reply, .. }) => {
                        let _ = reply.send(Reply::Refuse);
                        (None, None)
                    }
                    Some(Talk::Watch(v)) if yes => (None, Some(Effect::Watch(v))),
                    _ => (None, None),
                };
                self.set_talk(next, now);
                effect
            }
            Action::Stop => {
                if let Some(Talk::Waiting { reply, .. } | Talk::Moving { reply, .. }) = &self.talk {
                    let _ = reply.send(Reply::Cancel);
                }
                None
            }
            Action::Tab(v) => {
                self.go(v, now);
                None
            }
            Action::Speaker if self.view != View::Mixer => {
                self.go(View::Mixer, now);
                None
            }
            Action::Mix(t) => {
                self.mixer.press(t, self.local(x, 0.0).0, now);
                None
            }
            Action::Clock if self.view != View::Calendar => {
                self.go(View::Calendar, now);
                None
            }
            Action::Clock | Action::Speaker => {
                self.open(now);
                None
            }
            Action::Day(t) => {
                self.calendar.press(t);
                // Sotto il mouse ora c'è altro.
                self.hover = None;
                None
            }
            Action::Noise(n) => Some(match n {
                Noise::Off => Anc::Off,
                Noise::Transparency => Anc::Transparency,
                Noise::Cancelling if self.buds.levels.contains(&self.level) => self.level,
                Noise::Cancelling => Anc::High,
            })
            .map(|m| self.choose(m, now)),
            Action::Level(m) => Some(self.choose(m, now)),
            Action::Connect if self.buds.link == Link::NotPaired => Some(Effect::Pair),
            Action::Connect => Some(Effect::Buds(buds::Command::Connect)),
            Action::Previous => Some(Effect::Media(media::Command::Previous)),
            Action::Toggle => Some(Effect::Media(media::Command::Toggle)),
            Action::Next => Some(Effect::Media(media::Command::Next)),
            Action::Seek if self.media.duration > 0.0 => {
                let t = ((self.local(x, 0.0).0 - SEEK.x) / SEEK.w).clamp(0.0, 1.0) as f64 * self.media.duration;
                Some(Effect::Media(media::Command::Seek(t)))
            }
            Action::Seek => None,
            Action::Volume => Some(Effect::Volume(self.volume_at(x))),
            Action::Timer(t) => {
                self.timer.press(t, self.local(x, 0.0).0, now);
                // Scelta e conto hanno altezze diverse.
                self.go(View::Timer, now);
                None
            }
        };
        Some((a, effect))
    }

    /// Mostra subito la scelta; la conferma arriva poi dalle cuffie.
    fn choose(&mut self, m: Anc, now: Instant) -> Effect {
        if self.buds.anc != Some(m) {
            self.show_noise(m, now, true);
            self.buds.anc = Some(m);
            self.refresh(now);
        }
        Effect::Buds(buds::Command::SetAnc(m))
    }

    fn tabs(&self) -> Vec<(View, &'static str, f32, f32)> {
        let mut x = 16.0;
        let on = TABS.into_iter().filter(|t| self.set.on[t.3]);
        on.map(|(v, name, w, _)| {
            let w = w[lang::now()];
            x += w + 3.0;
            (v, tr(name), x - w - 3.0, w)
        })
        .collect()
    }

    /// Apre il pannello più utile; `false` se tutte le schede sono spente.
    fn open(&mut self, now: Instant) -> bool {
        self.toast = None;
        let want = match self.view {
            View::Mini => View::Music,
            // Da calendario e volumi si torna dov'eri.
            View::Calendar | View::Mixer => self.last_panel,
            _ if self.timer.calls() => View::Timer,
            _ => self.last_panel,
        };
        let tabs = self.tabs();
        let v = tabs.iter().find(|t| t.0 == want).or(tabs.first()).map(|t| t.0);
        if let Some(v) = v {
            self.go(v, now);
        }
        v.is_some()
    }

    /// Applica le preferenze appena cambiate.
    pub fn set_settings(&mut self, s: Settings, now: Instant) {
        self.set = s;
        if !self.set.on[settings::BUDS] {
            self.buds = Buds::default();
        }
        if !self.set.on[settings::MUSIC] {
            self.media = Media::default();
        }
        if !self.set.on[settings::CLIP] {
            self.clips.clear();
        }
        if !self.set.on[settings::TIMER] {
            self.timer.clear();
        }
        self.fit();
        if self.view.is_panel() {
            let v = self.resting();
            self.go(v, now);
        }
        self.refresh(now);
        self.dirty = true;
    }

    /// Mostra un breve avviso.
    pub fn notice(&mut self, text: &str, now: Instant) {
        if self.cover != Cover::Fullscreen {
            self.toast = Some((text.into(), Some(String::new()), now + TOAST * 2 / 3));
            self.tint = None;
            self.go(View::Toast, now);
        }
    }

    // ---- Telefono ----

    /// Cambia ciò che è in ballo; una domanda si vede sempre, anche sopra un pannello.
    pub fn set_talk(&mut self, t: Option<Talk>, now: Instant) {
        self.talk = t;
        self.toast = None;
        let v = if self.view.is_panel() && self.talk.is_none() { self.view } else { self.resting() };
        self.go(v, now);
    }

    pub fn progress(&mut self, p: u8, now: Instant) {
        if let Some(Talk::Moving { percent, .. }) = &mut self.talk {
            *percent = p;
            self.dirty |= self.view == View::Moving;
        } else if let Some(Talk::Waiting { reply, .. }) = self.talk.take() {
            self.talk = Some(Talk::Moving { percent: p, reply });
            self.refresh(now);
        }
    }

    /// Lo scambio è finito, bene o male.
    pub fn talk_over(&mut self, text: &str, refused: bool, now: Instant) {
        let quiet = refused && std::mem::take(&mut self.refused);
        self.set_talk(None, now);
        if !quiet {
            self.notice(text, now);
        }
    }

    pub fn choose_phone(&mut self, items: Vec<Item>, now: Instant) {
        self.sending = items.into_iter().filter(|i| i.kind != Kind::Folder).collect();
        if self.sending.is_empty() {
            return self.notice(tr(["Le cartelle non si inviano", "Folders can't be sent"]), now);
        }
        self.phones.clear();
        let qr = Qr::new();
        self.qr_rows = qrcodegen::QrCode::encode_text(&qr.url, qrcodegen::QrCodeEcc::Low)
            .map(|c| (0..c.size()).map(|y| (0..c.size()).map(|x| c.get_module(x, y)).collect()).collect())
            .unwrap_or_default();
        self.qr = Some(qr);
        self.go(View::Send, now);
        self.leave_at = Some(now + SENDING);
    }

    pub fn add_phone(&mut self, s: Seen) {
        self.phones.retain(|p| p.id != s.id && p.info.name != s.info.name);
        self.phones.push(s);
        self.dirty |= self.view == View::Send;
    }

    pub fn set_video(&mut self, title: Option<String>, now: Instant) {
        self.video = title;
        self.refresh(now);
        self.dirty = true;
    }

    /// Rimette lo scorrimento dentro i limiti dopo un cambiamento.
    fn fit(&mut self) {
        let max = |n: usize| n.saturating_sub(SHOWN) as f32;
        self.files_at.target = self.files_at.target.min(max(self.files.len()));
        self.clips_at.target = self.clips_at.target.min(max(self.clips.len()));
        self.hover = None;
        self.dirty = true;
    }

    fn clip_video(&self, i: usize) -> Option<link::Video> {
        self.set.on[settings::VIDEO].then(|| link::video(self.clips.get(i)?.text()?))?
    }

    pub fn add_clip(&mut self, d: Data) {
        clip::push(&mut self.clips, d, clip::now());
        self.clips_at.target = 0.0;
        self.clips_at.snap();
        let shown = self.view == View::Clip;
        self.fit();
        self.dirty = shown;
    }

    pub fn add_files(&mut self, paths: Vec<PathBuf>, now: Instant) {
        files::add(&mut self.files, paths);
        self.files_at.target = 0.0;
        self.fit();
        self.go(View::Files, now);
        // Se il mouse non torna sul notch, si richiude da solo.
        self.leave_at = Some(now + TOAST);
    }

    // ---- Trascinamento ----

    fn zones(&self) -> Vec<Zone> {
        let (video, clip) = (self.set.on[settings::VIDEO], self.set.on[settings::CLIP]);
        match self.drop {
            DropKind::Files if self.set.on[settings::FILES] => vec![Zone::Keep, Zone::Phone],
            DropKind::Files => Vec::new(),
            DropKind::Video => [(video, Zone::Watch), (clip, Zone::Save)].into_iter().filter(|z| z.0).map(|z| z.1).collect(),
            DropKind::Text => clip.then_some(Zone::Save).into_iter().collect(),
        }
    }

    /// Qualcosa entra trascinato: `false` se qui non serve a nulla.
    pub fn drag_enter(&mut self, k: DropKind, now: Instant) -> bool {
        let old = std::mem::replace(&mut self.drop, k);
        if self.zones().is_empty() || self.cover == Cover::Fullscreen {
            self.drop = old;
            return false;
        }
        self.dropping = true;
        self.leave_at = None;
        self.go(View::Drop, now);
        true
    }

    /// Ogni punto del notch appartiene a una zona: non serve mirare.
    pub fn drag_over(&mut self, x: f32, y: f32) -> bool {
        let n = self.zones().len().max(1);
        let i = (self.local(x, y).0 / PANEL * n as f32).clamp(0.0, n as f32 - 1.0) as usize;
        if self.dropping && self.over != Some(i) {
            self.over = Some(i);
            self.dirty = true;
        }
        self.dropping
    }

    pub fn drag_leave(&mut self, now: Instant) {
        if std::mem::take(&mut self.dropping) {
            self.over = None;
            self.dirty = true;
            self.leave_at = Some(now + LEAVE / 2);
        }
    }

    pub fn drag_end(&mut self, now: Instant) -> Option<Zone> {
        let z = self.zones().get(self.over.take()?).copied();
        self.dropping = false;
        self.refresh(now);
        z
    }

    /// Rotella: scorre gli elenchi, cambia i minuti nel timer fermo e il mese nel calendario, altrove il volume.
    pub fn wheel(&mut self, notches: f32) -> Option<f32> {
        let (at, n) = match self.view {
            View::Files => (&mut self.files_at, self.files.len()),
            View::Clip => (&mut self.clips_at, self.clips.len()),
            _ => return self.wheel_value(notches),
        };
        at.target = (at.target - notches.signum()).clamp(0.0, n.saturating_sub(SHOWN) as f32);
        self.hover = None;
        self.dirty = true;
        None
    }

    fn wheel_value(&mut self, notches: f32) -> Option<f32> {
        if self.view == View::Timer {
            self.timer.wheel(self.over_timer(), notches);
            self.dirty = true;
            return None;
        }
        if self.view == View::Mixer {
            if self.mixer.wheel(self.over_mixer(), notches, self.last_tick) {
                self.hover = None;
            }
            self.dirty = true;
            return None;
        }
        if self.view == View::Calendar {
            self.calendar.wheel(notches);
            self.hover = None;
            self.dirty = true;
            return None;
        }
        let music = self.set.on[settings::MUSIC] && matches!(self.view, View::Music | View::Mini);
        music.then(|| (self.volume + notches * 0.02).clamp(0.0, 1.0))
    }

    // ---- Disegno ----

    pub fn draw(&self, g: &mut Gfx, now: Instant) {
        let b = self.body();
        if b.h < 0.5 {
            return;
        }
        let radius = (b.h / 2.0).min(28.0);
        g.fill(b, radius, bg());
        // Da fermo il contenuto sta già dentro la sagoma: il ritaglio serve solo in movimento.
        let clipped = self.moving(now) && g.clip(b, radius);
        let t = now.duration_since(self.since).as_secs_f32();
        for (v, alpha) in [(self.old, 1.0 - t / 0.09), (self.view, (t - 0.05) / 0.16)] {
            let alpha = alpha.clamp(0.0, 1.0);
            if alpha <= 0.0 || (v == self.old && v == self.view && t < 0.0) {
                continue;
            }
            let (w, h) = self.size(v);
            // Le barre restano centrate nel notch, i pannelli attaccati in alto.
            let dy = if v.is_panel() { 0.0 } else { (b.h - h).clamp(0.0, 40.0) / 2.0 };
            g.origin(self.left(w), b.y + dy);
            // Tra due pannelli l'intestazione resta ferma.
            g.alpha = if v.is_panel() && self.old.is_panel() && self.view.is_panel() { 1.0 } else { alpha };
            if v.is_panel() && (v == self.view || !self.view.is_panel()) {
                self.header(g);
            }
            g.alpha = alpha;
            self.content(g, v, now);
        }
        g.origin(0.0, 0.0);
        g.alpha = 1.0;
        if clipped {
            g.unclip();
        }
    }

    fn time(&self) -> String {
        format!("{:02}:{:02}", self.clock.0, self.clock.1)
    }

    fn lit(&self, a: Action, normal: Color, over: Color) -> Color {
        if self.hover == Some(a) { over } else { normal }
    }

    fn header(&self, g: &mut Gfx) {
        let tabs = self.tabs();
        let Some(last) = tabs.len().checked_sub(1) else { return };
        let p = self.tab.x.clamp(0.0, last as f32);
        let (i, k) = (p.floor() as usize, p.fract());
        let (a, z) = (tabs[i], tabs[(i + 1).min(last)]);
        let [day, mix] = [self.day.x, self.mix.x].map(|v| v.clamp(0.0, 1.0));
        let away = day.max(mix);
        g.fill(rect(a.2 + (z.2 - a.2) * k, 14.0, a.3 + (z.3 - a.3) * k, 26.0), 13.0, bg().mix(surface(), 1.0 - away));
        for (i, (v, name, x, w)) in tabs.into_iter().enumerate() {
            let near = (1.0 - (p - i as f32).abs()).max(0.0) * (1.0 - away);
            let c = self.lit(Action::Tab(v), muted(), fg()).mix(fg(), near);
            g.text(name, rect(x, 14.0, w, 26.0), 12.0, true, Align::Center, c);
        }
        let on = if self.hover == Some(Action::Speaker) { 1.0 } else { mix };
        if on > 0.0 {
            g.fill(SPEAKER, 13.0, bg().mix(surface(), on));
        }
        let icon = if self.mixer.pc_muted() { &mixer::MUTED } else { &mixer::SPEAKER };
        g.icon(icon, SPEAKER.x + 16.0, 27.0, 2.3, fg());
        if self.hover == Some(Action::Settings) {
            g.fill(GEAR, 13.0, surface());
        }
        for (r, knob) in [4, 1, 3].into_iter().enumerate() {
            for i in 0..6 {
                let (size, c) = if i == knob { (4.4, fg()) } else { (1.8, muted()) };
                g.dot(GEAR.x + 9.0 + i as f32 * 2.8, 22.4 + r as f32 * 4.6, size, c);
            }
        }
        let on = if self.hover == Some(Action::Clock) { 1.0 } else { day };
        if on > 0.0 {
            g.fill(CLOCK, 13.0, bg().mix(surface(), on));
        }
        let s = self.time();
        g.digits(&s, 464.0 - g.digits_width(&s, 2.1), 27.0, 2.1, fg());
    }

    fn content(&self, g: &mut Gfx, v: View, now: Instant) {
        match v {
            View::Gone | View::Hidden => {}
            View::Idle => {
                let low = self.buds.lowest();
                let left = self.timer.next_end(now);
                let s = left.map_or_else(|| self.time(), |s| format!("{:02}:{:02}", s / 60, s % 60));
                let x = if low.is_some() { 16.0 } else { 19.7 };
                // Il primo punto, più grande, è del timer di cui si legge il tempo.
                let alpha = g.alpha;
                for (i, (c, going)) in self.timer.marks().into_iter().enumerate() {
                    g.alpha = alpha * if going { 1.0 } else { 0.45 };
                    let size = if i == 0 && left.is_some() { 7.0 } else { 5.0 };
                    g.dot(x + 2.0 + i as f32 * 9.0, 16.0, size, timer::color(c));
                }
                g.alpha = alpha;
                g.digits(&s, x + self.marks_width(), 16.0, 2.1, fg());
                if let Some(p) = low {
                    let c = if p <= 15 { accent() } else { fg() };
                    g.row(self.size(View::Idle).0 - 53.0, 16.0, 5, dots::level(p, 5), 5.0, 8.0, c);
                }
            }
            View::Mini => {
                g.cover(rect(6.0, 6.0, 20.0, 20.0), 6.0);
                g.text(&self.media.title, rect(34.0, 0.0, 178.0, 32.0), 12.0, true, Align::Left, fg());
                let f = self.eq_frame(now);
                for i in 0..5u32 {
                    let r = (f.wrapping_mul(2_654_435_761) ^ i.wrapping_mul(0x9E37_79B9)).wrapping_mul(0x85EB_CA6B);
                    let n = 1 + (r >> 16) % 3;
                    for k in 0..n {
                        g.dot(222.0 + i as f32 * 6.5, 22.0 - k as f32 * 5.5, 3.5, fg());
                    }
                }
            }
            View::Video => {
                g.icon(&I_PLAY, 20.0, 16.0, 2.6, fg());
                let title = self.video.as_deref().unwrap_or_default();
                g.text(title, rect(34.0, 0.0, 164.0, 32.0), 12.0, true, Align::Left, fg());
                let s = self.time();
                g.digits(&s, 248.0 - g.digits_width(&s, 1.6), 16.0, 1.6, muted());
            }
            View::Drop => self.draw_drop(g),
            View::Files => self.draw_files(g),
            View::Send => self.draw_send(g),
            View::Ask => self.draw_ask(g),
            View::Moving => self.draw_moving(g),
            View::Clip => self.draw_clips(g),
            View::Toast => {
                let Some((text, right, _)) = &self.toast else { return };
                let battery = || self.buds.lowest().map(|p| format!("{p}%"));
                let right = right.clone().or_else(battery).unwrap_or_default();
                let w = g.digits_width(&right, 2.1);
                g.dot(19.5, 20.0, 7.0, self.tint.map_or(accent(), timer::color));
                g.text(text, rect(33.0, 0.0, 188.0 - w, 40.0), 13.0, true, Align::Left, fg());
                g.digits(&right, 232.0 - w, 20.0, 2.1, fg());
            }
            View::Buds if self.connected() => self.draw_buds(g),
            View::Buds => self.draw_unlinked(g),
            View::Music => self.draw_music(g),
            View::Timer => self.timer.draw(g, now, self.over_timer()),
            View::Mixer => self.mixer.draw(g, self.over_mixer()),
            View::Calendar => self.calendar.draw(g, if let Some(Action::Day(t)) = self.hover { Some(t) } else { None }),
        }
    }

    fn button(&self, g: &mut Gfx, r: Rect, label: &str, a: Action, main: bool) {
        let c = if main { self.lit(a, fg(), pressed()) } else { self.lit(a, surface(), raised()) };
        g.fill(r, r.h / 2.0, c);
        g.text(label, r, 13.0, true, Align::Center, if main { bg() } else { fg() });
    }

    fn draw_unlinked(&self, g: &mut Gfx) {
        let (title, hint, label) = match self.buds.link {
            Link::NotPaired => (tr(["Cuffie non abbinate", "Earbuds not paired"]), tr(["Abbinale una volta a Windows via Bluetooth", "Pair them once in Windows Bluetooth settings"]), tr(["Abbina", "Pair"])),
            Link::Connecting => (tr(["Collegamento in corso", "Connecting"]), tr(["Tieni le cuffie vicino al PC", "Keep the earbuds near your PC"]), tr(["Attendi", "Wait"])),
            _ => (tr(["Cuffie non collegate", "Earbuds not connected"]), tr(["Accendile o apri la custodia vicino al PC", "Turn them on or open the case near your PC"]), tr(["Collega", "Connect"])),
        };
        g.text(title, rect(22.0, 56.0, 330.0, 20.0), 14.0, true, Align::Left, fg());
        g.text(hint, rect(22.0, 77.0, 330.0, 18.0), 12.0, false, Align::Left, muted());
        self.button(g, CONNECT, label, Action::Connect, self.buds.link != Link::Connecting);
    }

    fn draw_buds(&self, g: &mut Gfx) {
        for i in 0..FIELD_N {
            let d = self.field_dot(i);
            let (x, y) = (27.0 + (i % FIELD_W) as f32 * 9.0, 62.0 + (i / FIELD_W) as f32 * 9.0);
            let me = i == FIELD_N / 2;
            g.dot(x, y, if me { 8.0 } else { d.size }, if me { accent() } else { bg().mix(fg(), d.light) });
        }
        let parts: &[Text] = match self.buds.solo {
            true => &[["Batteria", "Battery"]],
            false => &[["Sinistra", "Left"], ["Destra", "Right"], ["Custodia", "Case"]],
        };
        for (i, name) in parts.iter().enumerate() {
            let x = 290.0 + (i + 3 - parts.len()) as f32 * 60.0;
            let p = self.buds.battery[i];
            let s = p.map_or("--".into(), |p| p.to_string());
            let c = if p.is_some_and(|p| p <= 15) { accent() } else { fg() };
            // Con tre cifre serve un passo più stretto per restare in colonna.
            g.digits(&s, x, 70.0, if s.len() > 2 { 2.4 } else { 3.2 }, c);
            g.row(x, 95.0, 5, p.map_or(0, |p| dots::level(p, 5)), 5.0, 8.0, c);
            g.text(tr(*name), rect(x, 104.0, 60.0, 16.0), 11.0, false, Align::Left, muted());
        }
        let segments = self.segments();
        if segments.is_empty() {
            return;
        }
        let cell = SEGMENT.w / segments.len() as f32;
        g.fill(SEGMENT, 18.0, surface());
        let known = self.buds.anc.is_some();
        if known {
            let x = SEGMENT.x + self.segment.x.clamp(0.0, segments.len() as f32 - 1.0) * cell;
            g.fill(rect(x, SEGMENT.y, cell, SEGMENT.h), 18.0, fg());
        }
        for (i, (n, name)) in segments.into_iter().enumerate() {
            let near = if known { 1.0 - (self.segment.x - i as f32).abs() } else { 0.0 };
            let c = self.lit(Action::Noise(n), fg(), fg().mix(bg(), 0.2)).mix(bg(), near);
            g.text(tr(name), rect(SEGMENT.x + i as f32 * cell, SEGMENT.y, cell, SEGMENT.h), 13.0, true, Align::Center, c);
        }
        let shown = self.levels.x.clamp(0.0, 1.0);
        if shown > 0.01 {
            let base = g.alpha;
            g.alpha = base * shown;
            let levels = self.levels();
            let w = SEGMENT.w / levels.len().max(1) as f32;
            for (i, (a, name)) in levels.into_iter().enumerate() {
                let r = rect(SEGMENT.x + i as f32 * w, 190.0, w, 24.0);
                let on = self.level == a;
                let c = if on { fg() } else { self.lit(Action::Level(a), muted(), fg()) };
                if on {
                    g.dot(r.x + r.w / 2.0 - 22.0, 202.0, 6.0, accent());
                }
                let shift = if on { 8.0 } else { 0.0 };
                g.text(tr(name), rect(r.x + shift, r.y, r.w, r.h), 12.0, true, Align::Center, c);
            }
            g.alpha = base;
        }
    }

    fn draw_music(&self, g: &mut Gfx) {
        let m = &self.media;
        g.cover(rect(16.0, 56.0, 64.0, 64.0), 16.0);
        let title = if !m.active { tr(["Nessuna musica", "No music"]) } else if m.title.is_empty() { tr(["Senza titolo", "Untitled"]) } else { &m.title };
        let artist = if m.active { m.artist.as_str() } else { tr(["Avvia un brano per vederlo qui", "Play a song to see it here"]) };
        g.text(title, rect(94.0, 66.0, 224.0, 23.0), 16.0, true, Align::Left, fg());
        g.text(artist, rect(94.0, 90.0, 224.0, 19.0), 13.0, false, Align::Left, muted());
        const BACK: [&str; 5] = ["#...#", "#..##", "#.###", "#..##", "#...#"];
        const NEXT: [&str; 5] = ["#...#", "##..#", "###.#", "##..#", "#...#"];
        const PAUSE: [&str; 5] = ["##.##"; 5];
        for (a, r) in BUTTONS {
            let main = a == Action::Toggle;
            let c = if main { self.lit(a, fg(), pressed()) } else { self.lit(a, surface(), raised()) };
            g.fill(r, 20.0, c);
            let icon = match a {
                Action::Previous => BACK,
                Action::Next => NEXT,
                _ if m.playing => PAUSE,
                _ => I_PLAY,
            };
            g.icon(&icon, r.x + 20.0, r.y + 20.0, 3.2, if main { bg() } else { fg() });
        }
        let (pos, dur) = (m.now(), m.duration);
        let part = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
        let total = if dur > 0.0 { minutes(dur) } else { "--".into() };
        let volume = format!("{:.0}%", self.volume * 100.0);
        for (r, left, right, k) in [(SEEK, minutes(pos), total, part), (VOLUME, "Volume".into(), volume, self.volume)] {
            g.text(&left, rect(16.0, r.y, 56.0, r.h), 11.0, false, Align::Left, muted());
            g.row(r.x, r.y + 9.0, 40, (k * 40.0).round() as usize, 4.0, 8.6, fg());
            g.text(&right, rect(416.0, r.y, 48.0, r.h), 11.0, false, Align::Right, muted());
        }
    }

    fn draw_drop(&self, g: &mut Gfx) {
        let zones = self.zones();
        for (i, z) in zones.iter().enumerate() {
            let (icon, title, hint) = match z {
                Zone::Keep => (I_DOWN, tr(["Tieni qui", "Keep here"]), tr(["Lo ritrovi nella scheda File", "Find it in the Files tab"])),
                Zone::Phone => (I_PHONE, tr(["Invia al telefono", "Send to phone"]), tr(["Scegli il dispositivo dopo", "Pick the device next"])),
                Zone::Watch => (I_VIDEO, tr(["Guarda il video", "Watch the video"]), tr(["In una finestra sopra le altre", "In a window on top of the others"])),
                Zone::Save => (I_LINK, tr(["Salva negli appunti", "Save to clipboard"]), tr(["Lo ritrovi nella scheda Appunti", "Find it in the Clipboard tab"])),
            };
            let r = zone(i, zones.len());
            let on = self.over == Some(i);
            let (ink, soft) = if on { (bg(), bg().mix(fg(), 0.35)) } else { (fg(), muted()) };
            if on {
                g.fill(r, 18.0, fg());
            } else {
                g.stroke(r, 18.0, 1.8, true, muted());
            }
            g.icon(&icon, r.x + r.w / 2.0, r.y + 38.0, 4.0, ink);
            g.text(title, rect(r.x, r.y + 64.0, r.w, 20.0), 14.0, true, Align::Center, ink);
            g.text(hint, rect(r.x, r.y + 85.0, r.w, 16.0), 11.0, false, Align::Center, soft);
        }
    }

    /// Voci da disegnare con la loro posizione, comprese quelle a metà scorrimento.
    fn visible(at: f32, n: usize) -> impl Iterator<Item = (usize, f32)> {
        let first = at.floor().max(0.0) as usize;
        let last = (at.ceil().max(0.0) as usize + SHOWN).min(n);
        (first..last).map(move |i| (i, i as f32 - at))
    }

    fn draw_files(&self, g: &mut Gfx) {
        let n = self.files.len();
        if n == 0 {
            g.stroke(rect(16.0, 56.0, 448.0, 88.0), 16.0, 1.8, true, dim());
            g.text(tr(["Trascina qui i file che ti servono tra poco", "Drop files here that you'll need soon"]), rect(16.0, 56.0, 448.0, 88.0), 13.0, false, Align::Center, muted());
            g.text(tr(["I file restano dove sono", "Files stay where they are"]), rect(16.0, 160.0, 300.0, 36.0), 12.0, false, Align::Left, muted());
            return;
        }
        let clipped = !self.files_at.settled() && g.clip(rect(16.0, 50.0, 448.0, 104.0), 1.0);
        for (i, slot) in Self::visible(self.files_at.x, n) {
            let (f, r) = (&self.files[i], tile(slot));
            let over = matches!(self.hover, Some(Action::File(h) | Action::FileRemove(h)) if h == i);
            g.fill(r, 16.0, surface());
            let icon = match f.kind {
                Kind::Folder => &I_FOLDER,
                Kind::Image => &I_IMAGE,
                Kind::Video => &I_VIDEO,
                Kind::Audio => &I_AUDIO,
                Kind::Archive => &I_ZIP,
                Kind::Document => &I_DOC,
            };
            g.icon(icon, r.x + r.w / 2.0, r.y + r.h / 2.0, 4.4, fg());
            if over {
                g.stroke(r, 16.0, 1.5, false, fg());
                let x = self.lit(Action::FileRemove(i), muted(), fg());
                g.icon(&I_CLOSE, r.x + r.w - 15.0, r.y + 15.0, 2.0, x);
            }
            let c = if over { fg() } else { muted() };
            g.text(&f.name, rect(r.x + 2.0, r.y + 73.0, r.w - 4.0, 16.0), 11.0, false, Align::Center, c);
        }
        if clipped {
            g.unclip();
        }
        let size = files::human(self.files.iter().map(|f| f.size).sum());
        let mut s = format!("{n} {}, {size}", if n == 1 { "file" } else { tr(["file", "files"]) });
        if n > SHOWN {
            s += tr([". Rotella per scorrere", ". Scroll to see more"]);
        }
        g.text(&s, rect(16.0, 160.0, 220.0, 36.0), 12.0, false, Align::Left, muted());
        self.button(g, FILES_CLEAR, tr(["Svuota", "Clear"]), Action::FilesClear, false);
        self.button(g, FILES_SEND, tr(["Invia al telefono", "Send to phone"]), Action::SendAll, true);
    }

    fn draw_send(&self, g: &mut Gfx) {
        // Sempre nero su bianco e su pixel interi: la fotocamera lo legge al primo colpo.
        let plate = rect(16.0, 54.0, 140.0, 140.0);
        g.fill(plate, 16.0, Color::hex(0xFFFFFF));
        let n = self.qr_rows.len() as f32;
        let m = (122.0 / n.max(1.0) * g.scale).floor() / g.scale;
        let (x, y) = (plate.x + (plate.w - n * m) / 2.0, plate.y + (plate.h - n * m) / 2.0);
        for (r, row) in self.qr_rows.iter().enumerate() {
            let mut c = 0;
            while let Some(on) = row.get(c) {
                let run = row[c..].iter().take_while(|v| *v == on).count();
                if *on {
                    g.fill(rect(x + c as f32 * m, y + r as f32 * m, run as f32 * m, m), 0.0, Color::hex(0));
                }
                c += run;
            }
        }
        let n = self.sending.len();
        let title = if n == 1 { self.sending[0].name.clone() } else { format!("{} {n} {}", tr(["Invia", "Send"]), tr(["file", "files"])) };
        g.text(&title, rect(172.0, 54.0, 292.0, 22.0), 14.0, true, Align::Left, fg());
        let shown = self.phones.len().min(PHONES);
        for (i, p) in self.phones.iter().take(shown).enumerate() {
            let (r, over) = (phone_row(i), self.hover == Some(Action::Phone(i)));
            let ink = if over { bg() } else { fg() };
            g.fill(r, 17.0, if over { fg() } else { surface() });
            g.icon(&I_PHONE, r.x + 20.0, r.y + 17.0, 2.4, ink);
            let name = p.info.name.as_deref().unwrap_or(tr(["Telefono", "Phone"]));
            g.text(name, rect(r.x + 38.0, r.y, r.w - 52.0, r.h), 13.0, true, Align::Left, ink);
        }
        let mut hint = |y: f32, s: &str| g.text(s, rect(172.0, y, 292.0, 18.0), 12.0, false, Align::Left, muted());
        match shown {
            0 => {
                hint(86.0, tr(["Cerco i telefoni vicini", "Looking for nearby phones"]));
                hint(116.0, tr(["Sul telefono accendi Bluetooth e Wi-Fi.", "Turn on Bluetooth and Wi-Fi on your phone."]));
                hint(136.0, tr(["Se non compare, inquadra il codice", "If it doesn't show up, scan the code"]));
                hint(154.0, tr(["con la fotocamera.", "with the camera."]));
            }
            1 | 2 => hint(172.0, tr(["Non lo vedi? Inquadra il codice", "Can't see it? Scan the code"])),
            _ => {}
        }
    }

    fn draw_ask(&self, g: &mut Gfx) {
        if self.talk.is_none() {
            // Nelle due lingue insieme: chi legge non ha ancora scelto.
            g.icon(&I_WORLD, 32.0, 33.0, 3.6, fg());
            g.text("Scegli la lingua", rect(58.0, 13.0, 222.0, 21.0), 14.0, true, Align::Left, fg());
            g.text("Choose your language", rect(58.0, 34.0, 222.0, 18.0), 12.0, false, Align::Left, muted());
            for (i, (r, a)) in [(REFUSE, Action::Refuse), (ACCEPT, Action::Accept)].into_iter().enumerate() {
                self.button(g, r, lang::NAMES[i], a, lang::now() == i);
            }
            return;
        }
        let (icon, title, hint, no, yes): (&[&str], &str, String, &str, &str) = match &self.talk {
            Some(Talk::Ask { title, code, .. }) => {
                (&I_PHONE, title, format!("{} {code}, {}", tr(["Codice", "Code"]), tr(["uguale sul telefono", "same on your phone"])), tr(["Rifiuta", "Decline"]), tr(["Accetta", "Accept"]))
            }
            Some(Talk::Watch(_)) => (&I_VIDEO, tr(["Video dal telefono", "Video from your phone"]), tr(["È anche negli appunti", "Also saved to clipboard"]).into(), tr(["Ignora", "Ignore"]), tr(["Guarda", "Watch"])),
            _ => return,
        };
        g.icon(icon, 32.0, 33.0, 3.6, fg());
        g.text(title, rect(58.0, 13.0, 222.0, 21.0), 14.0, true, Align::Left, fg());
        g.text(&hint, rect(58.0, 34.0, 222.0, 18.0), 12.0, false, Align::Left, muted());
        self.button(g, REFUSE, no, Action::Refuse, false);
        self.button(g, ACCEPT, yes, Action::Accept, true);
    }

    fn draw_moving(&self, g: &mut Gfx) {
        let close = self.lit(Action::Stop, muted(), fg());
        match &self.talk {
            Some(Talk::Waiting { code, .. }) => {
                g.icon(&I_PHONE, 22.0, 20.0, 2.4, fg());
                g.text(tr(["Conferma sul telefono", "Confirm on your phone"]), rect(38.0, 0.0, 170.0, 40.0), 13.0, true, Align::Left, fg());
                g.digits(code, 280.0 - g.digits_width(code, 2.1), 20.0, 2.1, fg());
                g.icon(&I_CLOSE, 300.0, 20.0, 2.0, close);
            }
            Some(Talk::Moving { percent, .. }) => {
                g.icon(&I_PHONE, 18.0, 16.0, 2.4, fg());
                g.row(36.0, 16.0, 18, (*percent as usize * 18).div_ceil(100), 5.0, 8.0, fg());
                let s = format!("{percent}%");
                g.digits(&s, 232.0 - g.digits_width(&s, 1.9), 16.0, 1.9, fg());
                g.icon(&I_CLOSE, 246.0, 16.0, 2.0, close);
            }
            _ => {}
        }
    }

    fn draw_clips(&self, g: &mut Gfx) {
        let n = self.clips.len();
        if n == 0 {
            g.text(tr(["Quello che copi comparirà qui", "What you copy will show up here"]), rect(16.0, 54.0, 448.0, 144.0), 13.0, false, Align::Center, muted());
        }
        let now = clip::now();
        let clipped = !self.clips_at.settled() && g.clip(rect(16.0, 54.0, 448.0, 144.0), 1.0);
        for (i, slot) in Self::visible(self.clips_at.x, n) {
            let (c, r) = (&self.clips[i], line(slot));
            let cy = r.y + 18.0;
            let over = matches!(self.hover, Some(Action::Clip(h) | Action::ClipPin(h) | Action::ClipWatch(h)) if h == i);
            if over {
                g.fill(r, 14.0, surface());
            }
            let text = c.text().unwrap_or_default();
            if let Some(k) = link::color(text) {
                g.dot(38.0, cy, 15.0, muted());
                g.dot(38.0, cy, 13.0, Color::hex(k));
            } else {
                let icon: &[&str] = match &c.data {
                    Data::Image { .. } => &I_IMAGE,
                    Data::Files(_) => &I_DOC,
                    Data::Text(_) if link::is_url(text) || link::video(text).is_some() => &I_LINK,
                    Data::Text(_) => &I_TEXT,
                };
                g.icon(icon, 38.0, cy, 2.2, fg());
            }
            let video = self.clip_video(i).is_some();
            g.text(&c.label, rect(60.0, r.y, if video { 288.0 } else { 300.0 }, r.h), 13.0, false, Align::Left, fg());
            if video {
                let a = Action::ClipWatch(i);
                g.fill(rect(358.0, cy - 11.0, 68.0, 22.0), 11.0, self.lit(a, fg(), pressed()));
                g.text(tr(["Guarda", "Watch"]), rect(358.0, cy - 11.0, 68.0, 22.0), 11.0, true, Align::Center, bg());
            } else {
                g.text(&clip::ago(c.at, now), rect(364.0, r.y, 62.0, r.h), 11.0, false, Align::Right, muted());
            }
            if c.pinned || over {
                let ink = if c.pinned { accent() } else { self.lit(Action::ClipPin(i), muted(), fg()) };
                g.icon(&I_PIN, 446.0, cy, 2.2, ink);
            }
        }
        if clipped {
            g.unclip();
        }
        let hint = if n > SHOWN { format!("{n} {}", tr(["elementi. Rotella per scorrere", "items. Scroll to see more"])) } else { tr(["Clic per copiare. Le password restano fuori", "Click to copy. Passwords are left out"]).into() };
        g.text(&hint, rect(16.0, 208.0, 360.0, 36.0), 12.0, false, Align::Left, muted());
        if self.clips.iter().any(|c| !c.pinned) {
            self.button(g, CLIPS_CLEAR, tr(["Svuota", "Clear"]), Action::ClipClear, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (App, Instant) {
        let now = Instant::now();
        (App::new(now, (14, 32), Settings { lang: Some(0), ..Default::default() }), now)
    }

    fn linked() -> Buds {
        Buds { link: Link::Connected, name: "CMF Buds".into(), battery: [Some(82), Some(79), Some(64)], anc: Some(Anc::High), ..Default::default() }
    }

    fn at(r: Rect) -> (f32, f32) {
        (20.0 + r.x + r.w / 2.0, TOP + r.y + r.h / 2.0)
    }

    #[test]
    fn si_apre_e_si_richiude() {
        let (mut a, t) = app();
        a.click(260.0, 20.0, t);
        assert_eq!(a.view, View::Buds);
        a.mouse_leave(t);
        a.tick(t + Duration::from_millis(100), (14, 32));
        assert_eq!(a.view, View::Buds);
        a.mouse_move(260.0, 60.0, t);
        a.tick(t + Duration::from_secs(1), (14, 32));
        assert_eq!(a.view, View::Buds, "rientrare annulla la chiusura");
        a.mouse_leave(t);
        a.tick(t + Duration::from_secs(1), (14, 32));
        assert_eq!(a.view, View::Idle);
    }

    #[test]
    fn la_prima_volta_si_sceglie_la_lingua() {
        let (mut a, t) = app();
        a.set_settings(Settings::default(), t);
        assert_eq!(a.view, View::Ask);
        a.set_media(Media { playing: true, ..Default::default() }, t);
        a.mouse_leave(t);
        a.tick(t + Duration::from_secs(60), (14, 33));
        assert_eq!(a.view, View::Ask, "resta finché non si risponde");
        for (r, want) in [(REFUSE, 0), (ACCEPT, 1)] {
            let (x, y) = at(r);
            assert!(matches!(a.click(x, y, t), Some((_, Some(Effect::Language(i)))) if i == want));
        }
        a.set_settings(Settings { lang: Some(1), ..Default::default() }, t);
        assert_eq!(a.view, View::Mini);
    }

    #[test]
    fn le_schede_stanno_nelle_due_lingue() {
        for l in 0..2 {
            let w: f32 = TABS.iter().map(|t| t.2[l] + 3.0).sum();
            assert!(16.0 + w <= GEAR.x);
        }
    }

    #[test]
    fn avviso_alla_connessione() {
        let (mut a, t) = app();
        a.set_buds(linked(), t);
        assert_eq!(a.view, View::Toast);
        a.tick(t + TOAST, (14, 32));
        assert_eq!(a.view, View::Idle);
    }

    #[test]
    fn controllo_del_rumore() {
        let (mut a, t) = app();
        a.set_buds(linked(), t);
        a.click(260.0, 20.0, t);
        a.snap();
        let press = |a: &mut App, i: f32| {
            let (x, y) = at(rect(SEGMENT.x + i * SEGMENT.w / 3.0, SEGMENT.y, SEGMENT.w / 3.0, SEGMENT.h));
            match a.click(x, y, t) {
                Some((_, Some(Effect::Buds(buds::Command::SetAnc(m))))) => m,
                _ => panic!("nessun comando"),
            }
        };
        assert_eq!(press(&mut a, 1.0), Anc::Transparency);
        assert_eq!(a.h.target, 190.0);
        assert_eq!(press(&mut a, 2.0), Anc::High);
        assert_eq!(a.h.target, 230.0);
        let (x, y) = at(rect(16.0, 190.0, 112.0, 24.0));
        a.click(x, y, t);
        assert_eq!(a.buds.anc, Some(Anc::Low));
        assert_eq!(press(&mut a, 0.0), Anc::Off);
        assert_eq!(press(&mut a, 2.0), Anc::Low, "ricorda l'ultima intensità");
    }

    #[test]
    fn si_vede_solo_cio_che_le_cuffie_hanno() {
        let (mut a, t) = app();
        a.click(260.0, 20.0, t);
        let mut show = |b: Buds| {
            a.set_buds(b, t);
            a.go(View::Buds, t);
            a.snap();
            let x = |a: &App, x: f32, y: f32| a.hit(20.0 + x, TOP + y);
            (a.h.target, x(&a, 30.0, 150.0), x(&a, 440.0, 150.0), x(&a, 30.0, 200.0), x(&a, 440.0, 200.0))
        };
        let [off, clear, quiet] = [Noise::Off, Noise::Transparency, Noise::Cancelling].map(|n| Some(Action::Noise(n)));
        let [low, high, smart] = [Anc::Low, Anc::High, Anc::Adaptive].map(|l| Some(Action::Level(l)));
        assert_eq!(show(linked()), (230.0, off, quiet, low, smart));
        assert_eq!(show(Buds { levels: &[], ..linked() }), (190.0, off, quiet, None, None));
        assert_eq!(show(Buds { levels: &[Anc::Low, Anc::High], ..linked() }), (230.0, off, quiet, low, high));
        let ambient = Buds { noise: buds::NOISE_AMBIENT, levels: &[], anc: Some(Anc::Transparency), ..linked() };
        assert_eq!(show(ambient), (190.0, off, clear, None, None));
        assert_eq!(show(Buds { noise: &[], levels: &[], anc: None, ..linked() }), (138.0, None, None, None, None));
    }

    #[test]
    fn finestre_ingrandite_e_schermo_intero() {
        let (mut a, t) = app();
        a.set_cover(Cover::Maximized, t);
        assert_eq!(a.view, View::Hidden);
        a.mouse_move(260.0, 1.0, t);
        assert_eq!(a.view, View::Idle);
        a.snap();
        assert_eq!(a.area(false).y, 0.0, "il mouse sul bordo non esce dal notch");
        a.mouse_leave(t);
        a.tick(t + LEAVE, (14, 32));
        assert_eq!(a.view, View::Hidden);
        a.set_cover(Cover::Fullscreen, t);
        a.set_buds(linked(), t);
        assert_eq!(a.view, View::Gone, "mai sopra un gioco o un film");
        a.snap();
        assert_eq!(a.area(false).h, 0.0);
    }

    #[test]
    fn timer() {
        let (mut a, t) = app();
        a.go(View::Timer, t);
        a.wheel(-1.0);
        let (x, y) = at(timer::START);
        a.click(x, y, t);
        assert_eq!(a.timer.next_end(t + Duration::from_secs(60)), Some(23 * 60));
        a.click(x, y, t + Duration::from_secs(60));
        assert_eq!(a.timer.next_end(t + Duration::from_secs(600)), None, "in pausa non scorre");
        a.click(x, y, t);
        a.go(View::Idle, t);
        assert!(!a.ring);
        a.tick(t + Duration::from_secs(23 * 60), (15, 0));
        assert_eq!(a.view, View::Toast);
        assert!(std::mem::take(&mut a.ring));
        a.tick(t + Duration::from_secs(23 * 60 + 1), (15, 0));
        assert!(!a.ring, "suona una volta sola");
    }

    #[test]
    fn calendario() {
        let (mut a, t) = app();
        a.today = calendar::day(2026, 11, 29);
        a.go(View::Files, t);
        let (x, y) = at(CLOCK);
        a.click(x, y, t);
        assert_eq!(a.view, View::Calendar);
        a.tick(t, (14, 32));
        assert_eq!(a.wheel(-1.0), None, "la rotella non tocca il volume");
        a.click(x, y, t);
        assert_eq!(a.view, View::Files, "l'ora riporta dov'eri");
        a.go(View::Calendar, t);
        a.mouse_leave(t);
        a.tick(t + LEAVE, (14, 32));
        assert_eq!(a.view, View::Idle);
        a.open(t);
        assert_eq!(a.view, View::Files, "riaprendo si torna alla scheda");
    }

    #[test]
    fn volumi() {
        let (mut a, t) = app();
        a.go(View::Files, t);
        let (x, y) = at(SPEAKER);
        a.click(x, y, t);
        assert_eq!(a.view, View::Mixer);
        a.set_volume(0.5, false, t);
        a.tick(t, (14, 32));
        // Sulla riga del PC la rotella regola il volume.
        let (px, py) = at(rect(200.0, 60.0, 4.0, 4.0));
        a.mouse_move(px, py, t);
        assert_eq!(a.wheel(1.0), None);
        assert_eq!(a.mixer.take(), [crate::sessions::Command::Volume(0, 0.52)]);
        a.click(px, py, t);
        assert!(a.dragging());
        a.mouse_leave(t);
        a.tick(t + LEAVE * 2, (14, 32));
        assert_eq!(a.view, View::Mixer, "trascinando fuori non si chiude");
        a.drag_up(px, 900.0, t);
        a.tick(t + LEAVE, (14, 32));
        assert_eq!(a.view, View::Idle);
        a.go(View::Mixer, t);
        a.go(View::Calendar, t);
        a.click(x, y, t);
        a.click(x, y, t);
        assert_eq!(a.view, View::Files, "si torna alla scheda di prima");
        for lang in 0..2 {
            let end = TABS.iter().fold(13.0, |x, t| x + 3.0 + t.2[lang]);
            assert!(end <= SPEAKER.x, "le schede non toccano l'altoparlante");
        }
    }

    #[test]
    fn da_fermo_dorme_fino_al_minuto() {
        let (mut a, t) = app();
        a.set_buds(linked(), t);
        a.tick(t + TOAST, (14, 32));
        a.snap();
        let minute = Duration::from_secs(41);
        assert_eq!(a.sleep(t, minute), minute);
        a.dirty = false;
        a.tick(t + TOAST, (14, 32));
        assert!(!a.dirty && !a.moving(t + TOAST + Duration::from_secs(1)));
    }

    #[test]
    fn ogni_schermata_sta_nella_superficie() {
        let (mut a, t) = app();
        a.set_buds(linked(), t);
        for v in [View::Hidden, View::Idle, View::Mini, View::Toast, View::Buds, View::Music, View::Timer, View::Calendar, View::Mixer, View::Files, View::Clip, View::Video, View::Drop, View::Send, View::Ask, View::Moving] {
            let (w, h) = a.size(v);
            assert!(w * 1.05 <= CANVAS.0 && TOP + h * 1.05 <= CANVAS.1, "{v:?}");
        }
    }

    #[test]
    fn le_schede_spente_spariscono() {
        let (mut a, t) = app();
        let mut s = Settings { lang: Some(0), on: [false, false, true, false, true, true], ..Default::default() };
        a.set_settings(s.clone(), t);
        assert_eq!(a.tabs().iter().map(|t| t.0).collect::<Vec<_>>(), [View::Files, View::Timer]);
        a.click(260.0, 20.0, t);
        assert_eq!(a.view, View::Files, "si apre la prima scheda accesa");
        s.on = [false; 6];
        a.set_settings(s, t);
        assert_eq!(a.view, View::Idle);
        assert!(matches!(a.click(260.0, 20.0, t), Some((_, Some(Effect::Settings)))));
        assert!(!a.drag_enter(DropKind::Files, t));
    }

    #[test]
    fn trascinare_un_video() {
        let (mut a, t) = app();
        a.set_cover(Cover::Maximized, t);
        assert!(a.drag_enter(DropKind::Video, t));
        assert_eq!(a.view, View::Drop);
        a.set_media(Media { playing: true, ..Default::default() }, t);
        assert_eq!(a.view, View::Drop, "un cambio di brano non interrompe il rilascio");
        assert!(a.drag_over(400.0, 60.0));
        assert_eq!(a.drag_end(t), Some(Zone::Save));
        assert_eq!(a.view, View::Hidden);
        a.drag_enter(DropKind::Video, t);
        a.drag_over(100.0, 60.0);
        a.drag_leave(t);
        a.tick(t + LEAVE, (14, 32));
        assert_eq!(a.view, View::Hidden);
        a.set_cover(Cover::Fullscreen, t);
        assert!(!a.drag_enter(DropKind::Video, t));
    }

    #[test]
    fn appunti_copia_fissa_svuota() {
        let (mut a, t) = app();
        for i in 0..7 {
            a.add_clip(Data::Text(format!("voce {i}")));
        }
        a.add_clip(Data::Text("https://youtu.be/jNQXAC9IVRw".into()));
        a.go(View::Clip, t);
        a.snap();
        let (x, y) = at(line(1.0));
        assert!(matches!(a.click(20.0 + 446.0, y, t), Some((Action::ClipPin(1), Some(Effect::SaveClips)))));
        let (_, first) = at(line(0.0));
        assert!(matches!(a.click(20.0 + 390.0, first, t), Some((_, Some(Effect::Watch(_))))));
        a.go(View::Clip, t);
        a.wheel(-1.0);
        assert!(matches!(a.click(x, y, t), Some((Action::Clip(2), Some(Effect::Copy(Data::Text(s))))) if s == "voce 5"));
        assert_eq!(a.view, View::Toast);
        a.go(View::Clip, t);
        a.wheel(-9.0);
        let (x, y) = at(CLIPS_CLEAR);
        a.click(x, y, t);
        assert_eq!(a.clips.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["voce 6"]);
        assert_eq!(a.clips_at.target, 0.0);
    }

    #[test]
    fn il_video_ridotto_resta_nel_notch() {
        let (mut a, t) = app();
        a.set_video(Some("Titolo".into()), t);
        assert_eq!(a.view, View::Video);
        assert!(matches!(a.click(200.0, 20.0, t), Some((_, Some(Effect::ShowVideo)))));
        a.click(370.0, 20.0, t);
        assert_eq!(a.view, View::Buds, "dall'ora si aprono le schede");
    }

    #[test]
    fn ricevere_dal_telefono() {
        let (mut a, t) = app();
        let (reply, answers) = std::sync::mpsc::channel();
        let ask = |reply: &Sender<Reply>| Some(Talk::Ask { title: "3 foto da Telefono".into(), code: "4821".into(), reply: reply.clone() });
        a.go(View::Music, t);
        a.set_cover(Cover::Maximized, t);
        a.set_talk(ask(&reply), t);
        assert_eq!(a.view, View::Ask, "la domanda si vede sopra tutto");
        a.set_media(Media { playing: true, ..Default::default() }, t);
        assert_eq!(a.view, View::Ask);
        let (x, y) = at(ACCEPT);
        a.click(x, y, t);
        assert_eq!(answers.try_recv(), Ok(Reply::Accept));
        a.progress(40, t);
        assert_eq!(a.view, View::Moving);
        a.click(120.0 + 8.0 + 250.0, TOP + 16.0, t);
        assert_eq!(answers.try_recv(), Ok(Reply::Cancel));
        a.talk_over("Scambio annullato", false, t);
        assert_eq!(a.view, View::Toast);
        a.set_talk(ask(&reply), t);
        let (x, y) = at(REFUSE);
        a.click(x, y, t);
        assert_eq!(answers.try_recv(), Ok(Reply::Refuse));
        a.talk_over("Invio rifiutato", true, t);
        assert_eq!(a.view, View::Hidden, "chi rifiuta lo sa già");
        a.set_cover(Cover::Fullscreen, t);
        a.set_talk(ask(&reply), t);
        assert_eq!(a.view, View::Gone, "mai sopra un gioco");
    }

    #[test]
    fn scegliere_il_telefono() {
        let (mut a, t) = app();
        let here = std::env::current_dir().unwrap();
        a.choose_phone(vec![Item::new(here.join("src")).unwrap()], t);
        assert_eq!(a.view, View::Toast, "una cartella non si invia");
        a.choose_phone(vec![Item::new(here.join("Cargo.toml")).unwrap()], t);
        assert_eq!(a.view, View::Send);
        assert_eq!(a.qr_rows.len(), 37);
        let phone = |id: &str| Seen {
            id: id.into(),
            at: ([192, 168, 1, 5], 1).into(),
            info: crate::quick::Info { name: Some("Telefono".into()), qr: None },
        };
        a.add_phone(phone("a"));
        a.add_phone(phone("b"));
        assert_eq!(a.phones.len(), 1, "lo stesso telefono compare una volta sola");
        a.mouse_leave(t);
        a.tick(t + Duration::from_secs(30), (14, 32));
        assert_eq!(a.view, View::Send, "c'è il tempo di prendere il telefono");
        let (x, y) = at(phone_row(0));
        assert!(matches!(a.click(x, y, t), Some((_, Some(Effect::Send(s)))) if s.id == "b"));
    }

    #[test]
    fn apertura_al_passaggio() {
        let (mut a, t) = app();
        a.set.hover = 1;
        a.mouse_move(260.0, 20.0, t);
        a.mouse_leave(t);
        a.tick(t + HOVER, (14, 32));
        assert_eq!(a.view, View::Idle, "uno sfioramento non basta");
        a.mouse_move(260.0, 20.0, t);
        a.tick(t + HOVER, (14, 32));
        assert_eq!(a.view, View::Buds);
    }

    #[test]
    fn ai_lati_resta_nella_superficie() {
        for pos in 0..3 {
            let (mut a, t) = app();
            a.set.pos = pos;
            a.go(View::Clip, t);
            a.snap();
            let b = a.area(false);
            assert!(b.x >= 0.0 && b.x + b.w <= CANVAS.0);
            assert_eq!(a.local(b.x, b.y), (0.0, 0.0));
        }
    }
}
