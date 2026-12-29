//! Quick Share: il dialogo cifrato con l'altro dispositivo, in ricezione e in invio.
//!
//! Scritto a partire dalla descrizione pubblica del protocollo (NearDrop, UKEY2).
//! Tutto ciò che arriva è trattato come non affidabile finché non è verificato.

use crate::lang::tr;
use crate::crypto::{self, Aes, Pair, Point};
use crate::files::{Item, Kind};
use crate::proto::{Fields, Msg, base64};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

const CHUNK: usize = 512 * 1024;
const MAX_FRAME: usize = 8 * 1024 * 1024;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const STEP: Duration = Duration::from_secs(15);
const ANSWER: Duration = Duration::from_secs(60);
const BEAT: Duration = Duration::from_secs(8);
const PROTOCOL: &str = "AES_256_CBC-HMAC_SHA256";
const P256: u64 = 100;

/// Novità per chi guarda.
pub enum News {
    /// Qualcuno vuole mandare qualcosa: aspetta una risposta.
    Ask { who: String, what: String, code: String, reply: Sender<Reply> },
    /// L'altro dispositivo deve confermare; il codice è lo stesso sui due schermi.
    Waiting { code: String, reply: Sender<Reply> },
    Progress(u8),
    Received { files: Vec<PathBuf>, texts: Vec<String> },
    Sent(usize),
    Ended(End),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reply {
    Accept,
    Refuse,
    Cancel,
}

/// Perché uno scambio non è arrivato in fondo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Lost,
    /// L'altro lato non ha rispettato il protocollo, o qualcuno si è messo in mezzo.
    Protocol(&'static str),
    Refused,
    Cancelled,
    NoSpace,
    Unsupported,
    TimedOut,
    Disk,
}

impl End {
    pub fn text(self) -> &'static str {
        match self {
            End::Lost => tr(["Collegamento interrotto", "Connection lost"]),
            End::Protocol(_) => tr(["Dispositivo non compatibile", "Device not supported"]),
            End::Refused => tr(["Invio rifiutato", "Transfer declined"]),
            End::Cancelled => tr(["Scambio annullato", "Transfer cancelled"]),
            End::NoSpace => tr(["Spazio insufficiente", "Not enough space"]),
            End::Unsupported => tr(["Contenuto non supportato", "Content not supported"]),
            End::TimedOut => tr(["Nessuna risposta", "No response"]),
            End::Disk => tr(["File non leggibile", "Can't read the file"]),
        }
    }
}

type Res<T> = Result<T, End>;

impl From<std::io::Error> for End {
    fn from(_: std::io::Error) -> Self {
        End::Lost
    }
}

thread_local! {
    static DIARY: RefCell<(Option<Instant>, Vec<String>)> = const { RefCell::new((None, Vec::new())) };
}

/// Annota un passaggio dello scambio: solo tipi e misure, mai nomi o contenuti.
fn note(what: impl FnOnce() -> String) {
    DIARY.with_borrow_mut(|(start, lines)| {
        if lines.len() < 300 {
            let t = start.get_or_insert_with(Instant::now).elapsed().as_millis();
            lines.push(format!("{t:>6} ms  {}", what()));
        }
    });
}

/// Il racconto dell'ultimo scambio fatto da questo thread.
pub fn diary() -> String {
    DIARY.with_borrow(|(_, lines)| lines.join("\n"))
}

fn bad<T>(why: &'static str) -> Res<T> {
    Err(End::Protocol(why))
}

// ---- Chi siamo ----

/// Il nostro nome in rete.
#[derive(Clone)]
pub struct Me {
    pub id: String,
    pub info: Vec<u8>,
}

/// Quello che un dispositivo dice di sé.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Info {
    pub name: Option<String>,
    pub qr: Option<Vec<u8>>,
}

impl Me {
    pub fn new(name: &str) -> Self {
        let id = crypto::random::<4>().map(|b| b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"[b as usize % 32] as char);
        let mut n = name.len().min(60);
        while !name.is_char_boundary(n) {
            n -= 1;
        }
        // Versione 0, visibile, computer portatile (3).
        let mut info = vec![3 << 1];
        info.extend(crypto::random::<16>());
        info.push(n as u8);
        info.extend(&name.as_bytes()[..n]);
        Self { id: id.iter().collect(), info }
    }

    /// Nome del servizio da annunciare in rete.
    pub fn instance(&self) -> String {
        base64(&[&[0x23], self.id.as_bytes(), &[0xFC, 0x9F, 0x5E, 0, 0]].concat())
    }
}

impl Info {
    pub fn parse(b: &[u8]) -> Option<Self> {
        let hidden = *b.first()? & 0x10 != 0;
        let mut rest = b.get(17..)?;
        let mut out = Self::default();
        if !hidden {
            let (n, r) = rest.split_first()?;
            let (name, r) = r.split_at_checked(*n as usize)?;
            out.name = Some(clean(&String::from_utf8_lossy(name))).filter(|n| !n.is_empty());
            rest = r;
        }
        while let [kind, n, r @ ..] = rest {
            let Some((v, r)) = r.split_at_checked(*n as usize) else { break };
            if *kind == 1 {
                out.qr = Some(v.to_vec());
            }
            rest = r;
        }
        Some(out)
    }
}

/// Testo altrui da mostrare: niente caratteri invisibili né che ribaltano la scritta.
pub fn clean(s: &str) -> String {
    let hidden = |c: &char| c.is_control() || matches!(*c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    s.chars().filter(|c| !hidden(c)).take(40).collect::<String>().trim().into()
}

/// Il codice da inquadrare: chi lo legge si fa riconoscere senza farsi vedere dagli altri.
pub struct Qr {
    pair: Pair,
    token: [u8; 16],
    name_key: [u8; 16],
    pub url: String,
}

impl Qr {
    pub fn new() -> Self {
        let pair = Pair::signing();
        let mut key = vec![0, 0, 2 + (pair.public.1[31] & 1)];
        key.extend(pair.public.0);
        Self {
            token: crypto::hkdf(&key, &[], b"advertisingContext"),
            name_key: crypto::hkdf(&key, &[], b"encryptionKey"),
            url: format!("https://quickshare.google/qrcode#key={}", base64(&key)),
            pair,
        }
    }

    /// Se il dispositivo ha inquadrato questo codice, il suo nome.
    pub fn matches(&self, i: &Info) -> Option<String> {
        let v = i.qr.as_ref()?;
        if crypto::same(v, &self.token) {
            return Some(i.name.clone().unwrap_or_else(|| tr(["Telefono", "Phone"]).into()));
        }
        let (iv, data) = v.split_at_checked(12)?;
        let name = crypto::open_gcm(&self.name_key, iv, &self.token, data)?;
        Some(clean(&String::from_utf8_lossy(&name)))
    }
}

// ---- Collegamento ----

struct Keys {
    seal: Aes,
    sign: [u8; 32],
    open: Aes,
    check: [u8; 32],
    sent: u64,
    got: u64,
}

struct Wire {
    s: TcpStream,
    scratch: Vec<u8>,
    buf: Vec<u8>,
    from: usize,
    keys: Option<Keys>,
    beat: Instant,
    heard: Instant,
    parts: HashMap<u64, Vec<u8>>,
}

/// Un pezzo di dialogo già verificato e decifrato.
enum In {
    Bytes(u64, Vec<u8>),
    /// Identificativo, posizione, dati, ultimo pezzo.
    File(u64, u64, Vec<u8>, bool),
    Cancelled,
}

impl Wire {
    fn new(s: TcpStream) -> Res<Self> {
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_millis(100)))?;
        s.set_write_timeout(Some(STEP))?;
        let now = Instant::now();
        let (scratch, buf) = (vec![0; 128 * 1024], Vec::new());
        Ok(Self { s, scratch, buf, from: 0, keys: None, beat: now, heard: now, parts: HashMap::new() })
    }

    /// Un messaggio intero, se c'è. Con `wait` aspetta un attimo che arrivi.
    fn frame(&mut self, wait: bool) -> Res<Option<Vec<u8>>> {
        loop {
            let b = &self.buf[self.from..];
            if let Some((n, rest)) = b.split_first_chunk::<4>() {
                let n = u32::from_be_bytes(*n) as usize;
                if n > if self.keys.is_some() { MAX_FRAME } else { 64 * 1024 } {
                    return bad("messaggio troppo grande");
                }
                if let Some(m) = rest.get(..n) {
                    let m = m.to_vec();
                    self.from += 4 + n;
                    self.heard = Instant::now();
                    return Ok(Some(m));
                }
            }
            self.buf.drain(..std::mem::take(&mut self.from));
            if !wait {
                self.s.set_nonblocking(true)?;
            }
            let r = self.s.read(&mut self.scratch);
            if !wait {
                self.s.set_nonblocking(false)?;
            }
            match r {
                Ok(0) => return Err(End::Lost),
                Ok(n) => self.buf.extend_from_slice(&self.scratch[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Ok(None),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(End::Lost),
            }
        }
    }

    /// Un messaggio della fase iniziale, non ancora cifrata.
    fn plain(&mut self) -> Res<Vec<u8>> {
        let end = Instant::now() + STEP;
        while Instant::now() < end {
            if let Some(m) = self.frame(true)? {
                return Ok(m);
            }
        }
        Err(End::TimedOut)
    }

    fn write(&mut self, m: &[u8]) -> Res<()> {
        let mut out = Vec::with_capacity(m.len() + 4);
        out.extend((m.len() as u32).to_be_bytes());
        out.extend(m);
        Ok(self.s.write_all(&out)?)
    }

    /// Spedisce un messaggio di collegamento, cifrato appena esistono le chiavi.
    fn offline(&mut self, kind: u64, field: u32, body: Msg) -> Res<()> {
        let m = Msg::default().num(1, 1).msg(2, Msg::default().num(1, kind).msg(field, body));
        let Some(k) = &mut self.keys else { return self.write(&m.0) };
        k.sent += 1;
        let iv = crypto::random();
        let sealed = k.seal.encrypt(&iv, &Msg::default().bytes(1, &m.0).num(2, k.sent).0);
        let Some(sealed) = sealed else { return bad("cifratura") };
        let meta = Msg::default().num(1, 13).num(2, 1);
        let header = Msg::default().num(1, 1).num(2, 2).bytes(5, &iv).msg(6, meta);
        let hb = Msg::default().msg(1, header).bytes(2, &sealed);
        let sign = crypto::hmac(&k.sign, &hb.0);
        self.write(&Msg::default().msg(1, hb).bytes(2, &sign).0)
    }

    fn payload(&mut self, id: u64, kind: u64, total: u64, offset: u64, body: &[u8], last: bool) -> Res<()> {
        let header = Msg::default().num(1, id).num(2, kind).num(3, total).num(4, 0);
        let chunk = Msg::default().num(1, last as u64).num(2, offset).bytes(3, body);
        self.offline(3, 4, Msg::default().num(1, 1).msg(2, header).msg(3, chunk))
    }

    /// Un messaggio di trattativa. Android li divide in due: dati, poi il segnale di fine.
    fn talk(&mut self, kind: u64, field: u32, body: Msg) -> Res<()> {
        note(|| format!("mando: trattativa {kind}"));
        let m = Msg::default().num(1, 1).msg(2, Msg::default().num(1, kind).msg(field, body)).0;
        let (id, n) = (number(), m.len() as u64);
        self.payload(id, 1, n, 0, &m, false)?;
        self.payload(id, 1, n, n, &[], true)
    }

    fn unseal(&mut self, m: &[u8]) -> Option<Vec<u8>> {
        let k = self.keys.as_mut()?;
        let f = Fields::parse(m)?;
        let hb = f.bytes(1)?;
        if !crypto::same(&crypto::hmac(&k.check, hb), f.bytes(2)?) {
            return None;
        }
        let f = Fields::parse(hb)?;
        let clear = k.open.decrypt(f.msg(1)?.bytes(5)?, f.bytes(2)?)?;
        let f = Fields::parse(&clear)?;
        k.got += 1;
        // Un messaggio ripetuto o saltato è un tentativo di manomissione.
        (f.num(2)? == k.got).then(|| f.bytes(1).map(<[u8]>::to_vec))?
    }

    /// Il prossimo pezzo di dialogo, se c'è; intanto tiene vivo il collegamento.
    fn next(&mut self, wait: bool) -> Res<Option<In>> {
        if self.beat.elapsed() > BEAT {
            self.beat = Instant::now();
            self.offline(5, 6, Msg::default().num(1, 0))?;
        }
        while let Some(m) = self.frame(wait)? {
            let Some(clear) = self.unseal(&m) else { return bad("messaggio non autentico") };
            let Some(v1) = Fields::parse(&clear).and_then(|f| f.msg(2)) else { return bad("messaggio illeggibile") };
            let kind = v1.num(1);
            if kind != Some(3) {
                note(|| format!("ricevuto: collegamento {kind:?}"));
            }
            match kind {
                Some(5) => {
                    if v1.msg(6).and_then(|k| k.num(1)) != Some(1) {
                        self.offline(5, 6, Msg::default().num(1, 1))?;
                    }
                }
                Some(6) => {
                    let ask = v1.msg(7).is_some_and(|d| d.num(1) == Some(1));
                    note(|| format!("l'altro chiude, chiede conferma: {ask}"));
                    if ask {
                        let _ = self.offline(6, 7, Msg::default().num(1, 1).num(2, 1));
                    }
                    return Err(End::Lost);
                }
                Some(3) => {
                    let Some(p) = v1.msg(4) else { return bad("pezzo vuoto") };
                    let id = p.msg(2).and_then(|h| h.num(1));
                    note(|| {
                        let (h, c) = (p.msg(2).unwrap_or_default(), p.msg(3).unwrap_or_default());
                        let event = p.msg(4).and_then(|c| c.num(1));
                        let n = c.bytes(3).map_or(0, <[u8]>::len);
                        format!("ricevuto: dati {:?} tipo {:?} da {:?} byte {n} fine {:?} evento {event:?}", p.num(1), h.num(2), c.num(2), c.num(1))
                    });
                    if p.num(1) == Some(2) {
                        // 1: errore, 2: annullato.
                        if matches!(p.msg(4).and_then(|c| c.num(1)), Some(1 | 2)) {
                            return Ok(Some(In::Cancelled));
                        }
                        continue;
                    }
                    let (Some(h), Some(c), Some(id)) = (p.msg(2), p.msg(3), id) else { continue };
                    let (offset, last) = (c.num(2).unwrap_or(0), c.num(1).unwrap_or(0) & 1 == 1);
                    let body = c.bytes(3).unwrap_or_default();
                    match h.num(2) {
                        Some(2) => return Ok(Some(In::File(id, offset, body.to_vec(), last))),
                        Some(1) => {
                            if self.parts.len() > 32 {
                                return bad("troppi messaggi insieme");
                            }
                            let part = self.parts.entry(id).or_default();
                            if offset != part.len() as u64 || part.len() + body.len() > MAX_BYTES {
                                return bad("messaggio fuori posto");
                            }
                            part.extend_from_slice(body);
                            if last {
                                return Ok(self.parts.remove(&id).map(|b| In::Bytes(id, b)));
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Aspetta un messaggio di trattativa preciso.
    fn expect(&mut self, kind: u64, field: u32, limit: Duration, replies: &Receiver<Reply>) -> Res<Vec<u8>> {
        let end = Instant::now() + limit;
        loop {
            if replies.try_recv() == Ok(Reply::Cancel) {
                self.cancel();
                return Err(End::Cancelled);
            }
            match self.next(true)? {
                Some(In::Cancelled) => return Err(End::Cancelled),
                Some(In::Bytes(_, b)) => match negotiation(&b).inspect(|n| note(|| format!("trattativa {}, aspettavo {kind}", n.0))) {
                    Some((6, _)) => return Err(End::Cancelled),
                    Some((k, v1)) if k == kind => return Ok(v1.bytes(field).unwrap_or_default().to_vec()),
                    _ => {}
                },
                _ if Instant::now() > end => return Err(End::TimedOut),
                _ => {}
            }
        }
    }

    fn cancel(&mut self) {
        let m = Msg::default().num(1, 1).msg(2, Msg::default().num(1, 6)).0;
        let id = number();
        let _ = self.payload(id, 1, m.len() as u64, 0, &m, false);
        let _ = self.payload(id, 1, m.len() as u64, m.len() as u64, &[], true);
        self.goodbye(Duration::from_secs(1));
    }

    /// Saluta e aspetta che l'altro abbia letto tutto prima di chiudere.
    fn goodbye(&mut self, linger: Duration) {
        let _ = self.offline(6, 7, Msg::default());
        let _ = self.s.shutdown(Shutdown::Write);
        let end = Instant::now() + linger;
        while Instant::now() < end {
            match self.s.read(&mut self.scratch) {
                Ok(0) => break,
                Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
                _ => {}
            }
        }
    }

    /// Deriva le chiavi delle due direzioni. Restituisce il segreto da cui nasce il codice.
    fn derive(&mut self, secret: [u8; 32], m1: &[u8], m2: &[u8], server: bool) -> [u8; 32] {
        let dhs = crypto::sha256(&secret);
        let info = [m1, m2].concat();
        let auth: [u8; 32] = crypto::hkdf(&dhs, b"UKEY2 v1 auth", &info);
        let next: [u8; 32] = crypto::hkdf(&dhs, b"UKEY2 v1 next", &info);
        let (d2d, sm) = (crypto::sha256(b"D2D"), crypto::sha256(b"SecureMessage"));
        let side = |who: &[u8]| -> ([u8; 32], [u8; 32]) {
            let k: [u8; 32] = crypto::hkdf(&next, &d2d, who);
            (crypto::hkdf(&k, &sm, b"ENC:2"), crypto::hkdf(&k, &sm, b"SIG:1"))
        };
        let (client, srv) = (side(b"client"), side(b"server"));
        let (ours, theirs) = if server { (srv, client) } else { (client, srv) };
        self.keys = Some(Keys {
            seal: Aes::new(&ours.0),
            sign: ours.1,
            open: Aes::new(&theirs.0),
            check: theirs.1,
            sent: 0,
            got: 0,
        });
        auth
    }

    /// Entrambi si dicono disponibili, poi si passa al dialogo cifrato.
    fn agree(&mut self, derive: impl FnOnce(&mut Self) -> [u8; 32]) -> Res<[u8; 32]> {
        let system = Msg::default().num(1, 3);
        self.offline(2, 3, Msg::default().num(1, 0).num(3, 1).msg(4, system))?;
        let m = self.plain()?;
        let v1 = Fields::parse(&m).and_then(|f| f.msg(2)).filter(|v| v.num(1) == Some(2));
        let answer = v1.and_then(|v| v.msg(3));
        note(|| format!("collegamento: {:?}", answer.as_ref().map(|r| (r.num(3), r.num(1), r.num(5), r.num(7)))));
        match answer.map(|r| (r.num(3), r.num(1))) {
            Some((Some(1), _) | (None, Some(0) | None)) => Ok(derive(self)),
            Some(_) => Err(End::Refused),
            None => bad("risposta di collegamento"),
        }
    }

    /// Le presentazioni di Google: senza account comune si risponde "non verificabile".
    fn introduce(&mut self, replies: &Receiver<Reply>, qr: Option<[u8; 64]>) -> Res<()> {
        let mut m = Msg::default().bytes(1, &crypto::random::<72>()).bytes(2, &crypto::random::<6>());
        if let Some(q) = qr {
            m = m.bytes(4, &q);
        }
        self.talk(3, 4, m)?;
        self.expect(3, 4, STEP, replies)?;
        self.talk(4, 5, Msg::default().num(1, 3))?;
        self.expect(4, 5, STEP, replies).map(drop)
    }
}

/// Tipo e contenuto di un messaggio di trattativa.
fn negotiation(b: &[u8]) -> Option<(u64, Fields<'_>)> {
    let v1 = Fields::parse(b)?.msg(2)?;
    Some((v1.num(1)?, v1))
}

fn number() -> u64 {
    u64::from_le_bytes(crypto::random()) >> 1
}

/// Le quattro cifre mostrate sui due schermi.
fn pin(auth: &[u8]) -> String {
    let (mut h, mut m) = (0i32, 1i32);
    for b in auth {
        h = (h + *b as i8 as i32 * m) % 9973;
        m = m * 31 % 9973;
    }
    format!("{:04}", h.abs())
}

// ---- Scambio delle chiavi (UKEY2) ----

fn ukey(kind: u64, m: Msg) -> Vec<u8> {
    Msg::default().num(1, kind).msg(2, m).0
}

fn unwrap_ukey(m: &[u8], kind: u64) -> Option<Fields<'_>> {
    let f = Fields::parse(m)?;
    (f.num(1)? == kind).then(|| f.msg(2))?
}

fn point_out(p: &Point) -> Msg {
    // Numeri con segno: se il primo bit è acceso serve uno zero davanti.
    let int = |b: &[u8; 32]| if b[0] & 0x80 != 0 { [&[0], &b[..]].concat() } else { b.to_vec() };
    Msg::default().num(1, 1).msg(2, Msg::default().bytes(1, &int(&p.0)).bytes(2, &int(&p.1)))
}

fn point_in(b: &[u8]) -> Option<Point> {
    let p = Fields::parse(b)?.msg(2)?;
    let int = |f: u32| {
        let b = p.bytes(f)?;
        let b = &b[b.iter().position(|x| *x != 0).unwrap_or(b.len())..];
        let mut out = [0; 32];
        out.get_mut(32usize.checked_sub(b.len())?..)?.copy_from_slice(b);
        Some(out)
    };
    Some((int(1)?, int(2)?))
}

fn valid_init(f: &Fields) -> bool {
    f.num(1) == Some(1) && f.bytes(2).is_some_and(|r| r.len() == 32)
}

/// Chi riceve: restituisce il nome dell'altro e il segreto del codice.
fn answer_handshake(w: &mut Wire) -> Res<(String, [u8; 32])> {
    let m = w.plain()?;
    let v1 = Fields::parse(&m).and_then(|f| f.msg(2)).filter(|v| v.num(1) == Some(1));
    let Some(req) = v1.and_then(|v| v.msg(2)) else { return bad("richiesta di collegamento") };
    let name = req.bytes(6).and_then(Info::parse).and_then(|i| i.name);
    let name = name.or(Some(clean(&req.text(2)))).filter(|n| !n.is_empty()).unwrap_or_else(|| "Android".into());

    let m1 = w.plain()?;
    let init = unwrap_ukey(&m1, 2).filter(valid_init).filter(|i| i.bytes(4) == Some(PROTOCOL.as_bytes()));
    let Some(init) = init else { return bad("avvio cifratura") };
    let promise = init.all(3).filter_map(Fields::parse).find(|c| c.num(1) == Some(P256));
    let Some(promise) = promise.and_then(|c| c.bytes(2).map(<[u8]>::to_vec)) else { return bad("cifrario") };
    let pair = Pair::exchange();
    let public = point_out(&pair.public).0;
    let m2 = ukey(3, Msg::default().num(1, 1).bytes(2, &crypto::random::<32>()).num(3, P256).bytes(4, &public));
    w.write(&m2)?;
    let m3 = w.plain()?;
    // La chiave deve essere quella promessa all'inizio: così nessuno può sceglierla dopo.
    if !crypto::same(&crypto::sha512(&m3), &promise) {
        return bad("chiave diversa da quella promessa");
    }
    let peer = unwrap_ukey(&m3, 4).and_then(|f| point_in(f.bytes(1)?));
    let Some(secret) = peer.and_then(|p| pair.agree(&p)) else { return bad("chiave non valida") };
    let auth = w.agree(|w| w.derive(secret, &m1, &m2, true))?;
    Ok((name, auth))
}

/// Chi invia.
fn start_handshake(w: &mut Wire, me: &Me) -> Res<[u8; 32]> {
    let name = Info::parse(&me.info).and_then(|i| i.name).unwrap_or_default();
    let req = Msg::default().bytes(1, me.id.as_bytes()).bytes(2, name.as_bytes()).num(5, 5).bytes(6, &me.info);
    w.offline(1, 2, req)?;
    let pair = Pair::exchange();
    let m3 = ukey(4, Msg::default().msg(1, point_out(&pair.public)));
    let promise = Msg::default().num(1, P256).bytes(2, &crypto::sha512(&m3));
    let init = Msg::default().num(1, 1).bytes(2, &crypto::random::<32>()).msg(3, promise);
    let m1 = ukey(2, init.bytes(4, PROTOCOL.as_bytes()));
    w.write(&m1)?;
    let m2 = w.plain()?;
    let init = unwrap_ukey(&m2, 3).filter(valid_init).filter(|i| i.num(3) == Some(P256));
    let peer = init.and_then(|i| point_in(i.bytes(4)?));
    let Some(secret) = peer.and_then(|p| pair.agree(&p)) else { return bad("chiave non valida") };
    w.write(&m3)?;
    w.agree(|w| w.derive(secret, &m1, &m2, false))
}

// ---- Ricevere ----

#[derive(Clone)]
pub struct Welcome {
    /// Chiede conferma prima di accettare.
    pub ask: bool,
    /// Accetta anche testi e link.
    pub text: bool,
    pub folder: PathBuf,
}

/// Un nome di file sicuro: solo un nome, mai un percorso.
fn safe_name(s: &str) -> String {
    let last = s.rsplit(['/', '\\']).next().unwrap_or_default();
    let ok = |c: char| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c };
    let name: String = last.chars().filter(|c| !matches!(*c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')).map(ok).collect();
    let name = name.trim_end_matches(['.', ' ']).trim_start();
    let (stem, ext) = name.rsplit_once('.').filter(|p| !p.0.is_empty() && p.1.len() <= 16).unwrap_or((name, ""));
    let mut stem: String = stem.chars().take(120).collect();
    let base = stem.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let port = |p: &str| base.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n != "0");
    if stem.is_empty() {
        stem = "file".into();
    } else if matches!(&*base, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || port("COM") || port("LPT") {
        stem.insert(0, '_');
    }
    if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
}

/// Crea un file nuovo senza mai toccarne uno esistente.
fn create(folder: &Path, name: &str) -> Res<(File, PathBuf)> {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    for i in 0..1000 {
        let p = folder.join(if i == 0 { name.to_string() } else { format!("{stem} ({i}){ext}") });
        match File::create_new(&p) {
            Ok(f) => return Ok((f, p)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return Err(End::Disk),
        }
    }
    Err(End::Disk)
}

struct Incoming {
    name: String,
    size: u64,
    got: u64,
    open: Option<(File, PathBuf)>,
    done: bool,
}

impl Drop for Incoming {
    /// Un file arrivato a metà non resta in giro.
    fn drop(&mut self) {
        if let Some((f, p)) = self.open.take()
            && !self.done
        {
            drop(f);
            let _ = std::fs::remove_file(p);
        }
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

fn describe(kinds: &[u64], texts: &[u64]) -> String {
    let all = |k: u64| !kinds.is_empty() && kinds.iter().all(|x| *x == k);
    match kinds.len() {
        0 if texts.contains(&2) => tr(["Un link", "A link"]).into(),
        0 => tr(["Un testo", "Some text"]).into(),
        n if all(1) => plural(n, tr(["foto", "photo"]), tr(["foto", "photos"])),
        n if all(2) => plural(n, "video", tr(["video", "videos"])),
        n => plural(n, "file", tr(["file", "files"])),
    }
}

fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    let folder = windows::core::HSTRING::from(folder);
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&folder, Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Mostra la percentuale solo quando cambia.
struct Meter<'a> {
    total: u64,
    done: u64,
    shown: u8,
    tell: &'a dyn Fn(News),
}

impl Meter<'_> {
    fn add(&mut self, n: u64) {
        self.done += n;
        let p = (self.done as u128 * 100 / self.total.max(1) as u128).min(100) as u8;
        if p != self.shown {
            self.shown = p;
            (self.tell)(News::Progress(p));
        }
    }
}

pub fn receive(s: TcpStream, o: &Welcome, tell: &dyn Fn(News)) -> Res<()> {
    let (reply, replies) = std::sync::mpsc::channel();
    let mut w = Wire::new(s)?;
    let (who, auth) = answer_handshake(&mut w)?;
    w.introduce(&replies, None)?;
    let intro = w.expect(1, 2, STEP, &replies)?;
    let Some(f) = Fields::parse(&intro) else { return bad("elenco dei file") };

    let (mut files, mut texts, mut kinds, mut types) = (HashMap::new(), HashMap::new(), vec![], vec![]);
    for m in f.all(1).filter_map(Fields::parse) {
        let (Some(id), Some(size)) = (m.num(3), m.num(4).filter(|s| *s < 1 << 50)) else { return bad("file") };
        kinds.push(m.num(2).unwrap_or(0));
        files.insert(id, Incoming { name: safe_name(&m.text(1)), size, got: 0, open: None, done: false });
    }
    for m in f.all(2).filter_map(Fields::parse).filter(|_| o.text) {
        if let Some(id) = m.num(4) {
            types.push(m.num(3).unwrap_or(0));
            texts.insert(id, String::new());
        }
    }
    let answer = |w: &mut Wire, status: u64| w.talk(2, 3, Msg::default().num(1, status));
    if files.is_empty() && texts.is_empty() || files.len() > 5000 {
        answer(&mut w, 4)?;
        w.goodbye(Duration::from_secs(1));
        return Err(End::Unsupported);
    }
    let total: u64 = files.values().map(|f| f.size).sum();
    let _ = std::fs::create_dir_all(&o.folder);
    if free_space(&o.folder).is_some_and(|free| total > free) {
        answer(&mut w, 3)?;
        w.goodbye(Duration::from_secs(1));
        return Err(End::NoSpace);
    }

    let code = pin(&auth);
    if o.ask {
        tell(News::Ask { who, what: describe(&kinds, &types), code, reply });
        let end = Instant::now() + ANSWER;
        loop {
            match replies.try_recv() {
                Ok(Reply::Accept) => break,
                Ok(_) => {
                    answer(&mut w, 2)?;
                    w.goodbye(Duration::from_secs(1));
                    return Err(End::Refused);
                }
                Err(_) => {}
            }
            if Instant::now() > end {
                answer(&mut w, 5)?;
                w.goodbye(Duration::from_secs(1));
                return Err(End::TimedOut);
            }
            match w.next(true)? {
                Some(In::Cancelled) => return Err(End::Cancelled),
                Some(In::Bytes(_, b)) if negotiation(&b).is_some_and(|n| n.0 == 6) => return Err(End::Cancelled),
                _ => {}
            }
        }
    } else {
        tell(News::Waiting { code, reply });
    }
    answer(&mut w, 1)?;

    let mut meter = Meter { total, done: 0, shown: 101, tell };
    meter.add(0);
    let mut left = files.len() + texts.len();
    w.heard = Instant::now();
    while left > 0 {
        if replies.try_recv() == Ok(Reply::Cancel) {
            w.cancel();
            return Err(End::Cancelled);
        }
        match w.next(true)? {
            Some(In::Cancelled) => return Err(End::Cancelled),
            Some(In::Bytes(id, b)) => {
                if let Some(t) = texts.get_mut(&id) {
                    *t = String::from_utf8_lossy(&b).into_owned();
                    left -= 1;
                } else if negotiation(&b).is_some_and(|n| n.0 == 6) {
                    return Err(End::Cancelled);
                }
            }
            Some(In::File(id, offset, body, last)) => {
                let Some(f) = files.get_mut(&id).filter(|f| !f.done) else { continue };
                if offset != f.got || f.got + body.len() as u64 > f.size {
                    return bad("pezzo di file fuori posto");
                }
                if f.open.is_none() {
                    f.open = Some(create(&o.folder, &f.name)?);
                }
                if let Some((file, _)) = &mut f.open {
                    file.write_all(&body).map_err(|_| End::Disk)?;
                }
                f.got += body.len() as u64;
                meter.add(body.len() as u64);
                if last {
                    if f.got != f.size {
                        return bad("file incompleto");
                    }
                    f.done = true;
                    left -= 1;
                }
            }
            None if w.heard.elapsed() > STEP * 2 => return Err(End::Lost),
            None => {}
        }
    }
    let files = files.values_mut().filter_map(|f| f.open.take()).map(|(_, p)| p).collect();
    tell(News::Received { files, texts: texts.into_values().collect() });
    w.goodbye(Duration::from_secs(2));
    Ok(())
}

// ---- Inviare ----

fn mime(i: &Item) -> (u64, &'static str) {
    let ext = i.path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let kind = match (i.kind, &*ext) {
        (_, "apk") => 3,
        (Kind::Image, _) => 1,
        (Kind::Video, _) => 2,
        (Kind::Audio, _) => 4,
        (_, "pdf" | "txt" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "md" | "csv") => 5,
        _ => 0,
    };
    let mime = match &*ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "apk" => "application/vnd.android.package-archive",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    };
    (kind, mime)
}

pub fn send(s: TcpStream, me: &Me, items: &[Item], qr: Option<&Qr>, tell: &dyn Fn(News)) -> Res<()> {
    let (reply, replies) = std::sync::mpsc::channel();
    // Si aprono tutti prima di chiedere: un file sparito si scopre subito, non a metà.
    let mut open = Vec::new();
    for i in items {
        let f = File::open(&i.path).map_err(|_| End::Disk)?;
        let size = f.metadata().map_err(|_| End::Disk)?.len();
        open.push((number(), f, size, i));
    }
    let mut w = Wire::new(s)?;
    let auth = start_handshake(&mut w, me)?;
    tell(News::Waiting { code: pin(&auth), reply });
    w.introduce(&replies, qr.and_then(|q| q.pair.sign(&auth)))?;
    let mut intro = Msg::default();
    for (id, _, size, i) in &open {
        let (kind, mime) = mime(i);
        let m = Msg::default().bytes(1, i.name.as_bytes()).num(2, kind).num(3, *id).num(4, *size);
        intro = intro.msg(1, m.bytes(5, mime.as_bytes()).num(6, number()));
    }
    w.talk(1, 2, intro)?;
    let r = w.expect(2, 3, ANSWER * 3 / 2, &replies)?;
    let answer = Fields::parse(&r).and_then(|r| r.num(1));
    note(|| format!("risposta {answer:?}, {} file", open.len()));
    match answer {
        Some(1) => {}
        Some(3) => return Err(End::NoSpace),
        Some(4) => return Err(End::Unsupported),
        Some(5) => return Err(End::TimedOut),
        _ => return Err(End::Refused),
    }

    let mut meter = Meter { total: open.iter().map(|o| o.2).sum(), done: 0, shown: 101, tell };
    meter.add(0);
    let mut chunk = vec![0; CHUNK];
    for (id, f, size, _) in &mut open {
        let mut at = 0;
        while at < *size {
            let n = ((*size - at) as usize).min(CHUNK);
            // Se nel frattempo il file si è accorciato, meglio fermarsi che mandarlo rovinato.
            f.read_exact(&mut chunk[..n]).map_err(|_| End::Disk)?;
            w.payload(*id, 2, *size, at, &chunk[..n], false)?;
            at += n as u64;
            meter.add(n as u64);
            if replies.try_recv() == Ok(Reply::Cancel) {
                w.cancel();
                return Err(End::Cancelled);
            }
            while let Some(m) = w.next(false)? {
                match m {
                    In::Cancelled => return Err(End::Cancelled),
                    In::Bytes(_, b) if negotiation(&b).is_some_and(|n| n.0 == 6) => return Err(End::Cancelled),
                    _ => {}
                }
            }
        }
        w.payload(*id, 2, *size, *size, &[], true)?;
    }
    note(|| format!("tutto spedito: {} byte", meter.done));
    // Chiude il telefono, quando ha finito di salvare: se lo facessimo noi lo interromperemmo.
    let (end, soon) = (Instant::now() + Duration::from_secs(30), Instant::now() + Duration::from_secs(4));
    let mut told = false;
    while Instant::now() < end {
        match w.next(true) {
            Ok(Some(In::Cancelled)) => return Err(End::Cancelled),
            Ok(Some(In::Bytes(_, b))) if negotiation(&b).is_some_and(|n| n.0 == 6) => return Err(End::Cancelled),
            Ok(_) => {}
            Err(End::Lost) => break,
            Err(e) => return Err(e),
        }
        if !told && Instant::now() > soon {
            told = true;
            tell(News::Sent(items.len()));
        }
    }
    note(|| "fine".into());
    w.goodbye(Duration::from_secs(1));
    if !told {
        tell(News::Sent(items.len()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("notch-prova-{:x}", number()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        fn item(&self, name: &str, data: &[u8]) -> Item {
            std::fs::write(self.0.join(name), data).unwrap();
            Item::new(self.0.join(name)).unwrap()
        }

        fn count(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sockets() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (a, l.accept().unwrap().0)
    }

    /// Uno scambio completo; `say` è la risposta di chi riceve.
    fn exchange(items: Vec<Item>, folder: PathBuf, say: Reply, stop_at: u8) -> (Res<()>, Res<()>, Vec<PathBuf>, [String; 2], String) {
        let (a, b) = sockets();
        let (tx, rx) = channel();
        let t = std::thread::spawn(move || {
            let (code, held) = (std::cell::RefCell::new(String::new()), std::cell::RefCell::new(None));
            let r = send(a, &Me::new("PC di prova"), &items, Some(&Qr::new()), &|n| match n {
                News::Waiting { code: c, reply } => {
                    *code.borrow_mut() = c;
                    *held.borrow_mut() = Some(reply);
                }
                News::Progress(p) if p >= stop_at => _ = held.borrow().as_ref().map(|r| r.send(Reply::Cancel)),
                _ => {}
            });
            tx.send(code.into_inner()).unwrap();
            r
        });
        let (got, seen) = (std::cell::RefCell::new(vec![]), std::cell::RefCell::new(Default::default()));
        let r = receive(b, &Welcome { ask: true, text: true, folder }, &|n| match n {
            News::Ask { who, what, code, reply } => {
                *seen.borrow_mut() = (format!("{what} da {who}"), code);
                reply.send(say).unwrap();
            }
            News::Received { files, .. } => *got.borrow_mut() = files,
            _ => {}
        });
        let (title, code): (String, String) = seen.into_inner();
        (t.join().unwrap(), r, got.into_inner(), [rx.recv().unwrap(), code], title)
    }

    #[test]
    fn scambio_completo() {
        let (from, to) = (Temp::new(), Temp::new());
        let big: Vec<u8> = (0..3_000_001u32).map(|i| (i * 7 >> 3) as u8).collect();
        let items = vec![from.item("grande.bin", &big), from.item("vuoto.txt", b""), from.item("perché.txt", b"ciao")];
        to.item("perché.txt", b"da non toccare");
        let (s, r, files, codes, title) = exchange(items, to.0.clone(), Reply::Accept, 255);
        assert_eq!((s, r), (Ok(()), Ok(())));
        assert_eq!(codes[0], codes[1], "stesso codice sui due schermi");
        assert!(codes[0].len() == 4 && title == "3 file da PC di prova", "{title}");
        assert_eq!(files.len(), 3);
        assert_eq!(std::fs::read(to.0.join("grande.bin")).unwrap(), big);
        assert_eq!(std::fs::read(to.0.join("vuoto.txt")).unwrap(), b"");
        assert_eq!(std::fs::read(to.0.join("perché.txt")).unwrap(), b"da non toccare");
        assert_eq!(std::fs::read(to.0.join("perché (1).txt")).unwrap(), b"ciao");
    }

    #[test]
    fn rifiutare_non_lascia_tracce() {
        let (from, to) = (Temp::new(), Temp::new());
        let (s, r, ..) = exchange(vec![from.item("a.jpg", b"x")], to.0.clone(), Reply::Refuse, 255);
        assert_eq!((s, r), (Err(End::Refused), Err(End::Refused)));
        assert_eq!(to.count(), 0);
    }

    #[test]
    fn annullare_a_meta_cancella_il_file_incompleto() {
        let (from, to) = (Temp::new(), Temp::new());
        let (s, r, ..) = exchange(vec![from.item("a.mp4", &vec![1; 20_000_000])], to.0.clone(), Reply::Accept, 20);
        assert_eq!(s, Err(End::Cancelled));
        assert!(matches!(r, Err(End::Cancelled | End::Lost)), "{r:?}");
        assert_eq!(to.count(), 0);
    }

    /// Due estremi con le chiavi già pronte.
    fn paired() -> (Wire, Wire) {
        let (a, b) = sockets();
        let (mut a, mut b) = (Wire::new(a).unwrap(), Wire::new(b).unwrap());
        assert_eq!(a.derive([5; 32], b"uno", b"due", false), b.derive([5; 32], b"uno", b"due", true));
        (a, b)
    }

    #[test]
    fn messaggi_ripetuti_o_alterati_vengono_respinti() {
        let (mut a, mut b) = paired();
        a.talk(1, 2, Msg::default().num(1, 1)).unwrap();
        let first = b.frame(true).unwrap().unwrap();
        assert!(b.unseal(&first).is_some());
        assert!(b.unseal(&first).is_none(), "ripetuto");
        let (mut a, mut b) = paired();
        a.talk(1, 2, Msg::default().num(1, 1)).unwrap();
        let mut first = b.frame(true).unwrap().unwrap();
        *first.last_mut().unwrap() ^= 1;
        assert!(b.unseal(&first).is_none(), "alterato");
    }

    /// Come fa Android quando condivide un link.
    fn send_link(s: TcpStream, url: &str) -> Res<()> {
        let (_keep, replies) = channel();
        let mut w = Wire::new(s)?;
        start_handshake(&mut w, &Me::new("Telefono di prova"))?;
        w.introduce(&replies, None)?;
        let text = Msg::default().bytes(2, url.as_bytes()).num(3, 2).num(4, 77).num(5, url.len() as u64);
        w.talk(1, 2, Msg::default().msg(2, text))?;
        let r = w.expect(2, 3, ANSWER, &replies)?;
        if Fields::parse(&r).and_then(|r| r.num(1)) != Some(1) {
            return Err(End::Refused);
        }
        w.payload(77, 1, url.len() as u64, 0, url.as_bytes(), true)?;
        w.goodbye(Duration::from_secs(3));
        Ok(())
    }

    #[test]
    fn ricevere_un_link() {
        let url = "https://youtu.be/jNQXAC9IVRw";
        let (a, b) = sockets();
        let t = std::thread::spawn(move || send_link(a, url));
        let got = std::cell::RefCell::new(vec![]);
        let o = Welcome { ask: false, text: true, folder: std::env::temp_dir() };
        let r = receive(b, &o, &|n| {
            if let News::Received { texts, .. } = n {
                *got.borrow_mut() = texts;
            }
        });
        assert_eq!((t.join().unwrap(), r), (Ok(()), Ok(())));
        assert_eq!(got.into_inner(), [url]);
        // Con gli appunti spenti non c'è dove metterlo.
        let (a, b) = sockets();
        let t = std::thread::spawn(move || send_link(a, url));
        let r = receive(b, &Welcome { text: false, ..o }, &|_| panic!("nessun avviso"));
        assert_eq!((t.join().unwrap(), r), (Err(End::Refused), Err(End::Unsupported)));
    }

    /// Finto telefono per le prove dal vivo: NOTCH_PORTA e NOTCH_INVIO (un file o un link).
    #[test]
    #[ignore]
    fn telefono_finto() {
        let port: u16 = std::env::var("NOTCH_PORTA").unwrap().parse().unwrap();
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let what = std::env::var("NOTCH_INVIO").unwrap();
        let start = Instant::now();
        let r = if what.starts_with("http") {
            send_link(s, &what)
        } else {
            let item = Item::new(what.into()).unwrap();
            send(s, &Me::new(&std::env::var("NOTCH_NOME").unwrap_or("Telefono di prova".into())), &[item], None, &|n| {
                if let News::Waiting { code, .. } = n {
                    println!("codice {code}");
                }
            })
        };
        println!("esito {r:?} in {:.1} s", start.elapsed().as_secs_f32());
    }

    #[test]
    fn chi_parla_a_caso_viene_chiuso() {
        for junk in [&b"GET / HTTP/1.1\r\n\r\n"[..], &[0, 0, 0, 3, 1, 2, 3], &[0, 0, 0, 0]] {
            let (mut a, b) = sockets();
            a.write_all(junk).unwrap();
            a.shutdown(Shutdown::Write).unwrap();
            let o = Welcome { ask: true, text: true, folder: "non-usata".into() };
            assert!(receive(b, &o, &|_| panic!("nessun avviso")).is_err());
        }
    }

    #[test]
    fn nomi_sicuri() {
        for (a, b) in [
            ("../../Windows/system.ini", "system.ini"),
            ("C:\\Utenti\\foto.jpg", "foto.jpg"),
            ("a:b?.txt", "a_b_.txt"),
            ("nul.txt", "_nul.txt"),
            ("COM1", "_COM1"),
            ("", "file"),
            ("..", "file"),
            ("nota. . ", "nota"),
            ("finto\u{202E}gpj.exe", "fintogpj.exe"),
        ] {
            assert_eq!(safe_name(a), b, "{a}");
        }
        assert!(safe_name(&"x".repeat(900)).len() <= 120);
    }

    #[test]
    fn presentarsi() {
        let me = Me::new("Portatile di prova");
        assert_eq!(Info::parse(&me.info).unwrap().name.as_deref(), Some("Portatile di prova"));
        assert_eq!(crate::proto::unbase64(&me.instance()).unwrap().len(), 10);
        assert!(Info::parse(&[0; 5]).is_none());
        let mut tagged = me.info.clone();
        let q = Qr::new();
        tagged.extend([2, 1, 1, 1, 16]);
        tagged.extend(q.token);
        assert_eq!(q.matches(&Info::parse(&tagged).unwrap()).as_deref(), Some("Portatile di prova"));
        assert!(Qr::new().matches(&Info::parse(&tagged).unwrap()).is_none(), "un altro codice");
        assert!(q.url.len() == 84);
    }

    #[test]
    fn descrizioni() {
        assert_eq!(describe(&[1, 1, 1], &[]), "3 foto");
        assert_eq!(describe(&[2], &[]), "1 video");
        assert_eq!(describe(&[1, 0], &[]), "2 file");
        assert_eq!(describe(&[], &[2]), "Un link");
    }
}
