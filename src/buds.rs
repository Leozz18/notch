//! Collegamento con le cuffie via RFCOMM, e lingua delle Nothing/CMF.
//! Le altre marche sono in `sony.rs` e `samsung.rs`.
//!
//! Pacchetto Nothing/CMF: 55 60 01 | comando LE | lunghezza | 00 | id | dati | CRC16-Modbus LE.
//! Nelle richieste il CRC copre intestazione e dati, nelle risposte solo i dati.
//! Nessun ciclo di controllo: quando sono collegate, tutto dorme finché arriva qualcosa.

use crate::samsung::{self, Samsung};
use crate::sony::{self, Sony};
use crate::{Event, Ui};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use windows::Win32::Devices::Bluetooth::*;
use windows::Win32::Networking::WinSock::*;
use windows::core::GUID;

const SERVICE: GUID = GUID::from_u128(0xaeac4a03_dff5_498f_843a_34487cf133eb);
const FALLBACK_CHANNEL: u32 = 15;

const GET_BATTERY: u16 = 0xC007;
const GET_ANC: u16 = 0xC01E;
const SET_ANC: u16 = 0xF00F;
const RESP_BATTERY: u16 = 0x4007;
const EVENT_BATTERY: u16 = 0xE001;
const RESP_ANC: u16 = 0x401E;
const EVENT_ANC: u16 = 0xE003;

/// Modalità come le intendono le cuffie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Anc {
    High = 1,
    Mid = 2,
    Low = 3,
    Adaptive = 4,
    Off = 5,
    Transparency = 7,
}

impl Anc {
    fn from_wire(b: u8) -> Option<Self> {
        Some(match b {
            1 => Self::High,
            2 => Self::Mid,
            3 => Self::Low,
            4 => Self::Adaptive,
            5 => Self::Off,
            7 => Self::Transparency,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Link {
    #[default]
    NotPaired,
    Disconnected,
    Connecting,
    Connected,
}

pub const NOISE_ALL: &[Anc] = &[Anc::Off, Anc::Transparency, Anc::High];
pub const NOISE_AMBIENT: &[Anc] = &[Anc::Off, Anc::Transparency];
pub const NOISE_CANCEL: &[Anc] = &[Anc::Off, Anc::High];
const LEVELS_ALL: &[Anc] = &[Anc::Low, Anc::Mid, Anc::High, Anc::Adaptive];

#[derive(Clone, PartialEq, Debug)]
pub struct Buds {
    pub link: Link,
    pub name: String,
    /// Sinistra, destra, custodia: percentuale.
    pub battery: [Option<u8>; 3],
    pub anc: Option<Anc>,
    /// Scelte che queste cuffie hanno; `High` sta per riduzione.
    pub noise: &'static [Anc],
    /// Intensità della riduzione; vuoto se non si può scegliere.
    pub levels: &'static [Anc],
    /// Una sola batteria, come nelle cuffie ad archetto.
    pub solo: bool,
}

impl Default for Buds {
    fn default() -> Self {
        Self {
            link: Link::default(),
            name: String::new(),
            battery: [None; 3],
            anc: None,
            noise: NOISE_ALL,
            levels: LEVELS_ALL,
            solo: false,
        }
    }
}

impl Buds {
    /// La carica che conta: l'auricolare più scarico.
    pub fn lowest(&self) -> Option<u8> {
        [self.battery[0], self.battery[1]].into_iter().flatten().min()
    }

    fn apply(&mut self, cmd: u16, p: &[u8]) {
        match cmd {
            RESP_BATTERY | EVENT_BATTERY if !p.is_empty() => {
                for pair in p[1..].chunks_exact(2).take(p[0] as usize) {
                    if let Some(slot) = (pair[0] as usize).checked_sub(2).and_then(|i| self.battery.get_mut(i)) {
                        *slot = Some((pair[1] & 0x7F).min(100));
                    }
                }
            }
            RESP_ANC | EVENT_ANC => {
                if let Some(m) = p.get(1).or(p.first()).and_then(|b| Anc::from_wire(*b)) {
                    self.anc = Some(m);
                }
            }
            _ => {}
        }
    }
}

/// Pacchetti da mandare, uno per invio: alcune cuffie non leggono quelli uniti.
pub type Out = Vec<Vec<u8>>;

/// La lingua di una marca: legge ciò che arriva e prepara le risposte.
pub trait Talk {
    fn hello(&mut self, s: &mut Buds, out: &mut Out);
    fn feed(&mut self, bytes: &[u8], s: &mut Buds, out: &mut Out);
    fn set(&mut self, m: Anc, out: &mut Out);
    /// Chiamata quando per un po' non succede nulla.
    fn tick(&mut self, out: &mut Out);
    /// Attesa più breve del solito, se aspetta una risposta.
    fn pause(&self) -> Option<Duration> {
        None
    }
}

pub enum Command {
    Connect,
    SetAnc(Anc),
    Bytes(u32, Vec<u8>),
    Closed(u32),
    Stop,
}

fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |mut c, b| {
        c ^= *b as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xA001 } else { c >> 1 };
        }
        c
    })
}

fn build(cmd: u16, data: &[u8], id: u8) -> Vec<u8> {
    let [lo, hi] = cmd.to_le_bytes();
    let mut p = vec![0x55, 0x60, 0x01, lo, hi, data.len() as u8, 0, id];
    p.extend_from_slice(data);
    p.extend_from_slice(&crc(&p).to_le_bytes());
    p
}

/// Estrae i pacchetti completi, scartando i byte che non ne fanno parte.
fn drain_frames(buf: &mut Vec<u8>) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        let b = &buf[i..];
        if b[0] != 0x55 {
            i += 1;
            continue;
        }
        if b.len() < 8 {
            break;
        }
        let end = 8 + b[5] as usize;
        if b.len() < end + 2 {
            break;
        }
        let want = u16::from_le_bytes([b[end], b[end + 1]]);
        if want == crc(&b[8..end]) || want == crc(&b[..end]) {
            out.push((u16::from_le_bytes([b[3], b[4]]), b[8..end].to_vec()));
            i += end + 2;
        } else {
            i += 1;
        }
    }
    buf.drain(..i);
    out
}

fn is_ours(name: &str) -> bool {
    let n = name.to_lowercase();
    (n.contains("cmf") || n.contains("nothing") || n.starts_with("ear (") || n == "ear")
        && !n.contains("watch")
        && !n.contains(" phone")
}

#[derive(Default)]
struct Nothing {
    buf: Vec<u8>,
    op: u8,
}

impl Nothing {
    fn ask(&mut self, cmd: u16, data: &[u8], out: &mut Out) {
        self.op = self.op.wrapping_add(1);
        out.push(build(cmd, data, self.op));
    }
}

impl Talk for Nothing {
    fn hello(&mut self, _: &mut Buds, out: &mut Out) {
        self.ask(GET_BATTERY, &[], out);
        self.ask(GET_ANC, &[], out);
    }

    fn feed(&mut self, bytes: &[u8], s: &mut Buds, _: &mut Out) {
        self.buf.extend_from_slice(bytes);
        for (cmd, data) in drain_frames(&mut self.buf) {
            s.apply(cmd, &data);
        }
    }

    fn set(&mut self, m: Anc, out: &mut Out) {
        // Rilegge subito: a schermo resta ciò che le cuffie confermano.
        self.ask(SET_ANC, &[1, m as u8, 0], out);
        self.ask(GET_ANC, &[], out);
    }

    fn tick(&mut self, out: &mut Out) {
        self.ask(GET_BATTERY, &[], out);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Brand {
    Samsung,
    Sony,
    Nothing,
}

fn brand(name: &str) -> Option<Brand> {
    let n = name.to_lowercase();
    let n = n.strip_prefix("le_").unwrap_or(&n);
    if is_ours(name) {
        Some(Brand::Nothing)
    } else if ["wh-", "wf-", "wi-", "linkbuds", "ult wear"].iter().any(|p| n.starts_with(p)) {
        Some(Brand::Sony)
    } else if samsung::is_ours(name) {
        Some(Brand::Samsung)
    } else {
        None
    }
}

struct Device {
    brand: Brand,
    addr: u64,
    name: String,
    connected: bool,
}

/// Cerca tra i dispositivi già abbinati, senza usare la radio.
fn find_device() -> Option<Device> {
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnConnected: true.into(),
        ..Default::default()
    };
    let mut info = BLUETOOTH_DEVICE_INFO { dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    let mut best: Option<Device> = None;
    unsafe {
        let find = BluetoothFindFirstDevice(&params, &mut info).ok()?;
        loop {
            let len = info.szName.iter().position(|c| *c == 0).unwrap_or(info.szName.len());
            let name = String::from_utf16_lossy(&info.szName[..len]);
            let connected = info.fConnected.as_bool();
            // Prima chi è collegato; a parità, l'ordine delle marche.
            if let Some(brand) = brand(&name)
                && best.as_ref().is_none_or(|b| (connected, brand) > (b.connected, b.brand))
            {
                best = Some(Device { brand, addr: info.Address.Anonymous.ullLong, name, connected });
            }
            if BluetoothFindNextDevice(find, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(find);
    }
    best
}

struct Conn {
    socket: SOCKET,
    generation: u32,
    talk: Box<dyn Talk>,
}

impl Conn {
    fn open(d: &Device, generation: u32, tx: &Sender<Command>) -> Option<Self> {
        let (socket, talk): (_, Box<dyn Talk>) = match d.brand {
            Brand::Nothing => {
                let s = Self::dial(d.addr, SERVICE, 0).or_else(|| Self::dial(d.addr, GUID::zeroed(), FALLBACK_CHANNEL))?;
                (s, Box::new(Nothing::default()))
            }
            Brand::Sony => match Self::dial(d.addr, sony::SERVICE, 0) {
                Some(s) => (s, Box::new(Sony::new(false))),
                None => (Self::dial(d.addr, sony::SERVICE_OLD, 0)?, Box::new(Sony::new(true))),
            },
            Brand::Samsung => {
                let t = Samsung::new(&d.name);
                (Self::dial(d.addr, t.service(), 0)?, Box::new(t))
            }
        };
        let (raw, tx) = (socket.0, tx.clone());
        std::thread::spawn(move || {
            let mut chunk = [0u8; 512];
            loop {
                let n = unsafe { recv(SOCKET(raw), &mut chunk, SEND_RECV_FLAGS(0)) };
                if n <= 0 {
                    break;
                }
                if tx.send(Command::Bytes(generation, chunk[..n as usize].to_vec())).is_err() {
                    return;
                }
            }
            let _ = tx.send(Command::Closed(generation));
        });
        Some(Self { socket, generation, talk })
    }

    fn dial(addr: u64, service: GUID, port: u32) -> Option<SOCKET> {
        unsafe {
            let s = socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM as i32).ok()?;
            let sa = SOCKADDR_BTH { addressFamily: AF_BTH, btAddr: addr, serviceClassId: service, port };
            if connect(s, (&raw const sa).cast(), size_of::<SOCKADDR_BTH>() as i32) == 0 {
                Some(s)
            } else {
                closesocket(s);
                None
            }
        }
    }

    fn send(&self, out: &Out) -> bool {
        out.iter().all(|p| unsafe { send(self.socket, p, SEND_RECV_FLAGS(0)) == p.len() as i32 })
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        unsafe {
            shutdown(self.socket, SD_BOTH);
            closesocket(self.socket);
        }
    }
}

pub fn spawn(ui: Ui) -> Sender<Command> {
    let (tx, rx) = channel();
    let inner = tx.clone();
    std::thread::spawn(move || {
        let mut data = WSADATA::default();
        if unsafe { WSAStartup(0x0202, &mut data) } == 0 {
            run(ui, rx, inner);
        }
    });
    tx
}

fn run(ui: Ui, rx: Receiver<Command>, tx: Sender<Command>) {
    let mut state = Buds::default();
    let mut conn: Option<Conn> = None;
    let mut generation = 0;
    let mut wait = Duration::ZERO;
    let mut failures = 0u32;
    loop {
        let before = state.clone();
        let msg = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if matches!(msg, Some(Command::Stop)) {
            return;
        }
        let asked = matches!(msg, Some(Command::Connect));
        let mut lost = false;
        if let Some(c) = &mut conn {
            let mut out = Out::new();
            match msg {
                Some(Command::Bytes(g, data)) if c.generation == g => c.talk.feed(&data, &mut state, &mut out),
                Some(Command::Closed(g)) => lost = c.generation == g,
                Some(Command::SetAnc(m)) => c.talk.set(m, &mut out),
                Some(_) => {}
                None => c.talk.tick(&mut out),
            }
            lost = lost || !c.send(&out);
        }
        if lost {
            conn = None;
            state = Buds { link: Link::Disconnected, name: state.name, ..Default::default() };
        }
        // Cerca solo a riposo o su richiesta, mai per ogni messaggio.
        if conn.is_none() && !lost && (asked || wait.is_zero() || state.link != Link::Connected) {
            match find_device() {
                None => state = Buds::default(),
                Some(d) => {
                    state = Buds { link: Link::Disconnected, name: d.name.clone(), ..Default::default() };
                    if d.connected || asked {
                        if asked {
                            state.link = Link::Connecting;
                            ui.send(Event::Buds(state.clone()));
                        }
                        generation += 1;
                        conn = Conn::open(&d, generation, &tx);
                        state.link = if conn.is_some() { Link::Connected } else { Link::Disconnected };
                        failures = if conn.is_some() { 0 } else { failures + 1 };
                        if let Some(c) = &mut conn {
                            let mut out = Vec::new();
                            c.talk.hello(&mut state, &mut out);
                            c.send(&out);
                        }
                        if asked && conn.is_none() {
                            ui.send(Event::Buds(state.clone()));
                        }
                    }
                }
            }
        }
        wait = match &conn {
            Some(c) => c.talk.pause().unwrap_or(Duration::from_secs(300)),
            None => Duration::from_secs(10 << failures.min(3)),
        };
        if state != before || asked {
            ui.send(Event::Buds(state.clone()));
        }
    }
}

/// Cuffie finte, per provare l'interfaccia senza quelle vere.
pub fn spawn_demo(ui: Ui) -> Sender<Command> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // NOTCH_CUFFIE sceglie quali cuffie fingere.
        let like: (&str, &[Anc], &[Anc], bool) = match std::env::var("NOTCH_CUFFIE").as_deref() {
            Ok("sony") => ("WH-1000XM5", NOISE_ALL, &[], true),
            Ok("fe") => ("Galaxy Buds FE", NOISE_ALL, &[Anc::Low, Anc::High], false),
            Ok("plus") => ("Galaxy Buds+", NOISE_AMBIENT, &[], false),
            Ok("clip") => ("LinkBuds Clip", &[], &[], false),
            _ => ("CMF Buds", NOISE_ALL, LEVELS_ALL, false),
        };
        let (name, noise, levels, solo) = like;
        let mut s = Buds { name: name.into(), noise, levels, solo, link: Link::Disconnected, ..Default::default() };
        ui.send(Event::Buds(s.clone()));
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Command::Connect => {
                    s.link = Link::Connecting;
                    ui.send(Event::Buds(s.clone()));
                    std::thread::sleep(Duration::from_millis(600));
                    s = Buds {
                        link: Link::Connected,
                        battery: if solo { [Some(82), None, None] } else { [Some(82), Some(79), Some(64)] },
                        anc: noise.last().copied(),
                        ..s
                    };
                }
                Command::SetAnc(m) => s.anc = Some(m),
                Command::Stop => return,
                _ => {}
            }
            ui.send(Event::Buds(s.clone()));
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(cmd: u16, data: &[u8]) -> Vec<u8> {
        let mut p = build(cmd, data, 1);
        let end = p.len() - 2;
        p.truncate(end);
        p.extend_from_slice(&crc(data).to_le_bytes());
        p
    }

    #[test]
    fn crc_di_riferimento() {
        assert_eq!(crc(b"123456789"), 0x4B37);
        assert_eq!(crc(&[]), 0xFFFF);
    }

    #[test]
    fn comando_riduzione() {
        let p = build(SET_ANC, &[1, Anc::High as u8, 0], 7);
        assert_eq!(p[..11], [0x55, 0x60, 0x01, 0x0F, 0xF0, 3, 0, 7, 1, 1, 0]);
        assert_eq!(p[11..], crc(&p[..11]).to_le_bytes());
    }

    #[test]
    fn pacchetti_spezzati_e_sporchi() {
        let mut stream = vec![0x00, 0x55, 0xAA];
        stream.extend(response(RESP_BATTERY, &[3, 2, 82, 3, 0x80 | 79, 4, 64]));
        stream.extend(response(EVENT_ANC, &[1, 7, 0]));
        let (mut buf, mut got) = (Vec::new(), Vec::new());
        for b in stream {
            buf.push(b);
            got.extend(drain_frames(&mut buf));
        }
        assert!(buf.is_empty());
        let mut s = Buds::default();
        for (cmd, data) in &got {
            s.apply(*cmd, data);
        }
        assert_eq!(s.battery, [Some(82), Some(79), Some(64)]);
        assert_eq!(s.anc, Some(Anc::Transparency));
        assert_eq!(s.lowest(), Some(79));
    }

    #[test]
    fn i_comandi_cmf_non_cambiano() {
        let (mut t, mut s, mut out) = (Nothing::default(), Buds::default(), Vec::new());
        t.hello(&mut s, &mut out);
        t.set(Anc::High, &mut out);
        t.tick(&mut out);
        let want = [
            build(GET_BATTERY, &[], 1),
            build(GET_ANC, &[], 2),
            build(SET_ANC, &[1, 1, 0], 3),
            build(GET_ANC, &[], 4),
            build(GET_BATTERY, &[], 5),
        ];
        assert_eq!(out, want, "un invio per comando, come sempre");
        t.feed(&response(RESP_BATTERY, &[3, 2, 82, 3, 79, 4, 64]), &mut s, &mut out);
        assert_eq!(s.battery, [Some(82), Some(79), Some(64)]);
        assert_eq!((s.noise, s.levels), (NOISE_ALL, LEVELS_ALL));
    }

    #[test]
    fn dati_strani_non_rompono_nulla() {
        let mut s = Buds::default();
        for p in [&[][..], &[9], &[2, 2], &[1, 0, 50], &[1, 200, 50], &[0, 99]] {
            for cmd in [RESP_BATTERY, RESP_ANC] {
                s.apply(cmd, p);
            }
        }
        assert_eq!(s.battery, [None; 3]);
    }

    #[test]
    fn riconosce_le_cuffie() {
        for n in ["CMF Buds Pro 2", "CMF Headphone Pro", "Nothing Ear (a)", "Ear (2)"] {
            assert!(is_ours(n), "{n}");
        }
        for n in ["CMF Watch Pro", "Nothing Phone (2)", "Wireless Controller", "Galaxy Buds"] {
            assert!(!is_ours(n), "{n}");
        }
        for (n, want) in [
            ("CMF Buds", Some(Brand::Nothing)),
            ("WH-1000XM5", Some(Brand::Sony)),
            ("LE_WF-1000XM4", Some(Brand::Sony)),
            ("LinkBuds S", Some(Brand::Sony)),
            ("Galaxy Buds2 Pro (1A2B)", Some(Brand::Samsung)),
            ("Wireless Controller", None),
            ("Redmi Buds 4 Pro", None),
        ] {
            assert_eq!(brand(n), want, "{n}");
        }
        assert!(Brand::Nothing > Brand::Sony, "a parità restano le CMF");
    }
}
