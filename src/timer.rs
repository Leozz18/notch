//! Conti alla rovescia: scelta della durata, più timer insieme con nome e colore.

use crate::anim::Spring;
use crate::dots;
use crate::gfx::*;
use crate::lang::tr;
use crate::settings::ACCENTS;
use std::time::{Duration, Instant};

/// Dai 5 secondi alle 3 ore.
pub const MIN: u32 = 5;
pub const MAX: u32 = 180 * 60;
const TOP_MINUTE: f32 = 180.0;
/// Tempi pronti, in minuti.
const PRESETS: [u32; 6] = [5, 10, 15, 25, 45, 60];
/// Uno per colore: due timer non si confondono mai.
const FULL: usize = ACCENTS.len();
const NAME_MAX: usize = 24;
/// Distanza tra due minuti sul righello e punto fermo a cui si leggono.
const STEP: f32 = 11.0;
const MID: f32 = 240.0;
const RULE: f32 = 150.0;
const PITCH: f32 = 6.4;
const DIGITS: f32 = 92.0;
/// Altezza di una riga dell'elenco e passo delle sue cifre.
const ROW: f32 = 38.0;
const SMALL: f32 = 2.6;
/// Sotto questa velocità (minuti al secondo) il lancio finisce sul minuto più vicino.
const SLOW: f32 = 2.0;
const BLINK: Duration = Duration::from_millis(530);
const BLANK: u8 = 10;
const CELLS: usize = 5 * 35;

pub const RESET: Rect = rect(295.0, 72.0, 80.0, 40.0);
pub const START: Rect = rect(383.0, 72.0, 81.0, 40.0);
const RULER: Rect = rect(16.0, 130.0, 448.0, 48.0);
const NAME: Rect = rect(16.0, 222.0, 280.0, 32.0);
const SOLO_NAME: Rect = rect(16.0, 154.0, 300.0, 32.0);
const SOLO_NEW: Rect = rect(376.0, 154.0, 88.0, 32.0);

const PLAY: [&str; 5] = ["#...", "###.", "####", "###.", "#..."];
const PAUSE: [&str; 5] = ["##.##"; 5];
const AGAIN: [&str; 5] = [".###.", "#...#", "#....", "#..##", ".###."];
const SHUT: [&str; 5] = ["#...#", ".#.#.", "..#..", ".#.#.", "#...#"];
const PLUS: [&str; 5] = ["..#..", "..#..", "#####", "..#..", "..#.."];

/// Le parti che rispondono al mouse. I numeri sono posti nell'elenco.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Touch {
    /// Azzera, oppure annulla un timer nuovo.
    Reset,
    Start,
    Ruler,
    Preset(usize),
    /// Minuti (0) o secondi (1), in su o in giù.
    Part(usize, bool),
    /// Nome del timer che si sta preparando.
    Name,
    Swatch(usize),
    New,
    Flip(usize),
    Shut(usize),
    Rename(usize),
    /// Il resto di una riga: la evidenzia soltanto.
    Row(usize),
}

/// Cosa mostra la scheda.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Pick,
    Solo,
    List,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Paused(Duration),
    Running(Instant),
    Done,
}

/// Quale nome si sta scrivendo.
#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Draft,
    One(u32),
}

struct Drag {
    x: f32,
    from: f32,
    moved: bool,
    /// Ultimi punti toccati: da qui si ricava la velocità del lancio.
    trail: Vec<(Instant, f32)>,
}

/// Cifre che si trasformano punto per punto.
struct Face {
    /// Centinaia, minuti e secondi, e quanto è acceso ogni loro punto.
    digits: [u8; 5],
    cells: [f32; CELLS],
    /// Posto per la terza cifra dei minuti.
    wide: Spring,
}

struct One {
    id: u32,
    length: u32,
    state: State,
    name: String,
    color: usize,
    face: Face,
    y: Spring,
    shown: Spring,
    /// Tolto: resta il tempo di sfumare.
    gone: bool,
}

/// Un timer arrivato a zero.
pub struct Finished {
    pub name: String,
    pub length: u32,
    pub color: usize,
}

pub struct Timers {
    list: Vec<One>,
    serial: u32,
    adding: bool,
    /// Ultimo timer mostrato da solo.
    solo: u32,
    edit: Option<Edit>,
    since: Instant,
    /// Tutti i secondi scattano insieme, contati da qui: un solo risveglio al secondo.
    beat: Instant,
    /// Prima metà di un carattere arrivato in due pezzi.
    half: Option<u16>,
    visible: bool,

    /// Durata scelta, in secondi, con nome e colore del prossimo timer.
    length: u32,
    name: String,
    color: usize,
    favourite: usize,

    /// Minuto che sta sotto il segno.
    rule: Spring,
    glide: f32,
    drag: Option<Drag>,
    face: Face,
    modes: [Spring; 3],
    pill: Spring,
    lit: Spring,
    ring: Spring,
    end: Spring,
    focus: [Spring; 2],
}

fn chip(i: usize) -> Rect {
    rect(16.0 + i as f32 * 76.0, 186.0, 68.0, 28.0)
}

fn swatch(i: usize) -> Rect {
    rect(314.0 + i as f32 * 30.0, 222.0, 30.0, 32.0)
}

fn row(i: usize) -> f32 {
    54.0 + i as f32 * ROW
}

fn flip_at(y: f32) -> Rect {
    rect(396.0, y + 4.0, 30.0, 30.0)
}

fn shut_at(y: f32) -> Rect {
    rect(434.0, y + 4.0, 30.0, 30.0)
}

pub fn color(i: usize) -> Color {
    Color::hex(ACCENTS[i % FULL])
}

/// Come si chiama un timer senza nome.
pub fn describe(secs: u32) -> String {
    if secs % 60 == 0 { format!("{} min", secs / 60) } else { format!("{:02}:{:02}", secs / 60, secs % 60) }
}

fn ceil(d: Duration) -> u32 {
    d.as_secs_f64().ceil() as u32
}

impl Face {
    fn new(secs: u32) -> Self {
        let mut f = Self { digits: [BLANK; 5], cells: [0.0; CELLS], wide: Spring::new(0.0) };
        f.aim(secs);
        f.snap();
        f
    }

    fn aim(&mut self, secs: u32) {
        let (m, s) = (secs / 60, secs % 60);
        let hundreds = if m >= 100 { (m / 100) as u8 } else { BLANK };
        self.digits = [hundreds, (m / 10 % 10) as u8, (m % 10) as u8, (s / 10) as u8, (s % 10) as u8];
        self.wide.target = (hundreds != BLANK) as u8 as f32;
    }

    fn want(&self, cell: usize) -> f32 {
        dots::lit(self.digits[cell / 35], cell % 35) as u8 as f32
    }

    fn step(&mut self, dt: f32) {
        self.wide.step(dt, 0.004);
        let k = 1.0 - (-dt * 26.0).exp();
        for i in 0..CELLS {
            let want = self.want(i);
            let v = self.cells[i] + (want - self.cells[i]) * k;
            self.cells[i] = if (want - v).abs() < 0.01 { want } else { v };
        }
    }

    fn snap(&mut self) {
        self.wide.snap();
        self.cells = std::array::from_fn(|i| self.want(i));
    }

    fn moving(&self) -> bool {
        !self.wide.settled() || (0..CELLS).any(|i| self.cells[i] != self.want(i))
    }

    fn width(&self, p: f32) -> f32 {
        (25.0 + 6.0 * self.wide.x) * p
    }

    /// `x` è già su un pixel intero; minuti e secondi possono avere forza diversa.
    fn draw(&self, g: &mut Gfx, x: f32, cy: f32, p: f32, base: f32, light: [f32; 2]) {
        let y = g.px(cy - 3.5 * p);
        let shift = self.wide.x * 6.0;
        // Colonna di ogni cifra; la prima compare solo da 100 minuti in su.
        let columns = [0.0, shift, shift + 6.0, shift + 14.0, shift + 20.0];
        for (i, v) in self.cells.iter().enumerate().filter(|c| *c.1 > 0.02) {
            let (d, c) = (i / 35, i % 35);
            g.alpha = base * light[(d > 2) as usize];
            g.dot(x + (columns[d] + (c % 5) as f32 + 0.5) * p, y + ((c / 5) as f32 + 0.5) * p, p * 0.86 * v, fg());
        }
        g.alpha = base * light[0].min(light[1]);
        for r in [2.5, 4.5] {
            g.dot(x + (shift + 12.5) * p, y + r * p, p * 0.86, fg());
        }
        g.alpha = base;
    }
}

impl One {
    fn remaining(&self, now: Instant) -> Duration {
        match self.state {
            State::Paused(d) => d,
            State::Running(end) => end.saturating_duration_since(now),
            State::Done => Duration::ZERO,
        }
    }

    fn title(&self) -> String {
        if self.name.is_empty() { describe(self.length) } else { self.name.clone() }
    }

    fn flip(&mut self, now: Instant) {
        self.state = match self.state {
            State::Running(_) => State::Paused(self.remaining(now)),
            State::Paused(d) => State::Running(now + d),
            State::Done => State::Running(now + Duration::from_secs(self.length as u64)),
        };
    }
}

impl Timers {
    pub fn new(length: u32, favourite: usize) -> Self {
        let length = length.clamp(MIN, MAX);
        let mut t = Self {
            list: Vec::new(),
            serial: 0,
            adding: false,
            solo: 0,
            edit: None,
            since: Instant::now(),
            beat: Instant::now(),
            half: None,
            visible: false,
            length,
            name: String::new(),
            color: favourite,
            favourite,
            rule: Spring::new(0.0),
            glide: 0.0,
            drag: None,
            face: Face::new(length),
            modes: [Spring::new(1.0), Spring::new(0.0), Spring::new(0.0)],
            pill: Spring::new(0.0),
            lit: Spring::new(0.0),
            ring: Spring::new(0.0),
            end: Spring::new(0.0),
            focus: [Spring::new(0.0); 2],
        };
        t.rule.target = length as f32 / 60.0;
        t.snap();
        t
    }

    // ---- Stato ----

    fn alive(&self) -> impl Iterator<Item = &One> {
        self.list.iter().filter(|t| !t.gone)
    }

    pub fn count(&self) -> usize {
        self.alive().count()
    }

    pub fn mode(&self) -> Mode {
        let mut a = self.alive();
        match (a.next(), a.next()) {
            _ if self.adding => Mode::Pick,
            (None, _) => Mode::Pick,
            (Some(t), None) if t.state != State::Done => Mode::Solo,
            _ => Mode::List,
        }
    }

    /// Altezza del pannello.
    pub fn height(&self) -> f32 {
        match self.mode() {
            Mode::Pick => 266.0,
            Mode::Solo => 200.0,
            Mode::List => 67.0 + (self.count() + 1).min(FULL) as f32 * ROW,
        }
    }

    pub fn length(&self) -> u32 {
        self.length
    }

    pub fn running(&self) -> bool {
        self.soonest().is_some()
    }

    /// C'è qualcosa da guardare: un conto in corso o appena finito.
    pub fn calls(&self) -> bool {
        self.alive().any(|t| !matches!(t.state, State::Paused(_)))
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    fn soonest(&self) -> Option<&One> {
        let end = |t: &&One| if let State::Running(e) = t.state { Some(e) } else { None };
        self.alive().filter(|t| end(t).is_some()).min_by_key(end)
    }

    /// Secondi da mostrare per un timer.
    fn shown(&self, t: &One, now: Instant) -> u32 {
        let late = Duration::from_nanos(now.saturating_duration_since(self.beat).subsec_nanos() as u64);
        match t.state {
            State::Running(end) => ceil(end.saturating_duration_since(now - late)).min(t.length),
            _ => ceil(t.remaining(now)),
        }
    }

    /// Secondi del timer che finisce prima, se ce n'è uno in corso.
    pub fn next_end(&self, now: Instant) -> Option<u32> {
        self.soonest().map(|t| self.shown(t, now))
    }

    /// Un punto per timer, dal primo che finisce: colore e se sta andando.
    pub fn marks(&self) -> Vec<(usize, bool)> {
        let mut v: Vec<_> = self.alive().collect();
        v.sort_by_key(|t| if let State::Running(e) = t.state { (0, Some(e)) } else { (1, None) });
        v.into_iter().map(|t| (t.color, !matches!(t.state, State::Paused(_)))).collect()
    }

    /// Riassume ciò che si legge adesso: se cambia, si ridisegna.
    pub fn stamp(&self, now: Instant, all: bool) -> i64 {
        if !all {
            return self.next_end(now).map_or(-1, |s| s as i64);
        }
        let caret = self.edit.is_some() as i64 * (1 + self.caret(now) as i64);
        self.alive().fold(caret, |h, t| h.wrapping_mul(20_011).wrapping_add(self.shown(t, now) as i64))
    }

    fn caret(&self, now: Instant) -> bool {
        now.duration_since(self.since).as_millis() / BLINK.as_millis() % 2 == 0
    }

    /// Fra quanto cambia qualcosa. `all`: si vedono tutti i timer; altrimenti solo il primo.
    pub fn sleep(&self, now: Instant, all: bool, any: bool) -> Option<Duration> {
        let end = self.soonest().map(|t| t.remaining(now));
        let gone = now.saturating_duration_since(self.beat).subsec_nanos() as u64;
        let tick = end.filter(|_| all || any).map(|_| Duration::from_nanos(1_001_000_000 - gone));
        let blink = self.edit.map(|_| {
            let t = now.duration_since(self.since).as_millis() as u64 % BLINK.as_millis() as u64;
            BLINK - Duration::from_millis(t)
        });
        [end, tick, blink].into_iter().flatten().min()
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.adding = false;
        self.edit = None;
    }

    /// I timer arrivati a zero da poco.
    pub fn expired(&mut self, now: Instant) -> Vec<Finished> {
        let mut out = Vec::new();
        for t in self.list.iter_mut().filter(|t| !t.gone) {
            if matches!(t.state, State::Running(end) if now >= end) {
                t.state = State::Done;
                out.push(Finished { name: t.name.clone(), length: t.length, color: t.color });
            }
        }
        // Uno solo: si torna alla scelta, già pronta a ripeterlo.
        if !out.is_empty() && self.count() == 1 {
            self.take_back(0, !self.adding);
        }
        out
    }

    fn free(&self) -> usize {
        let used = |i: usize| self.alive().any(|t| t.color == i);
        (0..FULL).map(|i| (self.favourite + i) % FULL).find(|i| !used(*i)).unwrap_or(0)
    }

    fn used(&self, color: usize) -> bool {
        self.alive().any(|t| t.color == color)
    }

    fn place(&mut self, i: usize) -> Option<&mut One> {
        self.list.iter_mut().filter(|t| !t.gone).nth(i)
    }

    /// Toglie un timer; `keep` riporta nome, colore e durata nella scelta.
    fn take_back(&mut self, i: usize, keep: bool) {
        let Some(t) = self.place(i) else { return };
        t.gone = true;
        t.shown.target = 0.0;
        let (id, name, color, length) = (t.id, t.name.clone(), t.color, t.length);
        if self.edit == Some(Edit::One(id)) {
            self.edit = None;
        }
        if keep {
            self.name = name;
            self.color = color;
            self.set(length);
        } else if self.used(self.color) {
            self.color = self.free();
        }
    }

    fn start(&mut self, now: Instant) {
        self.release(now);
        self.halt();
        if self.count() >= FULL {
            return;
        }
        if self.used(self.color) {
            self.color = self.free();
        }
        if !self.running() {
            self.beat = now;
        }
        self.serial += 1;
        let mut shown = Spring::new(0.0);
        shown.target = 1.0;
        self.list.push(One {
            id: self.serial,
            length: self.length,
            state: State::Running(now + Duration::from_secs(self.length as u64)),
            name: std::mem::take(&mut self.name).trim().to_string(),
            color: self.color,
            face: Face::new(self.length),
            y: Spring::new(row(self.count())),
            shown,
            gone: false,
        });
        self.adding = false;
        self.color = self.free();
    }

    // ---- Nome ----

    fn write(&mut self, e: Edit, now: Instant) {
        self.edit = Some(e);
        self.since = now;
        self.half = None;
    }

    pub fn end_edit(&mut self) {
        if let Some(Edit::One(id)) = self.edit.take()
            && let Some(t) = self.list.iter_mut().find(|t| t.id == id)
        {
            t.name = t.name.trim().to_string();
        }
    }

    /// Un carattere dalla tastiera, come lo manda Windows.
    pub fn key(&mut self, unit: u16, now: Instant) {
        let name = match self.edit {
            None => return,
            Some(Edit::Draft) => &mut self.name,
            Some(Edit::One(id)) => match self.list.iter_mut().find(|t| t.id == id) {
                Some(t) => &mut t.name,
                None => return,
            },
        };
        self.since = now;
        match unit {
            8 => _ = name.pop(),
            // Ctrl+Backspace.
            127 => name.clear(),
            9 | 13 | 27 => self.end_edit(),
            0..32 => {}
            0xD800..0xDC00 => self.half = Some(unit),
            _ => {
                let pair = [self.half.take().unwrap_or(0), unit];
                let units = if pair[0] == 0 { &pair[1..] } else { &pair[..] };
                if name.chars().count() < NAME_MAX {
                    name.extend(char::decode_utf16(units.iter().copied()).flatten());
                }
            }
        }
    }

    // ---- Scelta ----

    fn set(&mut self, secs: u32) {
        self.glide = 0.0;
        self.length = secs.clamp(MIN, MAX);
        self.rule.target = self.length as f32 / 60.0;
    }

    /// Segue il righello: conta il minuto più vicino al segno.
    fn follow(&mut self) {
        self.length = (self.rule.x.round() as u32 * 60).clamp(60, MAX);
        self.rule.target = self.length as f32 / 60.0;
    }

    /// Ferma il lancio dove si trova.
    fn halt(&mut self) {
        if self.glide != 0.0 {
            self.follow();
            self.glide = 0.0;
        }
    }

    fn nudge(&mut self, part: usize, up: bool) {
        let s = self.length;
        self.set(match (part, up) {
            (0, true) => s + 60,
            // Sotto il minuto restano i secondi già scelti.
            (0, false) if s >= 120 => s - 60,
            (0, false) => s,
            (_, true) => s / 5 * 5 + 5,
            (_, false) => s.div_ceil(5) * 5 - 5,
        });
    }

    pub fn wheel(&mut self, over: Option<Touch>, notches: f32) {
        if self.mode() == Mode::Pick && self.drag.is_none() && notches != 0.0 {
            self.nudge(matches!(over, Some(Touch::Part(1, _))) as usize, notches > 0.0);
        }
    }

    fn minutes_width(&self) -> f32 {
        (12.0 + 6.0 * self.face.wide.target) * PITCH
    }

    fn part(&self, i: usize) -> Rect {
        let w = self.minutes_width();
        if i == 0 {
            rect(16.0, 54.0, w + 4.0, 76.0)
        } else {
            rect(18.0 + w + 2.0 * PITCH, 54.0, 11.0 * PITCH + 8.0, 76.0)
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Touch> {
        match self.mode() {
            Mode::Pick => {
                let fixed = [(RESET, Touch::Reset), (START, Touch::Start), (RULER, Touch::Ruler), (NAME, Touch::Name)];
                fixed
                    .into_iter()
                    .find(|f| f.0.has(x, y))
                    .map(|f| f.1)
                    .or((0..PRESETS.len()).find(|i| chip(*i).has(x, y)).map(Touch::Preset))
                    .or((0..FULL).find(|i| swatch(*i).has(x, y) && !self.used(*i)).map(Touch::Swatch))
                    .or((0..2).find(|i| self.part(*i).has(x, y)).map(|i| Touch::Part(i, y < DIGITS)))
            }
            Mode::Solo => {
                let all = [
                    (RESET, Touch::Reset),
                    (START, Touch::Flip(0)),
                    (SOLO_NEW, Touch::New),
                    (SOLO_NAME, Touch::Rename(0)),
                ];
                all.into_iter().find(|f| f.0.has(x, y)).map(|f| f.1)
            }
            Mode::List => {
                let n = self.count();
                if n < FULL && rect(16.0, row(n), 448.0, ROW + 4.0).has(x, y) {
                    return Some(Touch::New);
                }
                let i = (0..n).find(|i| rect(16.0, row(*i), 448.0, ROW).has(x, y))?;
                Some(match row(i) {
                    r if flip_at(r).has(x, y) => Touch::Flip(i),
                    r if shut_at(r).has(x, y) => Touch::Shut(i),
                    _ if x < 176.0 => Touch::Rename(i),
                    _ => Touch::Row(i),
                })
            }
        }
    }

    pub fn press(&mut self, t: Touch, x: f32, now: Instant) {
        self.end_edit();
        match t {
            Touch::Reset if self.adding => {
                self.adding = false;
                self.name.clear();
            }
            Touch::Reset if self.count() == 0 => self.name.clear(),
            Touch::Reset => self.take_back(0, true),
            Touch::Start => self.start(now),
            Touch::Preset(i) => self.set(PRESETS[i] * 60),
            Touch::Part(i, up) => self.nudge(i, up),
            Touch::Ruler => {
                self.glide = 0.0;
                self.drag = Some(Drag { x, from: self.rule.x, moved: false, trail: vec![(now, self.rule.x)] });
            }
            Touch::Name => self.write(Edit::Draft, now),
            Touch::Swatch(i) => self.color = i,
            Touch::New => {
                self.adding = true;
                if self.used(self.color) {
                    self.color = self.free();
                }
            }
            Touch::Flip(i) => {
                let alone = !self.running();
                if let Some(t) = self.place(i) {
                    t.flip(now);
                    if alone && let State::Running(end) = t.state {
                        // Riparte dalla frazione di secondo a cui era fermo.
                        let part = end.saturating_duration_since(now).subsec_nanos() as u64;
                        self.beat = now + Duration::from_nanos(part);
                        if part > 0 {
                            self.beat -= Duration::from_secs(1);
                        }
                    }
                }
            }
            Touch::Shut(i) => self.take_back(i, false),
            Touch::Rename(i) => {
                if let Some(id) = self.place(i).map(|t| t.id) {
                    self.write(Edit::One(id), now);
                }
            }
            Touch::Row(_) => {}
        }
    }

    pub fn drag(&mut self, x: f32, now: Instant) {
        let Some(d) = &mut self.drag else { return };
        let dx = x - d.x;
        d.moved |= dx.abs() > 3.0;
        if d.moved {
            let at = (d.from - dx / STEP).clamp(1.0, TOP_MINUTE);
            d.trail.retain(|p| now.duration_since(p.0) < Duration::from_millis(80));
            d.trail.push((now, at));
            self.rule.target = at;
            self.rule.snap();
            self.follow();
        }
    }

    /// Lasciato il righello: prosegue da solo, o va al minuto toccato.
    pub fn release(&mut self, now: Instant) {
        let Some(d) = self.drag.take() else { return };
        if !d.moved {
            let m = (d.from + (d.x - MID) / STEP).round().clamp(1.0, TOP_MINUTE);
            return self.set(m as u32 * 60);
        }
        let Some((t, x)) = d.trail.iter().find(|p| now.duration_since(p.0) < Duration::from_millis(80)) else { return };
        let dt = now.duration_since(*t).as_secs_f32();
        if dt > 0.01 {
            self.glide = ((self.rule.x - x) / dt).clamp(-120.0, 120.0);
        }
    }

    // ---- Movimento ----

    /// Aggiorna gli arrivi delle animazioni. Se non si vede, niente si muove.
    pub fn aim(&mut self, now: Instant, visible: bool, over: Option<Touch>) {
        if visible && !self.visible {
            // Riaprendo si torna ai timer in corso; il nome iniziato resta.
            self.adding = false;
            self.snap();
        }
        self.visible = visible;
        if !visible {
            self.end_edit();
        }
        let mode = self.mode();
        for (s, m) in self.modes.iter_mut().zip([Mode::Pick, Mode::Solo, Mode::List]) {
            s.target = (m == mode) as u8 as f32;
        }
        self.face.aim(self.length);
        let secs: Vec<u32> = self.alive().map(|t| self.shown(t, now)).collect();
        for (i, (t, s)) in self.list.iter_mut().filter(|t| !t.gone).zip(secs).enumerate() {
            t.y.target = row(i);
            t.face.aim(s);
        }
        if mode == Mode::Solo {
            let first = self.alive().next().map_or(0, |t| t.id);
            self.solo = first;
        }
        self.end.target = row(self.count());
        self.ring.target = self.color as f32;
        let preset = PRESETS.iter().position(|m| m * 60 == self.length);
        if let Some(i) = preset {
            self.pill.target = i as f32;
            // Se era spento si accende già al suo posto, senza attraversare la fila.
            if self.lit.x < 0.05 {
                self.pill.snap();
            }
        }
        self.lit.target = preset.is_some() as u8 as f32;
        for i in 0..2 {
            let on = mode == Mode::Pick && matches!(over, Some(Touch::Part(p, _)) if p == i);
            self.focus[i].target = on as u8 as f32;
        }
        if !visible {
            self.snap();
        }
    }

    fn springs(&mut self) -> impl Iterator<Item = &mut Spring> {
        let rows = self.list.iter_mut().flat_map(|t| [&mut t.y, &mut t.shown]);
        let fixed = [&mut self.pill, &mut self.lit, &mut self.ring, &mut self.end];
        fixed.into_iter().chain(&mut self.modes).chain(&mut self.focus).chain(rows)
    }

    pub fn step(&mut self, dt: f32) {
        if self.glide.abs() > SLOW {
            let x = self.rule.x + self.glide * dt;
            self.rule.target = x.clamp(1.0, TOP_MINUTE);
            self.rule.snap();
            self.glide *= (-dt * 5.0).exp();
            if x <= 1.0 || x >= TOP_MINUTE {
                self.glide = 0.0;
            }
            self.follow();
            // La molla finale riparte alla stessa velocità: nessuno scatto.
            if self.glide.abs() <= SLOW {
                self.rule.push(self.glide);
                self.glide = 0.0;
            }
        } else if !self.drag.as_ref().is_some_and(|d| d.moved) {
            self.glide = 0.0;
            self.rule.step(dt, 0.002);
        }
        self.springs().for_each(|s| s.step(dt, 0.004));
        self.face.step(dt);
        self.list.iter_mut().for_each(|t| t.face.step(dt));
        self.list.retain(|t| !(t.gone && t.shown.x < 0.02));
    }

    pub fn snap(&mut self) {
        self.halt();
        self.drag = None;
        self.rule.snap();
        self.springs().for_each(Spring::snap);
        self.face.snap();
        self.list.retain(|t| !t.gone);
        self.list.iter_mut().for_each(|t| t.face.snap());
    }

    pub fn moving(&self) -> bool {
        let held = self.drag.as_ref().is_some_and(|d| d.moved);
        let fixed = [&self.pill, &self.lit, &self.ring, &self.end];
        self.glide != 0.0
            || (!held && !self.rule.settled())
            || fixed.into_iter().chain(&self.modes).chain(&self.focus).any(|s| !s.settled())
            || self.face.moving()
            || self.list.iter().any(|t| t.gone || !t.y.settled() || !t.shown.settled() || t.face.moving())
    }

    // ---- Disegno ----

    pub fn draw(&self, g: &mut Gfx, now: Instant, over: Option<Touch>) {
        let base = g.alpha;
        // La schermata che va via sparisce prima che l'altra compaia del tutto.
        let [pick, solo, list] = self.modes.map(|m| base * ((m.x - 0.35) / 0.65).clamp(0.0, 1.0));
        if pick > 0.0 {
            g.alpha = pick;
            self.draw_pick(g, now, pick, over);
        }
        if let Some(t) = self.list.iter().find(|t| t.id == self.solo).filter(|_| solo > 0.0) {
            g.alpha = solo;
            self.draw_solo(g, now, solo, t, over);
        }
        if list > 0.0 {
            g.alpha = list;
            self.draw_list(g, now, list, over);
        }
        g.alpha = base;
    }

    fn button(g: &mut Gfx, r: Rect, label: &str, main: bool, over: bool) {
        let c = match (main, over) {
            (true, false) => fg(),
            (true, true) => pressed(),
            (false, false) => surface(),
            (false, true) => raised(),
        };
        g.fill(r, r.h / 2.0, c);
        g.text(label, r, 13.0, true, Align::Center, if main { bg() } else { fg() });
    }

    /// Nome che si sta scrivendo, con il cursore dopo l'ultima lettera.
    fn typed(&self, g: &mut Gfx, now: Instant, name: &str, r: Rect) {
        g.text(name, r, 13.0, true, Align::Left, fg());
        if self.caret(now) {
            let x = r.x + g.text_width(name, 13.0, true).min(r.w) + 1.5;
            g.fill(rect(x, r.y + r.h / 2.0 - 8.0, 1.6, 16.0), 0.8, fg());
        }
    }

    fn draw_pick(&self, g: &mut Gfx, now: Instant, base: f32, over: Option<Touch>) {
        let p = g.pitch(PITCH);
        let x = g.px(22.0);
        let focus = self.focus.map(|f| f.x.clamp(0.0, 1.0));
        let light = |f: f32| 1.0 - 0.55 * f;
        self.face.draw(g, x, DIGITS, p, base, [light(focus[1]), light(focus[0])]);
        // Frecce sopra e sotto la parte che si sta cambiando.
        let shift = self.face.wide.x * 6.0;
        let middle = [x + (shift + 11.0) / 2.0 * p, x + (shift + 19.5) * p];
        for (i, f) in focus.into_iter().enumerate().filter(|f| f.1 > 0.01) {
            g.alpha = base * f;
            for up in [true, false] {
                let (side, c) = (if up { -1.0 } else { 1.0 }, if over == Some(Touch::Part(i, up)) { fg() } else { muted() });
                for k in -2..=2 {
                    let k = k as f32;
                    g.dot(middle[i] + k * 3.4, DIGITS + side * (36.0 - k.abs() * 2.6 - (1.0 - f) * 6.0), 2.8, c);
                }
            }
        }
        g.alpha = base;
        let back = if self.count() > 0 { tr(["Annulla", "Cancel"]) } else { tr(["Azzera", "Reset"]) };
        Self::button(g, RESET, back, false, over == Some(Touch::Reset));
        Self::button(g, START, tr(["Avvia", "Start"]), true, over == Some(Touch::Start));
        self.draw_ruler(g, base);
        self.draw_presets(g, base, over);
        self.draw_label(g, now, base, over);
    }

    /// Nome a sinistra, colori a destra.
    fn draw_label(&self, g: &mut Gfx, now: Instant, base: f32, over: Option<Touch>) {
        let writing = self.edit == Some(Edit::Draft);
        g.fill(NAME, 16.0, if writing || over == Some(Touch::Name) { raised() } else { surface() });
        g.dot(34.0, 238.0, 8.0, color(self.color));
        let r = rect(48.0, NAME.y, 236.0, NAME.h);
        if writing {
            self.typed(g, now, &self.name, r);
        } else if self.name.is_empty() {
            g.text(tr(["Nome, se vuoi", "Name (optional)"]), r, 13.0, false, Align::Left, muted());
        } else {
            g.text(&self.name, r, 13.0, true, Align::Left, fg());
        }
        for i in 0..FULL {
            let r = swatch(i);
            g.alpha = base * if self.used(i) { 0.22 } else { 1.0 };
            g.dot(r.x + 15.0, r.y + 16.0, if over == Some(Touch::Swatch(i)) { 17.0 } else { 15.0 }, color(i));
        }
        g.alpha = base;
        let x = swatch(0).x + self.ring.x * 30.0;
        g.stroke(rect(x + 3.0, 226.0, 24.0, 24.0), 12.0, 2.0, false, fg());
    }

    fn draw_solo(&self, g: &mut Gfx, now: Instant, base: f32, t: &One, over: Option<Touch>) {
        let p = g.pitch(PITCH);
        let x = g.px(22.0);
        t.face.draw(g, x, DIGITS, p, base, [1.0; 2]);
        Self::button(g, RESET, tr(["Azzera", "Reset"]), false, over == Some(Touch::Reset));
        let going = matches!(t.state, State::Running(_));
        let label = if going { tr(["Pausa", "Pause"]) } else { tr(["Avvia", "Start"]) };
        Self::button(g, START, label, true, over == Some(Touch::Flip(0)));
        let k = t.remaining(now).as_secs_f32() / t.length as f32;
        g.row(16.0, 138.0, 50, (k * 50.0).ceil() as usize, 5.0, 9.04, color(t.color));
        g.dot(22.0, 170.0, 8.0, color(t.color));
        let r = rect(36.0, SOLO_NAME.y, 270.0, SOLO_NAME.h);
        if self.edit == Some(Edit::One(t.id)) {
            self.typed(g, now, &t.name, r);
        } else {
            let c = if over == Some(Touch::Rename(0)) { fg() } else { muted() };
            g.text(&t.title(), r, 13.0, true, Align::Left, c);
        }
        Self::button(g, SOLO_NEW, tr(["Nuovo", "New"]), false, over == Some(Touch::New));
    }

    fn draw_list(&self, g: &mut Gfx, now: Instant, base: f32, over: Option<Touch>) {
        let mut place = 0;
        for t in &self.list {
            let i = if t.gone { usize::MAX } else { place };
            place += !t.gone as usize;
            let (y, k) = (t.y.x, base * t.shown.x.clamp(0.0, 1.0));
            let cy = y + ROW / 2.0;
            let c = color(t.color);
            let on = matches!(over, Some(Touch::Flip(r) | Touch::Shut(r) | Touch::Rename(r) | Touch::Row(r)) if r == i);
            g.alpha = k;
            if on {
                g.fill(rect(8.0, y + 1.0, 464.0, ROW - 2.0), 18.0, bg().mix(surface(), 0.65));
            }
            g.dot(26.0, cy, if t.state == State::Done { 10.0 } else { 8.0 }, c);
            if self.edit == Some(Edit::One(t.id)) {
                self.typed(g, now, &t.name, rect(42.0, y, 236.0, ROW));
            } else {
                g.text(&t.title(), rect(42.0, y, 134.0, ROW), 13.0, true, Align::Left, fg());
                if t.state == State::Done {
                    g.text(tr(["Finito", "Done"]), rect(186.0, y, 100.0, ROW), 12.0, false, Align::Left, muted());
                } else {
                    let left = t.remaining(now).as_secs_f32() / t.length as f32;
                    g.row(186.0, cy, 18, (left * 18.0).ceil() as usize, 3.6, 6.4, c);
                }
            }
            let p = g.pitch(SMALL);
            let x = g.px(382.0 - t.face.width(p));
            let light = if matches!(t.state, State::Paused(_)) { 0.5 } else { 1.0 };
            t.face.draw(g, x, cy, p, k, [light; 2]);
            let flip: &[&str] = match t.state {
                State::Running(_) => &PAUSE,
                State::Paused(_) => &PLAY,
                State::Done => &AGAIN,
            };
            for (r, icon, hot) in [
                (flip_at(y), flip, over == Some(Touch::Flip(i))),
                (shut_at(y), &SHUT[..], over == Some(Touch::Shut(i))),
            ] {
                g.fill(r, 15.0, if hot { raised() } else { surface() });
                g.icon(icon, r.x + 15.0, r.y + 15.0, 2.3, if hot { fg() } else { muted().mix(fg(), 0.6) });
            }
        }
        g.alpha = base;
        if self.count() < FULL {
            let r = rect(16.0, self.end.x + 5.0, 448.0, ROW - 4.0);
            let hot = over == Some(Touch::New);
            let c = if hot { fg() } else { muted() };
            g.stroke(r, 17.0, 1.8, true, if hot { muted() } else { dim() });
            let label = tr(["Nuovo timer", "New timer"]);
            let w = g.text_width(label, 13.0, true);
            let x = MID - (w + 20.0) / 2.0;
            g.icon(&PLUS, x + 6.0, r.y + 17.0, 2.3, c);
            g.text(label, rect(x + 20.0, r.y, w + 8.0, r.h), 13.0, true, Align::Left, c);
        }
    }

    fn draw_ruler(&self, g: &mut Gfx, base: f32) {
        let at = self.rule.x;
        let (first, last) = ((at - 21.0).ceil().max(0.0) as u32, (at + 21.0).floor().min(TOP_MINUTE) as u32);
        for m in first..=last {
            let off = m as f32 - at;
            let (x, five) = (MID + off * STEP, m % 5 == 0);
            let near = (-off * off / 5.0).exp();
            g.alpha = base * ((224.0 - off.abs() * STEP) / 70.0).clamp(0.0, 1.0);
            let rest = if five { muted() } else { dim().mix(muted(), 0.35) };
            g.dot(x, RULE, if five { 5.0 } else { 3.0 } + near * 4.4, rest.mix(fg(), near));
            if five {
                let c = muted().mix(fg(), near);
                g.text(&m.to_string(), rect(x - 20.0, RULE + 10.0, 40.0, 18.0), 11.0, near > 0.5, Align::Center, c);
            }
        }
        // Il segno resta fermo: sono i minuti a passargli sotto.
        g.alpha = base;
        g.dot(MID, RULE - 15.0, 6.0, color(self.color));
    }

    fn draw_presets(&self, g: &mut Gfx, base: f32, over: Option<Touch>) {
        for i in 0..PRESETS.len() {
            g.fill(chip(i), 14.0, if over == Some(Touch::Preset(i)) { raised() } else { surface() });
        }
        let (at, lit) = (self.pill.x.clamp(0.0, PRESETS.len() as f32 - 1.0), self.lit.x.clamp(0.0, 1.0));
        let r = chip(0);
        g.alpha = base * lit;
        g.fill(rect(r.x + at * 76.0, r.y, r.w, r.h), 14.0, fg());
        g.alpha = base;
        for (i, m) in PRESETS.into_iter().enumerate() {
            let near = (1.0 - (at - i as f32).abs()).clamp(0.0, 1.0) * lit;
            g.text(&format!("{m} min"), chip(i), 12.0, true, Align::Center, fg().mix(bg(), near));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(t: &mut Timers, now: Instant) {
        for _ in 0..2000 {
            t.aim(now, true, None);
            if !t.moving() {
                return;
            }
            t.step(1.0 / 144.0);
        }
        panic!("non si ferma");
    }

    fn middle(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn touch(t: &mut Timers, r: Rect, now: Instant) -> Touch {
        let (x, y) = middle(r);
        let hit = t.hit(x, y).expect("nessun comando qui");
        t.press(hit, x, now);
        hit
    }

    fn write(t: &mut Timers, s: &str, now: Instant) {
        s.encode_utf16().for_each(|u| t.key(u, now));
    }

    #[test]
    fn ogni_comando_risponde() {
        let (mut t, now) = (Timers::new(1500, 0), Instant::now());
        for i in 0..PRESETS.len() {
            let (x, y) = middle(chip(i));
            assert_eq!(t.hit(x, y), Some(Touch::Preset(i)));
        }
        for i in 0..FULL {
            let (x, y) = middle(swatch(i));
            assert_eq!(t.hit(x, y), Some(Touch::Swatch(i)));
        }
        for i in 0..2 {
            let (x, _) = middle(t.part(i));
            assert_eq!(t.hit(x, 60.0), Some(Touch::Part(i, true)));
            assert_eq!(t.hit(x, 120.0), Some(Touch::Part(i, false)));
        }
        assert_eq!(t.hit(MID, RULE), Some(Touch::Ruler));
        t.press(Touch::Start, 0.0, now);
        assert_eq!(t.hit(MID, 130.0), None, "mentre conta il righello non c'è");
        let long = Timers::new(MAX, 0);
        assert!(long.part(1).x + long.part(1).w < RESET.x, "tre cifre non toccano i pulsanti");
    }

    #[test]
    fn piu_timer_con_nome_e_colore() {
        let (mut t, now) = (Timers::new(300, 2), Instant::now());
        assert_eq!(touch(&mut t, NAME, now), Touch::Name);
        write(&mut t, "Pastaa\u{8} 🍝 \r", now);
        assert!(!t.editing(), "Invio chiude il nome");
        assert_eq!(touch(&mut t, START, now), Touch::Start);
        settle(&mut t, now);
        assert_eq!((t.mode(), t.marks()), (Mode::Solo, vec![(2, true)]));
        assert_eq!(t.alive().next().unwrap().title(), "Pasta 🍝");
        for n in 2..=FULL {
            assert_eq!(touch(&mut t, if n == 2 { SOLO_NEW } else { rect(16.0, row(n - 1), 448.0, ROW) }, now), Touch::New);
            settle(&mut t, now);
            assert_eq!(t.mode(), Mode::Pick);
            touch(&mut t, START, now);
            settle(&mut t, now);
            assert_eq!((t.mode(), t.count()), (Mode::List, n));
        }
        let mut colors: Vec<_> = t.marks().iter().map(|m| m.0).collect();
        colors.sort();
        assert_eq!(colors, [0, 1, 2, 3, 4], "nessun colore doppio");
        assert!(row(FULL - 1) + ROW < t.height() && t.height() < 282.0);
        assert_eq!(t.hit(MID, row(FULL) + 5.0), None, "pieno: niente sesto timer");
        // Tolto il secondo, il suo colore torna libero e si riusa.
        let freed = t.alive().nth(1).unwrap().color;
        assert_eq!(touch(&mut t, shut_at(row(1)), now), Touch::Shut(1));
        settle(&mut t, now);
        touch(&mut t, rect(16.0, row(FULL - 1), 448.0, ROW), now);
        assert_eq!(t.color, freed);
        let (x, y) = middle(swatch(2));
        assert_eq!(t.hit(x, y), None, "un colore già preso non si sceglie");
        assert_eq!(touch(&mut t, RESET, now), Touch::Reset);
        assert_eq!((t.mode(), t.count()), (Mode::List, FULL - 1), "annullare non toglie gli altri");
    }

    #[test]
    fn ognuno_finisce_per_conto_suo() {
        let (mut t, now) = (Timers::new(60, 0), Instant::now());
        t.press(Touch::Start, 0.0, now);
        t.press(Touch::New, 0.0, now);
        t.set(120);
        t.press(Touch::Start, 0.0, now);
        t.press(Touch::Rename(0), 0.0, now);
        write(&mut t, "Tè", now);
        assert_eq!(t.next_end(now), Some(60));
        let at = |s| now + Duration::from_secs(s);
        assert!(t.expired(at(59)).is_empty());
        let done = t.expired(at(60));
        assert_eq!((done.len(), done[0].name.as_str(), done[0].length), (1, "Tè", 60));
        assert!(t.expired(at(61)).is_empty(), "avvisa una volta sola");
        assert_eq!(t.next_end(at(61)), Some(59));
        assert!(t.calls());
        // Da capo, e l'altro in pausa.
        t.press(Touch::Flip(0), 0.0, at(70));
        t.press(Touch::Flip(1), 0.0, at(70));
        assert_eq!(t.next_end(at(70)), Some(60));
        assert_eq!(t.marks(), [(0, true), (1, false)]);
        t.press(Touch::Shut(0), 0.0, at(71));
        assert_eq!((t.mode(), t.running()), (Mode::Solo, false));
        assert_eq!(t.alive().next().unwrap().remaining(at(500)), Duration::from_secs(50));
    }

    #[test]
    fn i_secondi_scattano_insieme() {
        let (mut t, now) = (Timers::new(60, 0), Instant::now());
        let ms = |n| now + Duration::from_millis(n);
        t.press(Touch::Start, 0.0, now);
        t.press(Touch::New, 0.0, ms(400));
        t.press(Touch::Start, 0.0, ms(400));
        let read = |t: &Timers, at| t.alive().map(|o| t.shown(o, at)).collect::<Vec<_>>();
        assert_eq!(read(&t, ms(500)), [60, 60]);
        assert_eq!(read(&t, ms(1300)), [59, 60]);
        assert_eq!(read(&t, ms(1500)), [59, 60]);
        assert_eq!(read(&t, ms(2000)), [58, 59]);
        assert_eq!(t.sleep(ms(500), true, true), Some(Duration::from_millis(501)));
        t.press(Touch::Shut(1), 0.0, ms(2000));
        t.press(Touch::Flip(0), 0.0, ms(2300));
        t.press(Touch::Flip(0), 0.0, ms(9000));
        assert_eq!((t.next_end(ms(9100)), t.next_end(ms(9700))), (Some(58), Some(57)));
        assert_eq!((t.expired(ms(66_699)).len(), t.expired(ms(66_700)).len()), (0, 1), "la fine resta esatta");
    }

    #[test]
    fn nomi_strani() {
        let (mut t, now) = (Timers::new(95, 0), Instant::now());
        write(&mut t, "ignorato", now);
        t.press(Touch::Name, 0.0, now);
        write(&mut t, &"x".repeat(99), now);
        t.key(22, now);
        assert_eq!(t.name.len(), NAME_MAX);
        t.key(127, now);
        write(&mut t, "   ", now);
        t.press(Touch::Start, 0.0, now);
        assert_eq!(t.alive().next().unwrap().title(), "01:35", "senza nome vale la durata");
    }

    #[test]
    fn da_fermo_non_sveglia_nessuno() {
        let (mut t, now) = (Timers::new(95, 0), Instant::now());
        assert_eq!(t.sleep(now, true, true), None);
        t.press(Touch::Start, 0.0, now);
        t.press(Touch::Flip(0), 0.0, now);
        assert_eq!(t.sleep(now, true, true), None, "in pausa non serve");
        t.press(Touch::Flip(0), 0.0, now);
        assert_eq!(t.sleep(now, false, false), Some(Duration::from_secs(95)), "nascosto aspetta solo la fine");
        assert!(t.sleep(now, true, true).unwrap() < Duration::from_millis(1100));
    }

    #[test]
    fn si_trascina_e_si_ferma_su_un_minuto() {
        let (mut t, now) = (Timers::new(1500, 0), Instant::now());
        settle(&mut t, now);
        t.press(Touch::Ruler, 300.0, now);
        for i in 1..=10 {
            t.drag(300.0 - i as f32 * 8.0, now + Duration::from_millis(i * 8));
        }
        let dragged = t.length();
        assert_eq!(dragged, 32 * 60);
        t.release(now + Duration::from_millis(82));
        settle(&mut t, now);
        assert!(t.length() > dragged, "il lancio prosegue");
        assert_eq!(t.length() % 60, 0);
        assert_eq!(t.rule.x, t.length() as f32 / 60.0);
        // Fermo prima di lasciare: nessun lancio.
        t.press(Touch::Ruler, 300.0, now);
        t.drag(311.0, now + Duration::from_millis(10));
        let l = t.length();
        t.release(now + Duration::from_secs(1));
        settle(&mut t, now);
        assert_eq!(t.length(), l);
        // Un tocco porta al minuto toccato.
        t.press(Touch::Ruler, MID + 4.0 * STEP, now);
        t.release(now);
        assert_eq!(t.length(), l + 240);
    }

    #[test]
    fn resta_nei_limiti() {
        let (mut t, now) = (Timers::new(1500, 0), Instant::now());
        t.press(Touch::Ruler, 0.0, now);
        t.drag(-9000.0, now);
        assert_eq!(t.length(), MAX);
        t.drag(9000.0, now);
        assert_eq!(t.length(), 60);
        t.release(now + Duration::from_millis(20));
        settle(&mut t, now);
        assert_eq!(t.length(), 60);
        t.wheel(None, -1.0);
        assert_eq!(t.length(), 60);
        for _ in 0..30 {
            t.wheel(Some(Touch::Part(1, true)), -1.0);
        }
        assert_eq!(t.length(), MIN);
        t.wheel(None, 1.0);
        assert_eq!(t.length(), 65, "i secondi restano");
        assert_eq!(Timers::new(0, 0).length(), MIN);
        assert_eq!(Timers::new(u32::MAX, 0).length(), MAX);
    }

    #[test]
    fn avvio_pausa_e_fine() {
        let (mut t, now) = (Timers::new(90, 0), Instant::now());
        t.press(Touch::Start, 0.0, now);
        let later = now + Duration::from_secs(30);
        t.press(Touch::Flip(0), 0.0, later);
        assert_eq!(t.alive().next().unwrap().remaining(later + Duration::from_secs(99)), Duration::from_secs(60));
        t.wheel(None, 1.0);
        assert_eq!(t.length(), 90, "in pausa non si cambia");
        t.press(Touch::Flip(0), 0.0, later);
        assert!(t.expired(later + Duration::from_secs(59)).is_empty());
        assert_eq!(t.expired(later + Duration::from_secs(60)).len(), 1);
        assert_eq!((t.mode(), t.length()), (Mode::Pick, 90), "da solo torna alla scelta");
    }

    #[test]
    fn avviare_durante_il_lancio_ferma_il_righello() {
        let (mut t, now) = (Timers::new(1500, 0), Instant::now());
        t.press(Touch::Ruler, 300.0, now);
        t.drag(250.0, now + Duration::from_millis(20));
        t.release(now + Duration::from_millis(21));
        t.press(Touch::Start, 0.0, now);
        let l = t.length();
        settle(&mut t, now);
        assert_eq!(t.length(), l);
        assert_eq!(t.next_end(now), Some(l));
    }
}
