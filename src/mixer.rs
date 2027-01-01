//! Volumi: quello del PC e quello di ogni app che usa l'audio.

use crate::anim::Spring;
use crate::gfx::*;
use crate::lang::tr;
use crate::sessions::{Command, Found, PC, Picture, SYSTEM};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Punti di ogni volume.
const BAR: f32 = 186.0;
const DOTS: usize = 26;
const PITCH: f32 = 8.6;
const LONG: f32 = (DOTS - 1) as f32 * PITCH;
const PC_Y: f32 = 50.0;
const LIST: Rect = rect(0.0, 94.0, 480.0, ROW * SEEN as f32);
const ROW: f32 = 32.0;
/// App visibili insieme.
const SEEN: usize = 5;
/// Dopo un cambio fatto qui, per un attimo non si ascolta Windows: risponderebbe col valore di prima.
const ECHO: Duration = Duration::from_millis(500);

pub const SPEAKER: [&str; 7] = ["...#...", "..##.#.", "####..#", "####..#", "####..#", "..##.#.", "...#..."];
pub const MUTED: [&str; 7] = ["...#...", "..##...", "####...", "####...", "####...", "..##...", "...#..."];
const WINDOW: [&str; 5] = ["##.##", "##.##", ".....", "##.##", "##.##"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Touch {
    /// L'icona: muto sì o no.
    Icon(u64),
    Bar(u64),
    /// Il resto della riga.
    Name(u64),
}

impl Touch {
    fn id(self) -> u64 {
        let (Touch::Icon(id) | Touch::Bar(id) | Touch::Name(id)) = self;
        id
    }
}

struct Row {
    id: u64,
    name: String,
    icon: Option<Arc<Picture>>,
    vol: f32,
    mute: bool,
    /// Suono di adesso, da 0 a 1.
    level: f32,
    changed: Option<Instant>,
    alive: bool,
    x: Spring,
    on: Spring,
    big: Spring,
}

impl Row {
    fn new(f: Found) -> Self {
        let mut on = Spring::new(0.0);
        on.target = 1.0;
        Self {
            id: f.id,
            name: f.name,
            icon: f.icon,
            vol: f.vol,
            mute: f.mute,
            level: 0.0,
            changed: None,
            alive: true,
            x: Spring::new(f.vol),
            on,
            big: Spring::new(0.0),
        }
    }

    fn set(&mut self, vol: f32, mute: bool, now: Instant) {
        if self.changed.is_none_or(|t| now.duration_since(t) > ECHO) {
            (self.vol, self.mute) = (vol, mute);
            self.x.target = vol;
        }
    }
}

pub struct Mixer {
    pc: Row,
    apps: Vec<Row>,
    visible: bool,
    /// Elenco ancora quello dell'ultima volta.
    stale: bool,
    first: usize,
    roll: Spring,
    drag: Option<u64>,
    out: Vec<Command>,
}

impl Mixer {
    pub fn new() -> Self {
        let mut pc = Row::new(Found { id: PC, name: "PC".into(), icon: None, vol: 0.0, mute: false, active: false });
        pc.on.snap();
        Self { pc, apps: Vec::new(), visible: false, stale: true, first: 0, roll: Spring::new(0.0), drag: None, out: Vec::new() }
    }

    fn alive(&self) -> impl Iterator<Item = &Row> {
        self.apps.iter().filter(|a| a.alive)
    }

    fn last(&self) -> usize {
        self.alive().count().saturating_sub(SEEN)
    }

    pub fn height(&self) -> f32 {
        LIST.y + ROW * self.alive().count().clamp(1, SEEN) as f32 + 10.0
    }

    fn row(&mut self, id: u64) -> Option<&mut Row> {
        if id == PC { Some(&mut self.pc) } else { self.apps.iter_mut().find(|a| a.id == id && a.alive) }
    }

    // ---- Dati da Windows ----

    pub fn set_pc(&mut self, vol: f32, mute: bool, now: Instant) {
        self.pc.set(vol, mute, now);
    }

    pub fn pc_volume(&self) -> f32 {
        if self.pc.mute { 0.0 } else { self.pc.vol }
    }

    pub fn pc_muted(&self) -> bool {
        self.pc.mute || self.pc.vol == 0.0
    }

    pub fn set_apps(&mut self, mut list: Vec<Found>, now: Instant) {
        if !self.visible {
            return;
        }
        if std::mem::take(&mut self.stale) {
            // All'apertura: prima chi suona, poi gli altri per nome.
            list.sort_by_key(|f| (f.id == SYSTEM, !f.active, f.name.to_lowercase()));
            self.apps = list.into_iter().map(Row::new).collect();
            self.apps.iter_mut().for_each(|a| a.on.snap());
            return;
        }
        for a in &mut self.apps {
            a.alive = list.iter().any(|f| f.id == a.id);
            a.on.target = a.alive as u8 as f32;
        }
        for f in list {
            match self.apps.iter_mut().find(|a| a.id == f.id) {
                Some(a) => {
                    a.set(f.vol, f.mute, now);
                    a.icon = f.icon.or(a.icon.take());
                }
                None => {
                    // Chi arriva dopo va in fondo, ma prima dei suoni di Windows.
                    let at = self.apps.iter().position(|a| a.id == SYSTEM).unwrap_or(self.apps.len());
                    self.apps.insert(at, Row::new(f));
                }
            }
        }
        if self.drag.is_some_and(|id| self.row(id).is_none()) {
            self.drag = None;
        }
        self.scroll(0);
    }

    /// Il suono di adesso. Sale in fretta e scende piano, come un vero indicatore.
    pub fn set_levels(&mut self, pc: f32, apps: &[(u64, f32)]) {
        let ease = |r: &mut Row, want: f32| {
            let want = if r.mute { 0.0 } else { want.clamp(0.0, 1.0).sqrt() };
            r.level += (want - r.level) * if want > r.level { 0.65 } else { 0.28 };
            if r.level < 0.01 {
                r.level = 0.0;
            }
        };
        ease(&mut self.pc, pc);
        for a in &mut self.apps {
            ease(a, apps.iter().find(|l| l.0 == a.id).map_or(0.0, |l| l.1));
        }
    }

    // ---- Comandi ----

    /// Ciò che va detto a Windows.
    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.out)
    }

    fn change(&mut self, id: u64, vol: f32, now: Instant) {
        // A passi dell'uno per cento, come si legge a destra.
        let vol = (vol.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let held = self.drag == Some(id);
        let Some(r) = self.row(id) else { return };
        let same = r.vol == vol && !r.mute;
        (r.vol, r.mute, r.changed) = (vol, false, Some(now));
        r.x.target = vol;
        if held {
            // Trascinando, il punto sta sotto il mouse.
            r.x.snap();
        }
        if !same {
            self.out.push(Command::Volume(id, vol));
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Touch> {
        let id = if (PC_Y..PC_Y + ROW).contains(&y) {
            PC
        } else if LIST.has(x, y) {
            self.alive().nth(((y - LIST.y) / ROW) as usize + self.first)?.id
        } else {
            return None;
        };
        Some(match x {
            _ if x < 46.0 => Touch::Icon(id),
            _ if (BAR - 8.0..BAR + LONG + 14.0).contains(&x) => Touch::Bar(id),
            _ => Touch::Name(id),
        })
    }

    pub fn press(&mut self, t: Touch, x: f32, now: Instant) {
        match t {
            Touch::Icon(id) => {
                if let Some(r) = self.row(id) {
                    (r.mute, r.changed) = (!r.mute, Some(now));
                    let c = Command::Mute(id, r.mute);
                    self.out.push(c);
                }
            }
            Touch::Bar(id) => {
                // Il primo tocco scivola fin lì, poi il punto segue il mouse.
                self.change(id, (x - BAR - 2.0) / LONG, now);
                self.drag = Some(id);
            }
            Touch::Name(_) => {}
        }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn drag(&mut self, x: f32, now: Instant) {
        if let Some(id) = self.drag {
            self.change(id, (x - BAR - 2.0) / LONG, now);
        }
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    fn scroll(&mut self, by: i32) {
        self.first = (self.first as i32 + by).clamp(0, self.last() as i32) as usize;
        self.roll.target = self.first as f32;
    }

    /// Sui punti regola, sui nomi scorre. `true` se sotto il mouse ora c'è altro.
    pub fn wheel(&mut self, over: Option<Touch>, notches: f32, now: Instant) -> bool {
        match over {
            Some(Touch::Bar(id) | Touch::Icon(id) | Touch::Name(id)) if id == PC || matches!(over, Some(Touch::Bar(_))) => {
                if let Some(r) = self.row(id) {
                    let v = r.vol + notches * 0.02;
                    self.change(id, v, now);
                }
                false
            }
            _ => {
                self.scroll(-notches.signum() as i32);
                true
            }
        }
    }

    // ---- Movimento ----

    pub fn aim(&mut self, visible: bool, over: Option<Touch>) {
        if visible != self.visible {
            self.visible = visible;
            self.stale = true;
            self.drag = None;
            self.first = 0;
            self.roll = Spring::new(0.0);
            self.apps.retain(|a| a.alive);
            self.rows().for_each(|r| {
                r.level = 0.0;
                r.on.snap();
                r.x.snap();
            });
        }
        let drag = self.drag;
        self.rows().for_each(|r| {
            let on = drag == Some(r.id) || drag.is_none() && over == Some(Touch::Bar(r.id));
            r.big.target = on as u8 as f32;
        });
    }

    fn rows(&mut self) -> impl Iterator<Item = &mut Row> {
        std::iter::once(&mut self.pc).chain(&mut self.apps)
    }

    pub fn step(&mut self, dt: f32) {
        self.roll.step(dt, 0.002);
        self.rows().for_each(|r| {
            r.x.step(dt, 0.0005);
            r.on.step(dt, 0.004);
            r.big.step(dt, 0.004);
        });
        self.apps.retain(|a| a.alive || !a.on.settled());
    }

    pub fn snap(&mut self) {
        self.roll.snap();
        self.rows().for_each(|r| [&mut r.x, &mut r.on, &mut r.big].into_iter().for_each(Spring::snap));
        self.apps.retain(|a| a.alive);
    }

    pub fn moving(&self) -> bool {
        let still = |r: &Row| r.x.settled() && r.on.settled() && r.big.settled();
        !(self.roll.settled() && still(&self.pc) && self.apps.iter().all(still))
    }

    // ---- Disegno ----

    pub fn draw(&self, g: &mut Gfx, over: Option<Touch>) {
        let base = g.alpha;
        let over = match self.drag {
            Some(id) => Some(Touch::Bar(id)),
            None => over,
        };
        self.draw_row(g, &self.pc, PC_Y, base, over);
        for i in 0..52 {
            g.dot(18.0 + i as f32 * 8.7, 88.0, 1.6, dim());
        }
        let still = self.roll.settled() && self.apps.iter().all(|a| a.on.settled());
        let clipped = !still && g.clip(LIST, 0.0);
        let mut y = LIST.y - self.roll.x * ROW;
        for a in &self.apps {
            let on = a.on.x.clamp(0.0, 1.0);
            if y > LIST.y - ROW + 0.5 && y < LIST.y + LIST.h - 0.5 {
                self.draw_row(g, a, y - (1.0 - on) * 8.0, base * ((on - 0.4) / 0.6).clamp(0.0, 1.0), over);
            }
            y += ROW * on;
        }
        g.alpha = base;
        if clipped {
            g.unclip();
        }
        let n = self.alive().count();
        if n == 0 && !self.stale {
            let s = tr(["Nessuna app sta usando l'audio", "No app is using audio"]);
            g.text(s, rect(18.0, LIST.y, 444.0, ROW), 12.0, false, Align::Left, muted());
        }
        if n > SEEN {
            for i in 0..n {
                let on = (i as f32 - self.roll.x + 1.0).min(self.roll.x + SEEN as f32 - i as f32).clamp(0.0, 1.0);
                let y = LIST.y + LIST.h / 2.0 + (i as f32 - (n - 1) as f32 / 2.0) * 7.0;
                g.dot(472.0, y, 3.0, dim().mix(fg(), on));
            }
        }
    }

    fn draw_row(&self, g: &mut Gfx, r: &Row, y: f32, alpha: f32, over: Option<Touch>) {
        if alpha < 0.01 {
            return;
        }
        g.alpha = alpha;
        let cy = y + ROW / 2.0;
        let quiet = r.mute || r.vol == 0.0;
        let pointed = over == Some(Touch::Icon(r.id));
        if pointed {
            g.dot(28.0, cy, 28.0, raised());
        }
        if r.mute || pointed || r.id == PC {
            let (icon, c) = if quiet { (&MUTED, accent()) } else { (&SPEAKER, fg()) };
            g.icon(icon, 28.0, cy, 2.5, c);
        } else {
            g.alpha = alpha * if quiet { 0.35 } else { 1.0 };
            let tile = rect(17.0, cy - 11.0, 22.0, 22.0);
            match &r.icon {
                Some(p) => g.picture(r.id, p.size, &p.px, tile),
                None => {
                    g.fill(tile, 7.0, raised());
                    if r.id == SYSTEM {
                        g.icon(&WINDOW, 28.0, cy, 2.4, fg());
                    } else {
                        let first: String = r.name.chars().take(1).flat_map(char::to_uppercase).collect();
                        g.text(&first, tile, 12.0, true, Align::Center, fg());
                    }
                }
            }
            g.alpha = alpha;
        }
        let name = if r.id == SYSTEM { tr(["Suoni di Windows", "Windows sounds"]) } else { &r.name };
        g.text(name, rect(52.0, y, BAR - 62.0, ROW), 13.0, true, Align::Left, if quiet { muted() } else { fg() });
        // I punti accesi sono il volume, quelli pieni il suono di adesso.
        let head = r.x.x.clamp(0.0, 1.0) * (DOTS - 1) as f32;
        let sound = if r.mute { 0.0 } else { r.level * head };
        let soft = muted().mix(fg(), 0.22);
        for i in 0..DOTS {
            let near = |v: f32| (v - i as f32 + 0.5).clamp(0.0, 1.0);
            let on = near(head) * if r.mute { 0.25 } else { 1.0 };
            // A zero non c'è niente di acceso.
            let c = dim().mix(soft, on).mix(fg(), if sound > 0.0 { near(sound) * near(head) } else { 0.0 });
            g.dot(BAR + 2.0 + i as f32 * PITCH, cy, 4.0, c);
        }
        let c = if r.mute { dim().mix(muted(), 0.5) } else { fg() };
        g.dot(BAR + 2.0 + head * PITCH, cy, 7.0 + 2.6 * r.big.x.clamp(0.0, 1.2), c);
        let s = if r.mute { tr(["Muto", "Muted"]).into() } else { format!("{:.0}%", r.vol * 100.0) };
        let c = if over.is_some_and(|t| t.id() == r.id) { fg() } else { muted() };
        g.text(&s, rect(BAR + LONG + 16.0, y, 462.0 - BAR - LONG - 16.0, ROW), 12.0, false, Align::Right, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: u64, name: &str, vol: f32, active: bool) -> Found {
        Found { id, name: name.into(), icon: None, vol, mute: false, active }
    }

    fn open(list: Vec<Found>) -> (Mixer, Instant) {
        let (mut m, t) = (Mixer::new(), Instant::now());
        m.aim(true, None);
        m.set_apps(list, t);
        (m, t)
    }

    fn settle(m: &mut Mixer) {
        for _ in 0..2000 {
            if !m.moving() {
                return;
            }
            m.step(1.0 / 144.0);
        }
        panic!("non si ferma");
    }

    fn x(v: f32) -> f32 {
        BAR + 2.0 + LONG * v
    }

    #[test]
    fn ordine_e_altezza() {
        let (mut m, t) = open(vec![app(SYSTEM, "", 1.0, false), app(5, "Vlc", 1.0, false), app(6, "Brave", 0.5, true)]);
        assert_eq!(m.alive().map(|a| a.id).collect::<Vec<_>>(), [6, 5, SYSTEM]);
        assert!(!m.moving(), "all'apertura l'elenco è già lì");
        let h = m.height();
        m.set_apps(vec![app(SYSTEM, "", 1.0, false), app(6, "Brave", 0.5, true), app(7, "Steam", 0.5, true), app(8, "Zoom", 0.5, true)], t);
        assert_eq!(m.alive().map(|a| a.id).collect::<Vec<_>>(), [6, 7, 8, SYSTEM]);
        assert_eq!(m.height(), h + ROW);
        settle(&mut m);
        assert_eq!(m.apps.len(), 4, "chi ha chiuso non resta in memoria");
        m.set_apps(vec![], t);
        assert_eq!(m.height(), LIST.y + ROW + 10.0);
    }

    #[test]
    fn trascinare_e_muto() {
        let (mut m, t) = open(vec![app(5, "Brave", 0.5, true)]);
        let y = LIST.y + 10.0;
        let bar = m.hit(x(0.3), y).unwrap();
        assert_eq!(bar, Touch::Bar(5));
        m.press(bar, x(0.3), t);
        m.drag(x(0.3), t);
        m.drag(x(2.0), t);
        m.release();
        m.drag(x(0.1), t);
        assert_eq!(m.take(), [Command::Volume(5, 0.3), Command::Volume(5, 1.0)], "solo i cambi veri");
        m.set_apps(vec![app(5, "Brave", 0.3, true)], t + ECHO / 2);
        assert_eq!(m.apps[0].vol, 1.0, "la risposta vecchia non conta");
        m.set_apps(vec![app(5, "Brave", 0.3, true)], t + ECHO * 2);
        assert_eq!(m.apps[0].vol, 0.3, "cambiato da fuori");
        m.press(m.hit(20.0, y).unwrap(), 20.0, t);
        m.wheel(Some(bar), 1.0, t);
        assert_eq!(m.take(), [Command::Mute(5, true), Command::Volume(5, 0.32)]);
        assert!(!m.apps[0].mute, "cambiare volume toglie il muto");
        m.press(Touch::Icon(PC), 20.0, t);
        assert_eq!(m.take(), [Command::Mute(PC, true)]);
        assert!(m.pc_muted());
    }

    #[test]
    fn scorrere() {
        let list = || (2..9).map(|i| app(i, &format!("App {i}"), 0.5, false)).collect::<Vec<_>>();
        let (mut m, t) = open(list());
        let name = m.hit(80.0, LIST.y + 1.0).unwrap();
        assert_eq!(name, Touch::Name(2));
        for _ in 0..9 {
            assert!(m.wheel(Some(name), -1.0, t));
        }
        settle(&mut m);
        assert_eq!(m.hit(80.0, LIST.y + 1.0), Some(Touch::Name(4)));
        assert!(m.take().is_empty(), "sui nomi il volume non cambia");
        m.set_apps(list().into_iter().take(3).collect(), t);
        settle(&mut m);
        assert_eq!((m.first, m.roll.x), (0, 0.0));
        m.aim(false, None);
        m.set_apps(vec![], t);
        assert_eq!(m.alive().count(), 3, "da chiuso gli avvisi in ritardo non contano");
    }

    #[test]
    fn il_suono_sale_e_si_spegne() {
        let (mut m, _) = open(vec![app(5, "Brave", 0.5, true)]);
        m.set_levels(0.5, &[(5, 1.0)]);
        assert!(m.apps[0].level > 0.5 && m.pc.level > 0.3);
        for _ in 0..40 {
            m.set_levels(0.0, &[]);
        }
        assert_eq!((m.apps[0].level, m.pc.level), (0.0, 0.0));
    }
}
