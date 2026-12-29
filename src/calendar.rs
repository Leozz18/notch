//! Calendario: mese a scorrimento, scelta rapida dell'anno, feste italiane.

use crate::anim::Spring;
use crate::dots;
use crate::gfx::*;
use crate::lang::{self, Text, tr};

/// Colonne e righe dei giorni.
const CW: f32 = 36.0;
const CH: f32 = 26.0;
const GRID: Rect = rect(212.0, 104.0, 7.0 * CW, 6.0 * CH);
const HEAD: Rect = rect(212.0, 54.0, 184.0, 28.0);
const TITLE: Rect = rect(216.0, 54.0, 150.0, 28.0);
const PREV: Rect = rect(402.0, 54.0, 28.0, 28.0);
const NEXT: Rect = rect(434.0, 54.0, 28.0, 28.0);
const TODAY: Rect = rect(22.0, 222.0, 78.0, 30.0);
pub const HEIGHT: f32 = 268.0;
const PITCH: f32 = 6.4;
const CELLS: usize = 70;

/// I mesi si contano di fila dall'anno zero.
const FIRST: i32 = 1900 * 12;
const LAST: i32 = 2199 * 12 + 11;

const UP: [&str; 3] = ["..#..", ".#.#.", "#...#"];
const DOWN: [&str; 3] = ["#...#", ".#.#.", "..#.."];

const MONTHS: [Text; 12] = [
    ["Gennaio", "January"],
    ["Febbraio", "February"],
    ["Marzo", "March"],
    ["Aprile", "April"],
    ["Maggio", "May"],
    ["Giugno", "June"],
    ["Luglio", "July"],
    ["Agosto", "August"],
    ["Settembre", "September"],
    ["Ottobre", "October"],
    ["Novembre", "November"],
    ["Dicembre", "December"],
];
const DAYS: [Text; 7] = [
    ["Lunedì", "Monday"],
    ["Martedì", "Tuesday"],
    ["Mercoledì", "Wednesday"],
    ["Giovedì", "Thursday"],
    ["Venerdì", "Friday"],
    ["Sabato", "Saturday"],
    ["Domenica", "Sunday"],
];

/// Numero del giorno: 0 è il primo gennaio 1970. Il mese va da 0 a 11.
pub fn day(year: i32, month: i32, day: i32) -> i32 {
    let y = year - (month < 2) as i32;
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((month + 10) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Anno, mese (0-11) e giorno.
fn date(n: i32) -> (i32, i32, i32) {
    let z = n + 719_468;
    let era = z.div_euclid(146_097);
    let d = z.rem_euclid(146_097);
    let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
    let of_year = d - (365 * y + y / 4 - y / 100);
    let m = (5 * of_year + 2) / 153;
    let month = (m + 2) % 12;
    (y + era * 400 + (month < 2) as i32, month, of_year - (153 * m + 2) / 5 + 1)
}

/// Lunedì è 0.
fn weekday(n: i32) -> i32 {
    (n + 3).rem_euclid(7)
}

fn month_of(n: i32) -> i32 {
    let (y, m, _) = date(n);
    y * 12 + m
}

fn first_of(m: i32) -> i32 {
    day(m.div_euclid(12), m.rem_euclid(12), 1)
}

fn length(m: i32) -> i32 {
    first_of(m + 1) - first_of(m)
}

/// Settimana dell'anno secondo la norma ISO, quella dei calendari europei.
fn week(n: i32) -> i32 {
    let thursday = n - weekday(n) + 3;
    (thursday - day(date(thursday).0, 0, 1)) / 7 + 1
}

fn easter(y: i32) -> i32 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let k = h + l - 7 * m + 114;
    day(y, k / 31 - 1, k % 31 + 1)
}

fn italian(n: i32) -> Option<&'static str> {
    let (y, m, d) = date(n);
    let e = easter(y);
    Some(match (d, m + 1) {
        _ if n == e => "Pasqua",
        _ if n == e + 1 => "Lunedì dell'Angelo",
        (1, 1) => "Capodanno",
        (6, 1) => "Epifania",
        (25, 4) => "Liberazione",
        (1, 5) => "Festa del Lavoro",
        (2, 6) => "Festa della Repubblica",
        (15, 8) => "Ferragosto",
        // Di nuovo festa nazionale dal 2026.
        (4, 10) if y >= 2026 => "San Francesco d'Assisi",
        (1, 11) => "Ognissanti",
        (8, 12) => "Immacolata",
        (25, 12) => "Natale",
        (26, 12) => "Santo Stefano",
        _ => return None,
    })
}

/// Le feste italiane si mostrano solo con il notch in italiano.
fn feast(n: i32) -> Option<&'static str> {
    if lang::now() == 0 { italian(n) } else { None }
}

fn away(days: i32) -> String {
    match days {
        0 => tr(["Oggi", "Today"]).into(),
        1 => tr(["Domani", "Tomorrow"]).into(),
        -1 => tr(["Ieri", "Yesterday"]).into(),
        2.. => format!("{} {days} {}", tr(["Fra", "In"]), tr(["giorni", "days"])),
        _ => format!("{} {}", -days, tr(["giorni fa", "days ago"])),
    }
}

/// Le parti che rispondono al mouse.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Touch {
    Title,
    /// Mese (o anno) prima o dopo.
    Turn(i32),
    Today,
    Day(i32),
    Month(i32),
}

pub struct Calendar {
    today: i32,
    picked: i32,
    /// Mese mostrato.
    month: i32,
    /// Si sta scegliendo il mese dentro l'anno.
    years: bool,
    visible: bool,
    roll: f32,
    /// Quanto manca al mese e all'anno mostrati: vicino a zero i decimali non si perdono.
    at: Spring,
    year_at: Spring,
    grid: Spring,
    back: Spring,
    /// Cerchio del giorno scelto: posto nel suo mese e quanto si vede.
    x: Spring,
    y: Spring,
    ring: Spring,
    /// Punti accesi del giorno grande.
    cells: [f32; CELLS],
}

fn month_cell(i: i32) -> Rect {
    rect(GRID.x + (i % 3) as f32 * 84.0, GRID.y + (i / 3) as f32 * 39.0, 84.0, 39.0)
}

/// Lo zero si sposta di `by`; se è lontano si parte da lì vicino, per non attraversare gli anni.
fn slide(s: &mut Spring, by: i32) {
    s.x -= by as f32;
    if s.x.abs() > 1.6 {
        s.x = s.x.signum();
    }
}

impl Calendar {
    pub fn new(today: i32) -> Self {
        let zero = Spring::new(0.0);
        let mut c = Self {
            today,
            picked: today,
            month: month_of(today),
            years: false,
            visible: false,
            roll: 0.0,
            at: zero,
            year_at: zero,
            grid: zero,
            back: zero,
            x: zero,
            y: zero,
            ring: zero,
            cells: [0.0; CELLS],
        };
        c.reset();
        c
    }

    /// Riparte da oggi, senza animazioni.
    fn reset(&mut self) {
        self.years = false;
        self.roll = 0.0;
        self.pick(self.today);
        self.aim_springs();
        self.snap();
    }

    fn show(&mut self, m: i32) {
        let m = m.clamp(FIRST, LAST);
        slide(&mut self.at, m - self.month);
        slide(&mut self.year_at, m / 12 - self.month / 12);
        self.month = m;
    }

    fn pick(&mut self, n: i32) {
        let m = month_of(n);
        let far = m != month_of(self.picked);
        self.picked = n;
        self.show(m);
        let i = n - first_of(m) + weekday(first_of(m));
        self.x.target = (i % 7) as f32 * CW;
        self.y.target = (i / 7) as f32 * CH;
        if far {
            self.x.snap();
            self.y.snap();
        }
    }

    fn turn(&mut self, d: i32) {
        self.show(self.month + if self.years { d * 12 } else { d });
    }

    fn moved(&self) -> bool {
        self.years || self.picked != self.today || self.month != month_of(self.today)
    }

    pub fn wheel(&mut self, notches: f32) {
        // I touchpad mandano frazioni di scatto.
        self.roll += notches;
        while self.roll.abs() > 0.99 {
            let s = self.roll.signum();
            self.roll -= s;
            self.turn(-s as i32);
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Touch> {
        let fixed = [(TITLE, Touch::Title), (PREV, Touch::Turn(-1)), (NEXT, Touch::Turn(1))];
        if let Some(f) = fixed.into_iter().find(|f| f.0.has(x, y)) {
            return Some(f.1);
        }
        if TODAY.has(x, y) && self.moved() {
            return Some(Touch::Today);
        }
        if !GRID.has(x, y) {
            return None;
        }
        if self.years {
            return (0..12).find(|i| month_cell(*i).has(x, y)).map(Touch::Month);
        }
        let (c, r) = (((x - GRID.x) / CW) as i32, ((y - GRID.y) / CH) as i32);
        let first = first_of(self.month);
        let i = r * 7 + c - weekday(first);
        (0..length(self.month)).contains(&i).then_some(Touch::Day(first + i))
    }

    pub fn press(&mut self, t: Touch) {
        match t {
            Touch::Title => self.years = !self.years,
            Touch::Turn(d) => self.turn(d),
            Touch::Today => {
                self.years = false;
                self.pick(self.today);
            }
            Touch::Day(n) => self.pick(n),
            Touch::Month(i) => {
                self.years = false;
                self.show(self.month.div_euclid(12) * 12 + i);
            }
        }
    }

    // ---- Movimento ----

    /// `true` se è cambiato il giorno e il calendario si vede.
    pub fn aim(&mut self, today: i32, visible: bool) -> bool {
        let new_day = today != self.today;
        if new_day {
            let follow = self.picked == self.today && !self.moved();
            self.today = today;
            if follow {
                self.pick(today);
            }
        }
        if visible != self.visible {
            self.visible = visible;
            if visible {
                self.reset();
            } else {
                self.snap();
            }
        }
        self.aim_springs();
        new_day && visible
    }

    fn aim_springs(&mut self) {
        self.grid.target = self.years as u8 as f32;
        self.back.target = self.moved() as u8 as f32;
        self.ring.target = (self.picked != self.today) as u8 as f32;
    }

    fn springs(&mut self) -> [(&mut Spring, f32); 7] {
        [
            (&mut self.at, 0.0005),
            (&mut self.year_at, 0.002),
            (&mut self.grid, 0.004),
            (&mut self.back, 0.004),
            (&mut self.x, 0.05),
            (&mut self.y, 0.05),
            (&mut self.ring, 0.004),
        ]
    }

    fn want(&self, i: usize) -> f32 {
        let d = date(self.picked).2 as u8;
        dots::lit(if i < 35 { d / 10 } else { d % 10 }, i % 35) as u8 as f32
    }

    pub fn step(&mut self, dt: f32) {
        self.springs().into_iter().for_each(|(s, eps)| s.step(dt, eps));
        let k = 1.0 - (-dt * 26.0).exp();
        for i in 0..CELLS {
            let want = self.want(i);
            let v = self.cells[i] + (want - self.cells[i]) * k;
            self.cells[i] = if (want - v).abs() < 0.01 { want } else { v };
        }
    }

    pub fn snap(&mut self) {
        self.springs().into_iter().for_each(|(s, _)| s.snap());
        self.cells = std::array::from_fn(|i| self.want(i));
    }

    pub fn moving(&self) -> bool {
        let all = [&self.at, &self.year_at, &self.grid, &self.back, &self.x, &self.y, &self.ring];
        all.into_iter().any(|s| !s.settled()) || (0..CELLS).any(|i| self.cells[i] != self.want(i))
    }

    // ---- Disegno ----

    pub fn draw(&self, g: &mut Gfx, over: Option<Touch>) {
        let base = g.alpha;
        self.draw_day(g, base, over);
        // Mesi e anno si danno il cambio senza sovrapporsi.
        let [year, days] = [self.grid.x, 1.0 - self.grid.x].map(|v| base * ((v - 0.35) / 0.65).clamp(0.0, 1.0));
        self.draw_title(g, days, year, over);
        for (r, icon, t) in [(PREV, &UP, Touch::Turn(-1)), (NEXT, &DOWN, Touch::Turn(1))] {
            let hot = over == Some(t);
            g.alpha = base;
            g.fill(r, 14.0, if hot { raised() } else { surface() });
            g.icon(icon, r.x + 14.0, r.y + 14.0, 2.7, if hot { fg() } else { muted().mix(fg(), 0.6) });
        }
        if days > 0.0 {
            self.draw_days(g, days, over);
        }
        if year > 0.0 {
            self.draw_year(g, year, over);
        }
        g.alpha = base;
    }

    /// A sinistra: il giorno scelto.
    fn draw_day(&self, g: &mut Gfx, base: f32, over: Option<Touch>) {
        let p = g.pitch(PITCH);
        let (x, y) = (g.px(22.0), g.px(82.0 - 3.5 * p));
        for (i, v) in self.cells.iter().enumerate().filter(|c| *c.1 > 0.02) {
            let (c, r) = (i / 35 * 6 + i % 5, i % 35 / 5);
            g.dot(x + (c as f32 + 0.5) * p, y + (r as f32 + 0.5) * p, p * 0.86 * v, fg());
        }
        let (year, m, _) = date(self.picked);
        let line = |y: f32| rect(22.0, y - 10.0, 180.0, 20.0);
        g.text(tr(DAYS[weekday(self.picked) as usize]), line(127.0), 15.0, true, Align::Left, fg());
        g.text(&format!("{} {year}", tr(MONTHS[m as usize])), line(147.0), 12.0, false, Align::Left, muted());
        g.text(&away(self.picked - self.today), line(171.0), 12.0, true, Align::Left, fg());
        let w = format!("{} {}", tr(["Settimana", "Week"]), week(self.picked));
        g.text(&w, line(189.0), 12.0, false, Align::Left, muted());
        if let Some(f) = feast(self.picked) {
            g.dot(25.0, 207.0, 6.0, accent());
            g.text(f, rect(34.0, 197.0, 170.0, 20.0), 12.0, false, Align::Left, fg());
        }
        if self.back.x > 0.01 {
            g.alpha = base * self.back.x.clamp(0.0, 1.0);
            g.fill(TODAY, 15.0, if over == Some(Touch::Today) { pressed() } else { fg() });
            g.text(tr(["Oggi", "Today"]), TODAY, 12.0, true, Align::Center, bg());
            g.alpha = base;
        }
    }

    /// Il titolo scorre insieme ai mesi.
    fn draw_title(&self, g: &mut Gfx, days: f32, year: f32, over: Option<Touch>) {
        let c = if over == Some(Touch::Title) { fg() } else { fg().mix(bg(), 0.1) };
        let clipped = !(self.at.settled() && self.year_at.settled()) && g.clip(HEAD, 0.0);
        for (s, light, months) in [(&self.at, days, true), (&self.year_at, year, false)] {
            for i in [s.x.floor(), s.x.floor() + 1.0] {
                let off = i - s.x;
                if off.abs() >= 1.0 || light <= 0.0 {
                    continue;
                }
                g.alpha = light * (1.0 - off.abs());
                let r = rect(HEAD.x + 10.0, HEAD.y + off * 26.0, HEAD.w - 10.0, HEAD.h);
                let i = i as i32;
                let s = if months {
                    let m = self.month + i;
                    format!("{} {}", tr(MONTHS[m.rem_euclid(12) as usize]), m.div_euclid(12))
                } else {
                    (self.month / 12 + i).to_string()
                };
                g.text(&s, r, 14.0, true, Align::Left, c);
            }
        }
        if clipped {
            g.unclip();
        }
    }

    fn draw_days(&self, g: &mut Gfx, light: f32, over: Option<Touch>) {
        g.alpha = light;
        for (i, d) in DAYS.into_iter().enumerate() {
            let c = if i > 4 { muted().mix(bg(), 0.35) } else { muted() };
            let first: String = tr(d).chars().take(1).collect();
            g.text(&first, rect(GRID.x + i as f32 * CW, 84.0, CW, 18.0), 10.5, true, Align::Center, c);
        }
        let clipped = !self.at.settled() && g.clip(GRID, 0.0);
        let low = self.at.x.floor();
        for i in [low, low + 1.0] {
            let off = i - self.at.x;
            if off.abs() < 1.0 {
                self.draw_month(g, self.month + i as i32, off * GRID.h, light, over);
            }
        }
        g.alpha = light;
        if clipped {
            g.unclip();
        }
    }

    fn draw_month(&self, g: &mut Gfx, m: i32, dy: f32, light: f32, over: Option<Touch>) {
        let first = first_of(m);
        let skip = weekday(first);
        let center = |i: i32| {
            let k = i + skip;
            (GRID.x + ((k % 7) as f32 + 0.5) * CW, GRID.y + ((k / 7) as f32 + 0.5) * CH + dy)
        };
        let ring = self.ring.x.clamp(0.0, 1.0);
        for i in 0..length(m) {
            let (n, (x, y)) = (first + i, center(i));
            if n == self.today {
                g.dot(x, y, 24.0, accent());
            } else {
                if over == Some(Touch::Day(n)) {
                    g.dot(x, y, 24.0, raised());
                }
                if feast(n).is_some() {
                    g.dot(x, y + 10.2, 3.0, accent());
                }
            }
        }
        if ring > 0.01 && m == month_of(self.picked) {
            g.alpha = light * ring;
            g.dot(GRID.x + self.x.x + CW / 2.0, GRID.y + self.y.x + CH / 2.0 + dy, 24.0, fg());
            g.alpha = light;
        }
        for i in 0..length(m) {
            let (n, (x, y)) = (first + i, center(i));
            let c = match n {
                _ if n == self.today => accent().ink(),
                _ if n == self.picked && ring > 0.5 => bg(),
                _ if weekday(n) > 4 || feast(n).is_some() => muted(),
                _ => fg().mix(bg(), 0.1),
            };
            let strong = n == self.today || n == self.picked;
            let r = rect(x - CW / 2.0, y - CH / 2.0, CW, CH);
            g.text(&(i + 1).to_string(), r, 12.0, strong, Align::Center, c);
        }
    }

    fn draw_year(&self, g: &mut Gfx, light: f32, over: Option<Touch>) {
        g.alpha = light;
        for (i, name) in MONTHS.into_iter().enumerate() {
            let m = self.month.div_euclid(12) * 12 + i as i32;
            let r = month_cell(i as i32);
            let on = m == month_of(self.picked);
            if on || over == Some(Touch::Month(i as i32)) {
                g.fill(rect(r.x + 3.0, r.y + 4.0, 78.0, 31.0), 15.5, if on { fg() } else { raised() });
            }
            let short: String = tr(name).chars().take(3).collect();
            g.text(&short, r, 13.0, true, Align::Center, if on { bg() } else { fg() });
            if m == month_of(self.today) {
                g.dot(r.x + 64.0, r.y + r.h / 2.0, 5.0, accent());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: i32, g: i32) -> i32 {
        day(y, m - 1, g)
    }

    fn settle(c: &mut Calendar) {
        for _ in 0..2000 {
            c.aim(c.today, true);
            if !c.moving() {
                return;
            }
            c.step(1.0 / 144.0);
        }
        panic!("non si ferma");
    }

    fn touch(c: &mut Calendar, r: Rect) -> Touch {
        let t = c.hit(r.x + r.w / 2.0, r.y + r.h / 2.0).expect("nessun comando qui");
        c.press(t);
        t
    }

    #[test]
    fn ogni_giorno_torna() {
        assert_eq!((d(1970, 1, 1), d(2000, 3, 1)), (0, 11_017));
        let mut last = date(d(1900, 1, 1) - 1);
        for n in d(1900, 1, 1)..=d(2199, 12, 31) {
            let (y, m, g) = date(n);
            assert_eq!(day(y, m, g), n);
            assert!((y, m, g) > last, "le date vanno in ordine");
            last = (y, m, g);
        }
        assert_eq!([2023, 2024, 2100, 2000].map(|y| length(y * 12 + 1)), [28, 29, 28, 29]);
    }

    #[test]
    fn settimane_e_giorni() {
        assert_eq!(weekday(d(2026, 12, 29)), 1, "martedì");
        let w = [(2026, 12, 29), (2027, 1, 1), (2027, 1, 4), (2024, 12, 30), (2023, 1, 1)];
        assert_eq!(w.map(|(y, m, g)| week(d(y, m, g))), [53, 53, 1, 1, 52]);
    }

    #[test]
    fn feste() {
        for (y, m, g) in [(2024, 3, 31), (2025, 4, 20), (2026, 4, 5), (2027, 3, 28), (2038, 4, 25)] {
            assert_eq!(easter(y), d(y, m, g));
            assert_eq!(italian(d(y, m, g) + 1), Some("Lunedì dell'Angelo"));
        }
        assert_eq!(italian(d(2025, 10, 4)), None);
        assert_eq!(italian(d(2026, 10, 4)), Some("San Francesco d'Assisi"));
        assert_eq!((d(2026, 1, 1)..d(2027, 1, 1)).filter(|n| italian(*n).is_some()).count(), 13);
    }

    #[test]
    fn si_sfoglia_e_si_torna() {
        let t = d(2026, 12, 29);
        let mut c = Calendar::new(t);
        c.aim(t, true);
        assert!(!c.moving() && !c.moved());
        assert_eq!(c.hit(60.0, 237.0), None, "da oggi il pulsante non c'è");
        assert_eq!(touch(&mut c, NEXT), Touch::Turn(1));
        settle(&mut c);
        // Il 6 gennaio 2027 è mercoledì, seconda riga.
        let six = rect(GRID.x + 2.0 * CW, GRID.y + CH, CW, CH);
        assert_eq!(touch(&mut c, six), Touch::Day(d(2027, 1, 6)));
        settle(&mut c);
        assert_eq!(c.hit(GRID.x + 1.0, GRID.y + 1.0), None, "prima dell'1 non c'è niente");
        touch(&mut c, TITLE);
        c.wheel(-1.0);
        settle(&mut c);
        assert_eq!(touch(&mut c, month_cell(4)), Touch::Month(4));
        settle(&mut c);
        assert_eq!((c.month, c.years), (2028 * 12 + 4, false));
        assert_eq!(touch(&mut c, TODAY), Touch::Today);
        settle(&mut c);
        assert!(!c.moved() && c.picked == t);
    }

    #[test]
    fn rotella_e_limiti() {
        let t = d(2026, 12, 29);
        let mut c = Calendar::new(t);
        c.aim(t, true);
        c.wheel(-0.5);
        assert_eq!(c.month, month_of(t), "mezzo scatto non basta");
        c.wheel(-0.5);
        assert_eq!(c.month, month_of(t) + 1);
        c.years = true;
        c.wheel(-900.0);
        settle(&mut c);
        assert_eq!(c.month, LAST);
        c.wheel(900.0);
        settle(&mut c);
        assert_eq!(c.month, FIRST);
    }

    #[test]
    fn a_mezzanotte_segue_oggi() {
        let t = d(2026, 12, 31);
        let mut c = Calendar::new(t);
        c.aim(t, true);
        assert!(c.aim(t + 1, true));
        assert_eq!((c.picked, c.month), (t + 1, 2027 * 12));
        c.press(Touch::Day(t + 9));
        c.aim(t + 2, true);
        assert_eq!(c.picked, t + 9, "un giorno scelto resta");
        c.aim(t + 2, false);
        c.aim(t + 2, true);
        assert_eq!(c.picked, t + 2, "riaprendo si riparte da oggi");
    }
}
