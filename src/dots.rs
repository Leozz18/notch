//! Tutto ciò che nel notch è fatto di punti: cifre e campo del rumore.

pub const FIELD_W: usize = 21;
pub const FIELD_H: usize = 7;
pub const FIELD_N: usize = FIELD_W * FIELD_H;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Noise {
    Off,
    Transparency,
    Cancelling,
}

/// Diametro e luminosità di un punto del campo.
#[derive(Clone, Copy, Default, Debug)]
pub struct Dot {
    pub size: f32,
    pub light: f32,
}

pub fn field(mode: Noise) -> [Dot; FIELD_N] {
    let mut out = [Dot::default(); FIELD_N];
    for (i, d) in out.iter_mut().enumerate() {
        let (x, y) = ((i % FIELD_W) as f32, (i / FIELD_W) as f32);
        let dist = ((x - 10.0) / 1.55).hypot(y - 3.0);
        *d = match mode {
            Noise::Off => {
                let r = ((x as f64 * 12.9898 + y as f64 * 78.233).sin() * 43758.5453).abs().fract();
                Dot { size: 1.6 + r as f32 * 4.8, light: 0.6 }
            }
            Noise::Transparency => Dot { size: 3.6 + 2.0 * (x * 0.62 + y * 0.55).sin(), light: 1.0 },
            Noise::Cancelling if dist < 3.9 => Dot { size: 1.5, light: 0.24 },
            Noise::Cancelling => Dot { size: (1.5 + (dist - 3.6) * 1.7).min(6.0), light: 1.0 },
        };
    }
    out
}

fn glyph(c: char) -> (usize, [u8; 7]) {
    match c {
        '0' => (5, [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110]),
        '1' => (5, [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110]),
        '2' => (5, [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111]),
        '3' => (5, [0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110]),
        '4' => (5, [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010]),
        '5' => (5, [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110]),
        '6' => (5, [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110]),
        '7' => (5, [0b11111, 0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b01000]),
        '8' => (5, [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110]),
        '9' => (5, [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110]),
        ':' => (1, [0, 0, 1, 0, 1, 0, 0]),
        '%' => (5, [0b11001, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b10011]),
        _ => (5, [0, 0, 0, 0b01110, 0, 0, 0]),
    }
}

/// Se il punto `i` (5 per riga, 7 righe) della cifra è acceso; oltre il 9 è vuota.
pub fn lit(digit: u8, i: usize) -> bool {
    digit < 10 && glyph((b'0' + digit) as char).1[i / 5] >> (4 - i % 5) & 1 == 1
}

/// Larghezza del testo in celle.
pub fn text_cells(s: &str) -> usize {
    s.chars().map(|c| glyph(c).0 + 1).sum::<usize>().saturating_sub(1)
}

/// Chiama `f(colonna, riga)` per ogni punto acceso.
pub fn text(s: &str, mut f: impl FnMut(usize, usize)) {
    let mut x0 = 0;
    for c in s.chars() {
        let (w, rows) = glyph(c);
        for (y, row) in rows.iter().enumerate() {
            for x in 0..w {
                if row >> (w - 1 - x) & 1 == 1 {
                    f(x0 + x, y);
                }
            }
        }
        x0 += w + 1;
    }
}

/// Punti accesi su `n` per una percentuale; mai zero finché resta carica.
pub fn level(percent: u8, n: usize) -> usize {
    if percent == 0 { 0 } else { ((percent as usize * n + 50) / 100).clamp(1, n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misura_del_testo() {
        assert_eq!(text_cells("14:32"), 25);
        assert_eq!(text_cells("8"), 5);
        assert_eq!(text_cells(""), 0);
    }

    #[test]
    fn livelli() {
        assert_eq!(level(0, 5), 0);
        assert_eq!(level(3, 5), 1);
        assert_eq!(level(82, 5), 4);
        assert_eq!(level(100, 5), 5);
    }

    #[test]
    fn la_riduzione_svuota_il_centro() {
        let f = field(Noise::Cancelling);
        let mid = 3 * FIELD_W + 10;
        assert!(f[mid].size < 2.0 && f[3 * FIELD_W].size > 5.0);
    }
}
