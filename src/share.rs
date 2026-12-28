//! Lo scambio con il telefono visto dal notch: porta in ascolto e trasferimenti in corso.

use crate::files::Item;
use crate::quick::{self, End, Me, News, Qr, Reply, Welcome};
use crate::radar::Announce;
use crate::{Event, Ui};
use std::cell::Cell;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// Un solo scambio alla volta, in qualsiasi direzione.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Collegamenti aperti, compresi quelli che non hanno ancora detto cosa vogliono.
static OPEN: AtomicUsize = AtomicUsize::new(0);

pub fn downloads() -> PathBuf {
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) else { return ".".into() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s.into()
    }
}

/// Esegue uno scambio e ne racconta l'andamento al notch.
fn run(ui: &Ui, mine: bool, f: impl FnOnce(&dyn Fn(News)) -> Result<(), End>) {
    let mine = Cell::new(mine);
    let r = f(&|n| {
        if !mine.get() {
            // Chi non ha superato la stretta di mano resta invisibile.
            let (reply, no) = match &n {
                News::Ask { reply, .. } => (reply, Reply::Refuse),
                News::Waiting { reply, .. } => (reply, Reply::Cancel),
                _ => return,
            };
            if BUSY.swap(true, Ordering::AcqRel) {
                let _ = reply.send(no);
                return;
            }
            mine.set(true);
        }
        ui.send(Event::Share(n));
    });
    // Solo l'ultimo scambio, senza nomi né contenuti: serve a capire cosa non va.
    crate::settings::store("ultimo-scambio.txt", &format!("{}\nesito: {r:?}\n", quick::diary()));
    if mine.get() {
        if let Err(e) = r {
            ui.send(Event::Share(News::Ended(e)));
        }
        BUSY.store(false, Ordering::Release);
    }
}

/// Il PC in attesa di file. Chiude tutto quando viene eliminato.
pub struct Receiver {
    port: u16,
    stop: Arc<AtomicBool>,
    pub welcome: Arc<Mutex<Welcome>>,
    _announce: Option<Announce>,
}

impl Receiver {
    /// Con `local` ascolta solo questo PC: serve alle prove.
    pub fn start(ui: Ui, me: &Me, welcome: Welcome, local: bool) -> Option<Self> {
        let ip = if local { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        let listener = TcpListener::bind((ip, 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let (stop, welcome) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(welcome)));
        let (stopped, options) = (stop.clone(), welcome.clone());
        std::thread::spawn(move || {
            for s in listener.incoming() {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let Ok(s) = s else {
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                };
                if OPEN.fetch_add(1, Ordering::AcqRel) >= 4 {
                    OPEN.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let (ui, o) = (ui.clone(), options.lock().ok().map(|o| o.clone()));
                std::thread::spawn(move || {
                    if let Some(o) = o {
                        run(&ui, false, |tell| quick::receive(s, &o, tell));
                    }
                    OPEN.fetch_sub(1, Ordering::AcqRel);
                });
            }
        });
        if local {
            println!("porta {port}");
        }
        let announce = if local { None } else { Announce::new(me, port) };
        Some(Self { port, stop, welcome, _announce: announce })
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Un colpetto alla porta sveglia il thread, che così finisce.
        let _ = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_millis(200));
    }
}

/// Manda i file a un dispositivo. `false` se c'è già uno scambio in corso.
pub fn send(ui: Ui, me: Me, to: SocketAddr, items: Vec<Item>, qr: Option<Qr>) -> bool {
    if BUSY.swap(true, Ordering::AcqRel) {
        return false;
    }
    std::thread::spawn(move || {
        run(&ui, true, |tell| {
            let s = TcpStream::connect_timeout(&to, Duration::from_secs(6))?;
            quick::send(s, &me, &items, qr.as_ref(), tell)
        });
    });
    true
}
