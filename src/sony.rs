//! Cuffie Sony via RFCOMM.
//!
//! Pacchetto: 3E | tipo | sequenza | lunghezza BE a 4 byte | dati | somma | 3C.
//! Dentro i marcatori, 3C 3D 3E diventano 3D più il byte meno 16.
//! Si manda un comando per volta e il successivo parte solo dopo la conferma.
//! Le cuffie prima della serie XM4 parlano una versione più vecchia, con altri codici.
//!
//! Protocollo ricostruito da mos9527/SonyHeadphonesClient (licenza MIT).

use crate::buds::{Anc, Buds, NOISE_ALL, NOISE_AMBIENT, Out, Talk};
use std::collections::VecDeque;
use std::time::Duration;
use windows::core::GUID;

pub const SERVICE: GUID = GUID::from_u128(0x956c7b26_d49a_4ba8_b03f_b17d393cb6e2);
pub const SERVICE_OLD: GUID = GUID::from_u128(0x96cc203e_5068_46ad_b32d_e316f5e069ba);

const ACK: u8 = 0x01;
const DATA: u8 = 0x0C;
const DATA_2: u8 = 0x0E;

const GET_PROTOCOL: u8 = 0x00;
const RET_PROTOCOL: u8 = 0x01;
const GET_FUNCTIONS: u8 = 0x06;
const RET_FUNCTIONS: u8 = 0x07;
const GET_NOISE: u8 = 0x66;
const RET_NOISE: u8 = 0x67;
const SET_NOISE: u8 = 0x68;
const EVENT_NOISE: u8 = 0x69;

/// Volume dell'ambiente quando le cuffie non ne ricordano uno: il massimo previsto.
const AMBIENT: u8 = 20;
const LONGEST: usize = 4096;
const TRIES: u8 = 3;

fn sum(data: &[u8]) -> u8 {
    data.iter().fold(0, |s, b| s.wrapping_add(*b))
}

fn build(kind: u8, seq: u8, data: &[u8]) -> Vec<u8> {
    let mut raw = vec![kind, seq];
    raw.extend_from_slice(&(data.len() as u32).to_be_bytes());
    raw.extend_from_slice(data);
    raw.push(sum(&raw));
    let mut p = vec![0x3E];
    for b in raw {
        match b {
            0x3C..=0x3E => p.extend([0x3D, b - 16]),
            _ => p.push(b),
        }
    }
    p.push(0x3C);
    p
}

/// Tipo, sequenza e dati di ciò che sta tra i due marcatori.
fn open(body: &[u8]) -> Option<(u8, u8, Vec<u8>)> {
    let mut raw = Vec::with_capacity(body.len());
    let mut it = body.iter();
    while let Some(&b) = it.next() {
        raw.push(match b {
            0x3D => it.next().filter(|b| (0x2C..=0x2E).contains(*b))? + 16,
            _ => b,
        });
    }
    let (check, rest) = raw.split_last()?;
    if rest.len() < 6 || sum(rest) != *check {
        return None;
    }
    let size = u32::from_be_bytes(rest[2..6].try_into().ok()?) as usize;
    (rest.len() - 6 == size).then(|| (rest[0], rest[1], rest[6..].to_vec()))
}

fn drain_frames(buf: &mut Vec<u8>) -> Vec<(u8, u8, Vec<u8>)> {
    let mut out = Vec::new();
    while let Some(end) = buf.iter().position(|b| *b == 0x3C) {
        // L'ultimo inizio prima della fine: ciò che lo precede è rotto.
        if let Some(start) = buf[..end].iter().rposition(|b| *b == 0x3E) {
            out.extend(open(&buf[start + 1..end]));
        }
        buf.drain(..=end);
    }
    if buf.len() > LONGEST {
        buf.clear();
    }
    out
}

pub struct Sony {
    old: bool,
    buf: Vec<u8>,
    seq: u8,
    queue: VecDeque<Vec<u8>>,
    /// Comando partito e non ancora confermato, con i tentativi fatti.
    sent: Option<(Vec<u8>, u8)>,
    battery: Vec<u8>,
    noise: Option<u8>,
    /// Ultima impostazione ricevuta: si rimanda uguale, cambiando solo la modalità.
    last: Vec<u8>,
    ambient: u8,
}

impl Sony {
    pub fn new(old: bool) -> Self {
        Self {
            old,
            buf: Vec::new(),
            seq: 0,
            queue: VecDeque::new(),
            sent: None,
            battery: Vec::new(),
            noise: None,
            last: Vec::new(),
            ambient: AMBIENT,
        }
    }

    fn ask(&mut self, data: &[u8]) {
        self.queue.push_back(data.to_vec());
    }

    fn next(&mut self, out: &mut Out) {
        if self.sent.is_none()
            && let Some(data) = self.queue.pop_front()
        {
            out.push(build(DATA, self.seq, &data));
            self.sent = Some((data, 1));
        }
    }

    fn ask_battery(&mut self) {
        let get = if self.old { 0x10 } else { 0x22 };
        for kind in self.battery.clone() {
            self.ask(&[get, kind]);
        }
    }

    /// Cosa sanno fare queste cuffie.
    fn functions(&mut self, p: &[u8], s: &mut Buds) {
        let Some((&n, list)) = p.split_first() else { return };
        let has = |f: u8| match self.old {
            true => list.iter().take(n as usize).any(|x| *x == f),
            false => list.chunks_exact(2).take(n as usize).any(|x| x[0] == f),
        };
        // Funzione dichiarata e codice con cui la si chiede.
        type Codes = &'static [(u8, u8)];
        let (battery, noise): (Codes, Codes) = match self.old {
            true => (&[(0x11, 0), (0x15, 1), (0x18, 2)], &[(0x62, 2), (0x63, 3)]),
            false => (
                &[(0x20, 0), (0x28, 8), (0x21, 1), (0x29, 9), (0x22, 2), (0x2A, 10)],
                &[(0x6B, 0x17), (0x6D, 0x19), (0x6A, 0x16), (0x68, 0x15), (0x67, 0x22)],
            ),
        };
        self.battery = battery.iter().filter(|b| has(b.0)).map(|b| b.1).collect();
        self.noise = noise.iter().find(|x| has(x.0)).map(|x| x.1);
        s.noise = match self.noise {
            None => &[],
            Some(3 | 0x22) => NOISE_AMBIENT,
            Some(_) => NOISE_ALL,
        };
        // Un solo valore di carica: sono cuffie ad archetto.
        s.solo = !self.battery.iter().any(|k| matches!(k, 1 | 9));
        self.ask_battery();
        if let Some(kind) = self.noise {
            self.ask(&[GET_NOISE, kind]);
        }
    }

    fn charge(&self, p: &[u8], s: &mut Buds) {
        // Zero vuol dire che quell'auricolare non c'è.
        let at = |i: usize| p.get(i).copied().filter(|v| (1..=100).contains(v));
        match p.first() {
            Some(0 | 8) => s.battery[0] = at(1),
            Some(1 | 9) => (s.battery[0], s.battery[1]) = (at(1), at(3)),
            Some(2 | 10) => s.battery[2] = at(1),
            _ => {}
        }
    }

    /// Dove stanno, nel pacchetto, la modalità e il volume dell'ambiente.
    fn places(&self) -> Option<(Option<usize>, usize)> {
        Some(match (self.old, self.noise?) {
            (true, 2) => (Some(4), 7),
            (true, _) | (_, 0x22) => (None, 5),
            (_, 0x15 | 0x16) => (Some(4), 7),
            _ => (Some(4), 6),
        })
    }

    fn noise(&mut self, p: &[u8], s: &mut Buds) {
        let Some((mode, level)) = self.places() else { return };
        if p.get(1).copied() != self.noise || p.len() <= level {
            return;
        }
        let on = p[if self.old { 2 } else { 3 }] != 0;
        // Nelle vecchie il campo dice quanta riduzione c'è, nelle nuove 0 è riduzione e 1 ambiente.
        let quiet = mode.is_some_and(|i| (p[i] != 0) == self.old);
        s.anc = Some(match (on, quiet) {
            (false, _) => Anc::Off,
            (_, true) => Anc::High,
            _ => Anc::Transparency,
        });
        if p[level] != 0 {
            self.ambient = p[level];
        }
        self.last = p.to_vec();
    }

    fn change(&self, m: Anc) -> Option<Vec<u8>> {
        let (mode, level) = self.places()?;
        let mut p = self.last.clone();
        if p.len() <= level || (mode.is_none() && !matches!(m, Anc::Off | Anc::Transparency)) {
            return None;
        }
        p[0] = SET_NOISE;
        let ambient = m == Anc::Transparency;
        if self.old {
            // 0 spento, 1 acceso, 11 cambio fatto mentre era già acceso.
            p[2] = match (m, p[2]) {
                (Anc::Off, _) => 0,
                (_, 0) => 1,
                _ => 0x11,
            };
            p[level - 2] = 1;
        } else {
            p[2] = 1;
            p[3] = (m != Anc::Off) as u8;
        }
        if m != Anc::Off {
            if let Some(i) = mode {
                p[i] = match self.old {
                    true if ambient => 0,
                    // Con tre stati il 2 è la riduzione piena, con due è l'1.
                    true => if p[3] == 2 { 2 } else { 1 },
                    false => ambient as u8,
                };
            }
            if ambient {
                p[level] = self.ambient;
            } else if self.old {
                p[level] = 0;
            }
        }
        Some(p)
    }
}

impl Talk for Sony {
    fn hello(&mut self, s: &mut Buds, out: &mut Out) {
        s.noise = &[];
        s.levels = &[];
        self.ask(&[GET_PROTOCOL, 0]);
        self.next(out);
    }

    fn feed(&mut self, bytes: &[u8], s: &mut Buds, out: &mut Out) {
        self.buf.extend_from_slice(bytes);
        for (kind, seq, p) in drain_frames(&mut self.buf) {
            match kind {
                ACK if seq == 1 - self.seq => {
                    self.seq = seq;
                    self.sent = None;
                }
                DATA | DATA_2 => out.push(build(ACK, 1 - (seq & 1), &[])),
                _ => {}
            }
            // La seconda tabella riusa gli stessi codici per altre cose.
            if kind != DATA || p.is_empty() {
                continue;
            }
            match p[0] {
                RET_PROTOCOL => self.ask(&[GET_FUNCTIONS, 0]),
                RET_FUNCTIONS if p.len() > 2 => self.functions(&p[2..], s),
                0x11 | 0x13 if self.old => self.charge(&p[1..], s),
                0x23 | 0x25 if !self.old => self.charge(&p[1..], s),
                RET_NOISE | EVENT_NOISE => self.noise(&p, s),
                _ => {}
            }
        }
        self.next(out);
    }

    fn set(&mut self, m: Anc, out: &mut Out) {
        if let (Some(p), Some(kind)) = (self.change(m), self.noise) {
            // Conta solo l'ultima scelta: quelle rimaste in coda non servono più.
            self.queue.retain(|q| !matches!(q[0], SET_NOISE | GET_NOISE));
            self.ask(&p);
            self.ask(&[GET_NOISE, kind]);
        }
        self.next(out);
    }

    fn tick(&mut self, out: &mut Out) {
        match &mut self.sent {
            Some((data, n)) if *n < TRIES => {
                *n += 1;
                out.push(build(DATA, self.seq, data));
            }
            Some(_) => self.sent = None,
            None => self.ask_battery(),
        }
        self.next(out);
    }

    fn pause(&self) -> Option<Duration> {
        self.sent.is_some().then_some(Duration::from_secs(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // Registrati da cuffie vere, dal progetto citato in alto.
    const XM5: [&str; 5] = [
        "3e 0c 01 00 00 00 08 01 00 03 00 30 18 00 00 61 3c",
        "3e 0c 00 00 00 00 5f 07 00 2e 10 ff 12 ff 13 ff 14 ff 15 ff 16 ff 17 ff 23 ff 25 36 11 ff 27 ff 29 ff 2a ff 92 ff 50 11 6b 08 70 01 90 ff a1 12 c1 ff c2 ff e2 1b f1 38 fc 0d 93 ff f6 33 f9 41 d1 3b 94 ff 40 2e 42 3a 44 ff ff 2d 19 ff f3 26 e7 1a d2 20 fd 2b b6 1d b0 42 b2 43 b8 1f b7 15 34 3f f4 23 f5 24 29 3c",
        "3e 0c 00 00 00 00 08 23 09 00 00 64 00 64 64 6c 3c",
        "3e 0c 01 00 00 00 05 23 0a 35 00 1e 92 3c",
        "3e 0c 01 00 00 00 07 67 17 01 00 01 00 14 a8 3c",
    ];
    const XM3: [&str; 3] = [
        "3e 0c 00 00 00 00 04 01 00 40 10 61 3c",
        "3e 0c 01 00 00 00 16 07 00 13 11 c1 12 13 14 30 71 62 81 42 41 51 a1 e1 e2 d1 d2 f4 39 d4 3c",
        "3e 0c 00 00 00 00 08 67 02 01 02 02 01 00 00 83 3c",
    ];
    const CLIP: [&str; 3] = [
        "3e 0c 00 00 00 00 08 01 00 03 00 30 15 00 00 5d 3c",
        "3e 0c 01 00 00 00 3f 07 00 1e 10 ff 11 ff 12 ff 13 ff 14 ff 15 ff 17 ff 19 ff 23 ff 27 ff 29 ff 2a ff 32 14 50 04 90 ff a1 05 b2 15 b8 08 c1 ff d2 09 d3 0e e1 06 e2 07 eb 10 e6 02 e8 ff e9 ff f3 0c fa 0a fd 0d 02 3c",
        "3e 0c 01 00 00 00 08 23 09 4e 00 00 00 64 64 57 3c",
    ];

    /// Manda i pacchetti registrati e conferma ogni comando, come farebbero le cuffie.
    fn replay(old: bool, lines: &[&str]) -> (Sony, Buds, Vec<Vec<u8>>) {
        let (mut t, mut s, mut asked) = (Sony::new(old), Buds::default(), Vec::new());
        let mut out = Vec::new();
        t.hello(&mut s, &mut out);
        confirm(&mut t, &mut s, out, &mut asked);
        for l in lines {
            let mut out = Vec::new();
            t.feed(&hex(l), &mut s, &mut out);
            confirm(&mut t, &mut s, out, &mut asked);
        }
        (t, s, asked)
    }

    fn confirm(t: &mut Sony, s: &mut Buds, mut out: Out, asked: &mut Vec<Vec<u8>>) {
        while !out.is_empty() {
            let mut answer = Vec::new();
            for (kind, seq, p) in drain_frames(&mut out.concat()) {
                if kind == DATA {
                    asked.push(p);
                    answer.extend(build(ACK, 1 - seq, &[]));
                }
            }
            out.clear();
            t.feed(&answer, s, &mut out);
        }
        assert!(t.sent.is_none());
    }

    fn sent(t: &mut Sony, s: &mut Buds, m: Anc) -> Vec<Vec<u8>> {
        let (mut out, mut asked) = (Vec::new(), Vec::new());
        t.set(m, &mut out);
        confirm(t, s, out, &mut asked);
        asked
    }

    #[test]
    fn pacchetti_veri_avanti_e_indietro() {
        for l in XM5.iter().chain(&XM3).chain(&CLIP) {
            let mut b = hex(l);
            let got = drain_frames(&mut b);
            assert_eq!(got.len(), 1, "{l}");
            assert_eq!(build(got[0].0, got[0].1, &got[0].2), hex(l));
        }
    }

    #[test]
    fn byte_speciali_protetti() {
        let p = build(DATA, 0, &[0x3C, 0x3D, 0x3E, 0x3F]);
        assert_eq!(p.iter().filter(|b| matches!(b, 0x3C | 0x3E)).count(), 2);
        assert_eq!(drain_frames(&mut p.clone()), [(DATA, 0, vec![0x3C, 0x3D, 0x3E, 0x3F])]);
    }

    #[test]
    fn pacchetti_spezzati_e_sporchi() {
        let mut stream = vec![0x00, 0x3E, 0x0C, 0x3C, 0x3E, 0x01];
        stream.extend(hex(XM5[3]));
        let mut broken = hex(XM5[4]);
        broken[9] ^= 1;
        stream.extend(broken);
        let (mut buf, mut got) = (Vec::new(), Vec::new());
        for b in stream {
            buf.push(b);
            got.extend(drain_frames(&mut buf));
        }
        assert_eq!(got.len(), 1);
        buf.extend([0u8; LONGEST + 1]);
        drain_frames(&mut buf);
        assert!(buf.is_empty());
    }

    #[test]
    fn auricolari_nuovi() {
        let (mut t, mut s, asked) = replay(false, &XM5);
        assert_eq!(asked, [vec![0, 0], vec![6, 0], vec![0x22, 9], vec![0x22, 10], vec![0x66, 0x17]]);
        assert_eq!(s.battery, [None, Some(100), Some(53)]);
        assert_eq!(s.anc, Some(Anc::Off));
        assert_eq!(s.noise, NOISE_ALL);
        assert!(!s.solo && s.levels.is_empty());
        assert_eq!(sent(&mut t, &mut s, Anc::High), [vec![0x68, 0x17, 1, 1, 0, 0, 0x14], vec![0x66, 0x17]]);
        assert_eq!(sent(&mut t, &mut s, Anc::Transparency)[0], [0x68, 0x17, 1, 1, 1, 0, 0x14]);
        assert_eq!(sent(&mut t, &mut s, Anc::Off)[0], [0x68, 0x17, 1, 0, 1, 0, 0x14]);
    }

    #[test]
    fn cuffie_vecchie() {
        let (mut t, mut s, asked) = replay(true, &XM3);
        assert_eq!(asked, [vec![0, 0], vec![6, 0], vec![0x10, 0], vec![0x66, 2]]);
        assert_eq!(s.anc, Some(Anc::High));
        assert!(s.solo);
        t.feed(&build(DATA, 1, &[0x11, 0, 70, 0]), &mut s, &mut Vec::new());
        assert_eq!((s.battery, s.lowest()), ([Some(70), None, None], Some(70)));
        assert_eq!(sent(&mut t, &mut s, Anc::Transparency)[0], [0x68, 2, 0x11, 2, 0, 1, 0, AMBIENT]);
        assert_eq!(sent(&mut t, &mut s, Anc::Off)[0], [0x68, 2, 0, 2, 2, 1, 0, 0]);
        // Evento vero: spente dal tasto.
        t.feed(&hex("3e 0c 01 00 00 00 08 69 02 00 02 02 01 00 00 85 3c"), &mut s, &mut Vec::new());
        assert_eq!(s.anc, Some(Anc::Off));
        assert_eq!(sent(&mut t, &mut s, Anc::High)[0], [0x68, 2, 1, 2, 2, 1, 0, 0]);
    }

    #[test]
    fn senza_controllo_del_rumore() {
        let (mut t, mut s, _) = replay(false, &CLIP);
        assert_eq!(s.battery, [Some(78), None, None]);
        assert!(s.noise.is_empty() && !s.solo);
        assert!(sent(&mut t, &mut s, Anc::High).is_empty());
    }

    #[test]
    fn senza_conferma_riprova_e_poi_lascia_stare() {
        let (mut t, mut s) = (Sony::new(false), Buds::default());
        t.hello(&mut s, &mut Vec::new());
        let mut n = 0;
        while t.pause().is_some() {
            let mut out = Vec::new();
            t.tick(&mut out);
            n += !out.is_empty() as u8;
        }
        assert_eq!(n, TRIES - 1);
    }

    #[test]
    fn dati_corti_non_rompono_nulla() {
        for old in [false, true] {
            let (mut t, mut s, _) = replay(old, if old { &XM3 } else { &XM5 });
            for cmd in 0..=255 {
                for n in 0..10 {
                    let mut p = vec![cmd];
                    p.resize(n + 1, 0x17);
                    t.feed(&build(DATA, 0, &p), &mut s, &mut Vec::new());
                    t.set(Anc::High, &mut Vec::new());
                }
            }
        }
    }
}
