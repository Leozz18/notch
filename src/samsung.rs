//! Galaxy Buds via RFCOMM.
//!
//! Pacchetto: FD | lunghezza LE a 2 byte | comando | dati | CRC16 LE | DD.
//! Le prime Galaxy Buds usano FE, tipo e lunghezza a 1 byte, EE.
//! Appena collegate mandano da sole il loro stato, e poi ogni cambiamento.

use crate::buds::{Anc, Buds, NOISE_ALL, NOISE_AMBIENT, NOISE_CANCEL, Out, Talk};
use windows::core::GUID;

const SERVICE: GUID = GUID::from_u128(0x2e73a4ad_332d_41fc_90e2_16bef06523f2);
const SERVICE_SERIAL: GUID = GUID::from_u128(0x00001101_0000_1000_8000_00805f9b34fb);
const SERVICE_FIRST: GUID = GUID::from_u128(0x00001102_0000_1000_8000_00805f9b34fd);

const CONFIRM: u8 = 66;
const STATUS: u8 = 96;
const STATUS_FULL: u8 = 97;
const EVENT_NOISE: u8 = 119;
const SET_NOISE: u8 = 120;
const SET_AMBIENT: u8 = 128;
const EVENT_AMBIENT: u8 = 129;
const SET_LEVEL: u8 = 131;
const WHO: u8 = 136;
const SET_CANCEL: u8 = 152;
const EVENT_CANCEL: u8 = 155;

/// Cosa può fare il modello col rumore.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Solo batteria.
    Plain,
    /// Prime Buds: solo ambiente, e pacchetti di vecchio tipo.
    First,
    /// Buds+: solo ambiente.
    Ambient,
    /// Buds Live: solo riduzione.
    Cancel,
    Full,
    /// Riduzione bassa o alta.
    TwoLevels,
    Adaptive,
    /// Cinque livelli più adattiva.
    Slider,
}

/// Dal nome Bluetooth, tolti gli spazi. I nomi più lunghi vengono prima.
const MODELS: [(&str, Kind); 15] = [
    ("buds4pro", Kind::Slider),
    ("buds4", Kind::Adaptive),
    ("buds3fe", Kind::TwoLevels),
    ("buds3", Kind::Full),
    ("buds2", Kind::Full),
    ("budsfe", Kind::TwoLevels),
    ("budscore", Kind::TwoLevels),
    ("budspro", Kind::TwoLevels),
    ("budslive", Kind::Cancel),
    ("budson", Kind::Plain),
    ("buds+", Kind::Ambient),
    ("budsplus", Kind::Ambient),
    ("galaxybuds(", Kind::First),
    ("galaxybuds5", Kind::Full),
    ("galaxybuds", Kind::First),
];

fn kind(name: &str) -> Option<Kind> {
    let n = name.to_lowercase().replace(' ', "");
    if !n.starts_with("galaxybuds") && !n.starts_with("buds") {
        return None;
    }
    MODELS.iter().find(|m| n.contains(m.0)).map(|m| m.1)
}

pub fn is_ours(name: &str) -> bool {
    kind(name).is_some()
}

fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0, |mut c, b| {
        c ^= (*b as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 };
        }
        c
    })
}

pub struct Samsung {
    kind: Kind,
    service: GUID,
    buf: Vec<u8>,
    known: bool,
    level: Anc,
}

impl Samsung {
    pub fn new(name: &str) -> Self {
        let kind = kind(name).unwrap_or(Kind::Full);
        let pro = name.to_lowercase().replace(' ', "").contains("budspro");
        let service = match kind {
            Kind::First => SERVICE_FIRST,
            Kind::Ambient | Kind::Cancel => SERVICE_SERIAL,
            _ if pro => SERVICE_SERIAL,
            _ => SERVICE,
        };
        Self { kind, service, buf: Vec::new(), known: false, level: Anc::High }
    }

    pub fn service(&self) -> GUID {
        self.service
    }

    fn build(&self, cmd: u8, data: &[u8]) -> Vec<u8> {
        let size = data.len() + 3;
        let first = self.kind == Kind::First;
        let mut p = if first { vec![0xFE, 0, size as u8] } else { vec![0xFD, size as u8, (size >> 8) as u8] };
        p.push(cmd);
        p.extend_from_slice(data);
        p.extend_from_slice(&crc(&p[3..]).to_le_bytes());
        p.push(if first { 0xEE } else { 0xDD });
        p
    }

    fn drain_frames(&mut self) -> Vec<(u8, Vec<u8>)> {
        let first = self.kind == Kind::First;
        let (start, end) = if first { (0xFE, 0xEE) } else { (0xFD, 0xDD) };
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.buf.len() {
            let b = &self.buf[i..];
            if b[0] != start {
                i += 1;
                continue;
            }
            if b.len() < 3 {
                break;
            }
            let size = if first { b[2] as usize } else { u16::from_le_bytes([b[1], b[2]]) as usize & 0x3FF };
            if size < 3 {
                i += 1;
                continue;
            }
            let Some(p) = b.get(..size + 4) else { break };
            let body = &p[3..size + 1];
            if p[size + 3] == end && crc(body) == u16::from_le_bytes([p[size + 1], p[size + 2]]) {
                out.push((body[0], body[1..].to_vec()));
                i += size + 4;
            } else {
                i += 1;
            }
        }
        self.buf.drain(..i);
        out
    }

    fn charge(s: &mut Buds, left: u8, right: u8, case: Option<u8>) {
        // Zero o più di cento: quel pezzo non c'è o non lo dice.
        let ok = |v: u8| (1..=100).contains(&v).then_some(v);
        s.battery = [ok(left), ok(right), case.and_then(ok)];
    }

    fn mode(&self, v: u8) -> Option<Anc> {
        Some(match (self.kind, v) {
            (Kind::Plain, _) => return None,
            (_, 0) => Anc::Off,
            (Kind::First | Kind::Ambient, _) => Anc::Transparency,
            (Kind::Cancel, _) => Anc::High,
            (_, 1) => self.level,
            (_, 2) => Anc::Transparency,
            (_, 3) => Anc::Adaptive,
            _ => return None,
        })
    }

    fn set_level(&mut self, v: u8) {
        self.level = match (self.kind, v) {
            (Kind::TwoLevels, 0) | (Kind::Slider, 0..=1) => Anc::Low,
            (Kind::Slider, 2) => Anc::Mid,
            _ => Anc::High,
        };
    }

    fn apply(&mut self, cmd: u8, p: &[u8], s: &mut Buds) {
        let first = self.kind == Kind::First;
        let mode = match (cmd, p) {
            (STATUS_FULL, [_, _, l, r, _, _, _, x, ..]) => {
                Self::charge(s, *l, *r, (!first).then_some(*x));
                if let Some(v) = p.get(24) {
                    self.set_level(*v);
                }
                p.get(match self.kind {
                    Kind::First => 7,
                    Kind::Ambient => 8,
                    _ => 12,
                })
            }
            (STATUS, [_, l, r, _, _, _, rest @ ..]) => {
                Self::charge(s, *l, *r, rest.first().copied().filter(|_| !first));
                None
            }
            (EVENT_NOISE | EVENT_AMBIENT | EVENT_CANCEL, [v, ..]) => Some(v),
            (CONFIRM, [SET_NOISE | SET_AMBIENT | SET_CANCEL, v, ..]) => Some(v),
            (CONFIRM, [SET_LEVEL, v, ..]) => {
                self.set_level(*v);
                if matches!(s.anc, Some(Anc::Low | Anc::Mid | Anc::High)) {
                    s.anc = Some(self.level);
                }
                None
            }
            _ => None,
        };
        if let Some(m) = mode.and_then(|v| self.mode(*v)) {
            s.anc = Some(m);
        }
    }
}

impl Talk for Samsung {
    fn hello(&mut self, s: &mut Buds, _: &mut Out) {
        s.noise = match self.kind {
            Kind::Plain => &[],
            Kind::First | Kind::Ambient => NOISE_AMBIENT,
            Kind::Cancel => NOISE_CANCEL,
            _ => NOISE_ALL,
        };
        s.levels = match self.kind {
            Kind::TwoLevels => &[Anc::Low, Anc::High],
            Kind::Adaptive => &[Anc::High, Anc::Adaptive],
            Kind::Slider => &[Anc::Low, Anc::Mid, Anc::High, Anc::Adaptive],
            _ => &[],
        };
    }

    fn feed(&mut self, bytes: &[u8], s: &mut Buds, out: &mut Out) {
        self.buf.extend_from_slice(bytes);
        for (cmd, p) in self.drain_frames() {
            self.apply(cmd, &p, s);
            if cmd == STATUS_FULL && !self.known {
                // Si aspettano di sapere con chi parlano.
                self.known = true;
                out.push(self.build(WHO, &[1, 1, 34]));
            }
        }
    }

    fn set(&mut self, m: Anc, out: &mut Out) {
        let on = (m != Anc::Off) as u8;
        match self.kind {
            Kind::Plain => {}
            Kind::First | Kind::Ambient => out.push(self.build(SET_AMBIENT, &[on])),
            Kind::Cancel => out.push(self.build(SET_CANCEL, &[on])),
            _ => {
                let v = match m {
                    Anc::Off => 0,
                    Anc::Transparency => 2,
                    Anc::Adaptive => 3,
                    _ => 1,
                };
                let level = match (self.kind, m) {
                    (Kind::TwoLevels | Kind::Slider, Anc::Low) => Some(0),
                    (Kind::Slider, Anc::Mid) => Some(2),
                    (Kind::Slider, Anc::High) => Some(4),
                    (Kind::TwoLevels, Anc::High) => Some(1),
                    _ => None,
                };
                if let Some(l) = level {
                    self.set_level(l);
                    out.push(self.build(SET_LEVEL, &[l]));
                }
                out.push(self.build(SET_NOISE, &[v]));
            }
        }
    }

    /// Avvisano loro quando cambia la carica: non c'è niente da chiedere.
    fn tick(&mut self, _: &mut Out) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(name: &str) -> (Samsung, Buds) {
        let (mut t, mut s) = (Samsung::new(name), Buds::default());
        t.hello(&mut s, &mut Vec::new());
        (t, s)
    }

    fn feed(t: &mut Samsung, s: &mut Buds, cmd: u8, p: &[u8]) -> Out {
        let mut out = Vec::new();
        t.feed(&t.build(cmd, p), s, &mut out);
        out
    }

    fn sent(t: &mut Samsung, m: Anc) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        t.set(m, &mut out);
        t.buf = out.concat();
        t.drain_frames()
    }

    fn status(l: u8, r: u8, case: u8, mode: u8, level: u8) -> Vec<u8> {
        let mut p = vec![0; 40];
        (p[2], p[3], p[7], p[12], p[24]) = (l, r, case, mode, level);
        p
    }

    #[test]
    fn forma_dei_pacchetti() {
        assert_eq!(crc(b"123456789"), 0x31C3);
        let p = link("Galaxy Buds2 Pro (1A2B)").0.build(SET_NOISE, &[2]);
        assert_eq!((&p[..5], p.len(), p[7]), (&[0xFD, 4, 0, 120, 2][..], 8, 0xDD));
        assert_eq!(p[5..7], crc(&[120, 2]).to_le_bytes());
        let p = link("Galaxy Buds (1A2B)").0.build(SET_AMBIENT, &[1]);
        assert_eq!((&p[..5], p.len(), p[7]), (&[0xFE, 0, 4, 128, 1][..], 8, 0xEE));
    }

    #[test]
    fn riconosce_i_modelli() {
        for (n, k) in [
            ("Galaxy Buds (1A2B)", Kind::First),
            ("Galaxy Buds+ (1A2B)", Kind::Ambient),
            ("Galaxy Buds Live (1A2B)", Kind::Cancel),
            ("Galaxy Buds Pro (1A2B)", Kind::TwoLevels),
            ("Galaxy Buds2 (1A2B)", Kind::Full),
            ("Galaxy Buds2 Pro (1A2B)", Kind::Full),
            ("Galaxy Buds FE (1A2B)", Kind::TwoLevels),
            ("Galaxy Buds3 Pro (1A2B)", Kind::Full),
            ("Buds3 FE", Kind::TwoLevels),
            ("Galaxy Buds4 (1A2B)", Kind::Adaptive),
            ("Galaxy Buds4 Pro (1A2B)", Kind::Slider),
            ("Galaxy Buds Core (1A2B)", Kind::TwoLevels),
            ("Galaxy Buds On (1A2B)", Kind::Plain),
        ] {
            assert_eq!(kind(n), Some(k), "{n}");
        }
        for n in ["CMF Buds", "Redmi Buds 4 Pro", "Galaxy Watch6", "Pixel Buds Pro"] {
            assert!(!is_ours(n), "{n}");
        }
    }

    #[test]
    fn porta_giusta_per_modello() {
        for (n, want) in [
            ("Galaxy Buds (1A2B)", SERVICE_FIRST),
            ("Galaxy Buds+ (1A2B)", SERVICE_SERIAL),
            ("Galaxy Buds Pro (1A2B)", SERVICE_SERIAL),
            ("Galaxy Buds2 Pro (1A2B)", SERVICE),
            ("Galaxy Buds4 Pro (1A2B)", SERVICE),
        ] {
            assert_eq!(Samsung::new(n).service(), want, "{n}");
        }
    }

    #[test]
    fn stato_e_comandi() {
        let (mut t, mut s) = link("Galaxy Buds2 Pro (1A2B)");
        let out = feed(&mut t, &mut s, STATUS_FULL, &status(100, 90, 88, 1, 0));
        assert_eq!(out, [t.build(WHO, &[1, 1, 34])]);
        assert!(feed(&mut t, &mut s, STATUS_FULL, &status(100, 90, 88, 1, 0)).is_empty(), "si presenta una volta");
        assert_eq!((s.battery, s.anc), ([Some(100), Some(90), Some(88)], Some(Anc::High)));
        assert!(s.levels.is_empty());
        feed(&mut t, &mut s, EVENT_NOISE, &[2, 0]);
        assert_eq!(s.anc, Some(Anc::Transparency));
        feed(&mut t, &mut s, CONFIRM, &[SET_NOISE, 0]);
        assert_eq!(s.anc, Some(Anc::Off));
        feed(&mut t, &mut s, STATUS, &[0, 0, 80, 1, 1, 0x11, 101, 0]);
        assert_eq!(s.battery, [None, Some(80), None]);
        assert_eq!(sent(&mut t, Anc::High), [(SET_NOISE, vec![1])]);
        assert_eq!(sent(&mut t, Anc::Transparency), [(SET_NOISE, vec![2])]);
        assert_eq!(sent(&mut t, Anc::Off), [(SET_NOISE, vec![0])]);
    }

    #[test]
    fn livelli() {
        let (mut t, mut s) = link("Galaxy Buds FE (1A2B)");
        feed(&mut t, &mut s, STATUS_FULL, &status(58, 89, 0, 1, 0));
        assert_eq!((s.anc, s.battery[2]), (Some(Anc::Low), None));
        assert_eq!(sent(&mut t, Anc::High), [(SET_LEVEL, vec![1]), (SET_NOISE, vec![1])]);
        feed(&mut t, &mut s, CONFIRM, &[SET_LEVEL, 1]);
        assert_eq!(s.anc, Some(Anc::High));

        let (mut t, mut s) = link("Galaxy Buds4 Pro (1A2B)");
        for (v, want) in [(0, Anc::Low), (2, Anc::Mid), (4, Anc::High)] {
            feed(&mut t, &mut s, STATUS_FULL, &status(70, 89, 0, 1, v));
            assert_eq!(s.anc, Some(want));
        }
        assert_eq!(sent(&mut t, Anc::Adaptive), [(SET_NOISE, vec![3])]);
        assert_eq!(sent(&mut t, Anc::Mid), [(SET_LEVEL, vec![2]), (SET_NOISE, vec![1])]);
    }

    #[test]
    fn modelli_con_una_sola_funzione() {
        let (mut t, mut s) = link("Galaxy Buds Live (1A2B)");
        feed(&mut t, &mut s, STATUS_FULL, &status(15, 97, 100, 1, 0));
        assert_eq!((s.anc, s.noise), (Some(Anc::High), NOISE_CANCEL));
        assert_eq!(sent(&mut t, Anc::Off), [(SET_CANCEL, vec![0])]);

        let (mut t, mut s) = link("Galaxy Buds+ (1A2B)");
        let mut p = vec![0; 20];
        (p[2], p[3], p[7], p[8]) = (87, 84, 101, 1);
        feed(&mut t, &mut s, STATUS_FULL, &p);
        assert_eq!((s.battery, s.anc), ([Some(87), Some(84), None], Some(Anc::Transparency)));
        assert_eq!(sent(&mut t, Anc::Transparency), [(SET_AMBIENT, vec![1])]);

        let (mut t, mut s) = link("Galaxy Buds (1A2B)");
        let mut p = vec![0; 15];
        (p[2], p[3], p[7]) = (70, 95, 1);
        feed(&mut t, &mut s, STATUS_FULL, &p);
        assert_eq!((s.battery, s.anc), ([Some(70), Some(95), None], Some(Anc::Transparency)));

        let (mut t, mut s) = link("Galaxy Buds On (1A2B)");
        feed(&mut t, &mut s, STATUS_FULL, &status(70, 95, 50, 1, 0));
        assert_eq!((s.anc, s.battery[2]), (None, Some(50)));
        assert!(sent(&mut t, Anc::High).is_empty());
    }

    /// Con NOTCH_PACCHETTI: cartella di stati registrati da GalaxyBudsClient (GPL, quindi non inclusi qui).
    #[test]
    #[ignore]
    fn stati_veri() {
        let dir = std::env::var("NOTCH_PACCHETTI").unwrap();
        for (file, name, battery, anc) in [
            ("Buds_rev3", "Galaxy Buds (1A2B)", [Some(70), Some(95), None], Some(Anc::Off)),
            ("BudsPlus_rev13", "Galaxy Buds+ (1A2B)", [Some(87), Some(84), None], Some(Anc::Off)),
            ("BudsLive_rev9", "Galaxy Buds Live (1A2B)", [Some(15), Some(97), Some(100)], Some(Anc::High)),
            ("BudsPro_rev10", "Galaxy Buds Pro (1A2B)", [Some(89), Some(94), Some(100)], Some(Anc::Off)),
            ("Buds2_rev10", "Galaxy Buds2 (1A2B)", [Some(100), Some(100), Some(51)], Some(Anc::High)),
            ("Buds2Pro_rev13", "Galaxy Buds2 Pro (1A2B)", [Some(100), Some(100), Some(88)], Some(Anc::Off)),
            ("BudsFe_rev2", "Galaxy Buds FE (1A2B)", [Some(58), Some(89), None], Some(Anc::Off)),
            ("Buds4Pro_rev4", "Galaxy Buds4 Pro (1A2B)", [Some(70), Some(89), None], Some(Anc::High)),
        ] {
            let (mut t, mut s) = link(name);
            t.feed(&std::fs::read(format!("{dir}/{file}.bin")).unwrap(), &mut s, &mut Out::new());
            assert!(t.known && t.buf.is_empty(), "{name}");
            assert_eq!((s.battery, s.anc), (battery, anc), "{name}");
        }
    }

    #[test]
    fn pacchetti_spezzati_sporchi_e_corti() {
        let (mut t, mut s) = link("Galaxy Buds2 (1A2B)");
        let mut stream = vec![0x00, 0xFD, 0x00, 0x00];
        let mut broken = t.build(EVENT_NOISE, &[1]);
        broken[4] ^= 1;
        stream.extend(broken);
        stream.extend(t.build(EVENT_NOISE, &[2]));
        for b in stream {
            t.feed(&[b], &mut s, &mut Vec::new());
        }
        assert_eq!(s.anc, Some(Anc::Transparency));
        assert!(t.buf.is_empty());
        for cmd in 0..=255 {
            for n in 0..30 {
                feed(&mut t, &mut s, cmd, &vec![cmd; n]);
            }
        }
    }
}
