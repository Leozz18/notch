//! Farsi trovare in rete e trovare i telefoni.
//!
//! Annunci e ricerche li fa il servizio DNS di Windows: qui non resta nulla di acceso.

use crate::crypto;
use crate::proto::unbase64;
use crate::quick::{Info, Me};
use std::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Mutex;
use windows::Devices::Bluetooth::Advertisement::*;
use windows::Storage::Streams::DataWriter;
use windows::Win32::NetworkManagement::Dns::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, Result, w};

const TYPE: PCWSTR = w!("_FC9F5ED42C8A._tcp.local");
const PENDING: i32 = 9506;

// ---- Farsi trovare ----

/// L'annuncio vale finché questo oggetto esiste.
pub struct Announce(Box<DNS_SERVICE_REGISTER_REQUEST>);

// La richiesta è toccata solo da chi possiede l'oggetto e dal servizio di Windows.
unsafe impl Send for Announce {}

unsafe extern "system" fn registered(_: u32, _: *const c_void, instance: *const DNS_SERVICE_INSTANCE) {
    if !instance.is_null() {
        unsafe { DnsServiceFreeInstance(instance) };
    }
}

impl Announce {
    pub fn new(me: &Me, port: u16) -> Option<Self> {
        let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "notch".into());
        let name = HSTRING::from(format!("{}._FC9F5ED42C8A._tcp.local", me.instance()));
        let value = HSTRING::from(crate::proto::base64(&me.info));
        let (keys, values) = ([w!("n")], [PCWSTR(value.as_ptr())]);
        unsafe {
            let host = HSTRING::from(format!("{host}.local"));
            let i = DnsServiceConstructInstance(&name, &host, None, None, port, 0, 0, 1, keys.as_ptr(), values.as_ptr());
            if i.is_null() {
                return None;
            }
            let r = Box::new(DNS_SERVICE_REGISTER_REQUEST {
                Version: DNS_QUERY_REQUEST_VERSION1.0,
                pServiceInstance: i,
                pRegisterCompletionCallback: Some(registered),
                ..Default::default()
            });
            if DnsServiceRegister(&*r, None) as i32 != PENDING {
                DnsServiceFreeInstance(i);
                return None;
            }
            Some(Self(r))
        }
    }
}

impl Drop for Announce {
    fn drop(&mut self) {
        // Windows legge la richiesta anche dopo il ritorno: questi pochi byte non si liberano.
        let r = Box::leak(Box::new(std::mem::take(&mut *self.0)));
        unsafe { DnsServiceDeRegister(r, None) };
    }
}

// ---- Trovare ----

#[derive(Clone, Debug)]
pub struct Seen {
    pub id: String,
    pub at: SocketAddr,
    pub info: Info,
}

type Tell = Box<dyn Fn(Seen) + Send>;

/// Chi sta cercando ora. Le risposte arrivano da thread di Windows, anche dopo la fine.
static LOOKING: Mutex<Option<(Tell, usize)>> = Mutex::new(None);

unsafe extern "system" fn found(_: u32, _: *const c_void, records: *const DNS_RECORDW) {
    let mut r = records;
    unsafe {
        while !r.is_null() {
            if (*r).wType == DNS_TYPE_PTR.0 {
                resolve((*r).Data.PTR.pNameHost);
            }
            r = (*r).pNext;
        }
        if !records.is_null() {
            DnsFree(Some(records.cast()), DnsFreeRecordList);
        }
    }
}

unsafe fn resolve(name: PWSTR) {
    unsafe {
        let Ok(name) = name.to_string() else { return };
        {
            let Ok(mut l) = LOOKING.lock() else { return };
            let Some((_, known)) = l.as_mut() else { return };
            // Il limite ferma chi inonda la rete di annunci.
            if *known >= 256 {
                return;
            }
            *known += 1;
        }
        // Resta in memoria: Windows può leggerlo fino alla risposta.
        let name: &'static mut [u16] = name.encode_utf16().chain([0]).collect::<Vec<_>>().leak();
        let r = DNS_SERVICE_RESOLVE_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1.0,
            QueryName: PWSTR(name.as_mut_ptr()),
            pResolveCompletionCallback: Some(resolved),
            ..Default::default()
        };
        let cancel = Box::leak(Box::new(DNS_SERVICE_CANCEL::default()));
        DnsServiceResolve(&r, cancel);
    }
}

unsafe extern "system" fn resolved(status: u32, _: *const c_void, i: *const DNS_SERVICE_INSTANCE) {
    if i.is_null() {
        return;
    }
    let seen = unsafe { (status == 0).then(|| read(&*i)).flatten() };
    unsafe { DnsServiceFreeInstance(i) };
    if let (Some(s), Ok(l)) = (seen, LOOKING.lock())
        && let Some((tell, _)) = l.as_ref()
    {
        tell(s);
    }
}

unsafe fn read(i: &DNS_SERVICE_INSTANCE) -> Option<Seen> {
    unsafe {
        let id = i.pszInstanceName.to_string().ok()?.split('.').next()?.to_string();
        let ip = Ipv4Addr::from(i.ip4Address.as_ref()?.to_ne_bytes());
        let n = (0..i.dwPropertyCount as usize)
            .find(|k| (*i.keys.add(*k)).to_string().is_ok_and(|k| k == "n"))
            .map(|k| *i.values.add(k))
            .filter(|v| !v.is_null())?;
        let info = Info::parse(&unbase64(&n.to_string().ok()?)?)?;
        Some(Seen { id, at: SocketAddrV4::new(ip, i.wPort).into(), info })
    }
}

/// Una ricerca in corso: finisce quando l'oggetto viene eliminato.
pub struct Look {
    cancel: Box<DNS_SERVICE_CANCEL>,
    beacon: Option<BluetoothLEAdvertisementPublisher>,
}

/// Il segnale Bluetooth che dice ai telefoni vicini di farsi vedere in rete.
fn beacon() -> Result<BluetoothLEAdvertisementPublisher> {
    let w = DataWriter::new()?;
    w.WriteBytes(&[0x2C, 0xFE, 0xFC, 0x12, 0x8E, 0x01, 0x42, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
    w.WriteBytes(&crypto::random::<10>())?;
    let p = BluetoothLEAdvertisementPublisher::new()?;
    let section = BluetoothLEAdvertisementDataSection::Create(0x16, &w.DetachBuffer()?)?;
    p.Advertisement()?.DataSections()?.Append(&section)?;
    p.Start()?;
    Ok(p)
}

impl Look {
    pub fn new(tell: impl Fn(Seen) + Send + 'static) -> Option<Self> {
        *LOOKING.lock().ok()? = Some((Box::new(tell), 0));
        let mut cancel = Box::new(DNS_SERVICE_CANCEL::default());
        let r = DNS_SERVICE_BROWSE_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1.0,
            InterfaceIndex: 0,
            QueryName: TYPE,
            Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 { pBrowseCallback: Some(found) },
            pQueryContext: std::ptr::null_mut(),
        };
        let ok = unsafe { DnsServiceBrowse(&r, &mut *cancel) } == PENDING;
        // Senza Bluetooth si va avanti: resta il codice da inquadrare.
        ok.then(|| Self { cancel, beacon: beacon().ok() })
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        if let Ok(mut l) = LOOKING.lock() {
            *l = None;
        }
        unsafe { DnsServiceBrowseCancel(&*self.cancel) };
        if let Some(b) = self.beacon.take() {
            let _ = b.Stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// Usa la rete vera: si avvia a mano con `cargo test in_rete -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn in_rete() {
        let me = Me::new("Prova notch");
        let a = Announce::new(&me, 40123).expect("annuncio");
        std::thread::sleep(Duration::from_millis(1500));
        let (tx, rx) = channel();
        let look = Look::new(move |s| _ = tx.send(s)).expect("ricerca");
        println!("Bluetooth: {:?}", beacon().map(|b| std::thread::sleep(Duration::from_millis(800)) == () && b.Status().is_ok()));
        println!("stato segnale: {:?}", look.beacon.as_ref().map(|b| b.Status()));
        let mut mine = None;
        while let Ok(s) = rx.recv_timeout(Duration::from_secs(4)) {
            println!("trovato {s:?}");
            if s.id == me.instance() {
                mine = Some(s);
                break;
            }
        }
        drop((look, a));
        std::thread::sleep(Duration::from_millis(500));
        let s = mine.expect("deve trovare se stesso");
        assert_eq!(s.at.port(), 40123);
        assert_eq!(s.info.name.as_deref(), Some("Prova notch"));
    }
}
