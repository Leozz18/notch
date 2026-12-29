//! Musica in riproduzione, da qualsiasi programma che la comunichi a Windows.

use crate::{Event, Ui};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::Result;

pub const ART: u32 = 128;

#[derive(Clone, Default)]
pub struct Media {
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub duration: f64,
    pub position: f64,
    pub at: Option<Instant>,
}

impl Media {
    pub fn now(&self) -> f64 {
        let run = if self.playing { self.at.map_or(0.0, |t| t.elapsed().as_secs_f64()) } else { 0.0 };
        (self.position + run).clamp(0.0, self.duration.max(0.0))
    }
}

pub enum Command {
    Toggle,
    Next,
    Previous,
    Seek(f64),
    SessionChanged,
    TrackChanged,
    TimeChanged,
    Stop,
}

/// Un brano finto, per provare l'interfaccia senza musica.
pub fn spawn_demo(ui: Ui) -> Sender<Command> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // Copertina: una luna chiara su sfondo rosso.
        let art = (0..ART * ART).flat_map(|i| {
            let (x, y) = ((i % ART) as f32 - 64.0, (i / ART) as f32 - 64.0);
            let t = (34.0 - x.hypot(y)).clamp(0.0, 1.0) * (1.0 - (34.0 - (x - 14.0).hypot(y + 10.0)).clamp(0.0, 1.0));
            [(33.0, 236.0), (25.0, 240.0), (215.0, 244.0)].map(|(a, b): (f32, f32)| (a + (b - a) * t) as u8).into_iter().chain([255])
        });
        ui.send(Event::Art(Some(art.collect())));
        let mut m = Media {
            active: true,
            title: crate::lang::tr(["Notte a matrice", "Dot matrix night"]).into(),
            artist: crate::lang::tr(["Brano di prova", "Demo track"]).into(),
            playing: true,
            duration: 214.0,
            position: 83.0,
            at: Some(Instant::now()),
        };
        ui.send(Event::Media(m.clone()));
        while let Ok(cmd) = rx.recv() {
            m.position = m.now();
            m.at = Some(Instant::now());
            match cmd {
                Command::Toggle => m.playing = !m.playing,
                Command::Seek(t) => m.position = t,
                Command::Next | Command::Previous => m.position = 0.0,
                Command::Stop => return,
                _ => {}
            }
            ui.send(Event::Media(m.clone()));
        }
    });
    tx
}

pub fn spawn(ui: Ui) -> Sender<Command> {
    let (tx, rx) = channel();
    let inner = tx.clone();
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() {
            let _ = run(ui, rx, inner);
        }
    });
    tx
}

fn run(ui: Ui, rx: Receiver<Command>, tx: Sender<Command>) -> Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let t = tx.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t.send(Command::SessionChanged);
        Ok(())
    }))?;
    let mut session: Option<Session> = None;
    let mut state = Media::default();
    let _ = tx.send(Command::SessionChanged);

    while let Ok(first) = rx.recv() {
        // Windows manda gli avvisi a raffica: ne basta uno per tipo.
        std::thread::sleep(Duration::from_millis(20));
        let (mut new_session, mut track, mut time) = (false, false, false);
        for cmd in std::iter::once(first).chain(rx.try_iter()) {
            match (&cmd, &session) {
                (Command::SessionChanged, _) => new_session = true,
                (Command::TrackChanged, _) => track = true,
                (Command::TimeChanged, _) => time = true,
                (Command::Stop, _) => return Ok(()),
                (_, Some(s)) => {
                    let _ = match cmd {
                        Command::Toggle => s.TryTogglePlayPauseAsync(),
                        Command::Next => s.TrySkipNextAsync(),
                        Command::Previous => s.TrySkipPreviousAsync(),
                        Command::Seek(p) => s.TryChangePlaybackPositionAsync((p * 1e7) as i64),
                        _ => continue,
                    };
                }
                _ => {}
            }
        }
        if new_session {
            session = manager.GetCurrentSession().ok();
            if let Some(s) = &session {
                let _ = subscribe(s, &tx);
            }
            track = true;
        }
        if !(track || time) {
            continue;
        }
        match &session {
            None => {
                state = Media::default();
                ui.send(Event::Art(None));
            }
            Some(s) => {
                let _ = read_time(s, &mut state);
                if track {
                    let _ = read_track(s, &mut state);
                    ui.send(Event::Art(read_art(s).ok()));
                }
            }
        }
        ui.send(Event::Media(state.clone()));
    }
    Ok(())
}

fn subscribe(s: &Session, tx: &Sender<Command>) -> Result<()> {
    let t = tx.clone();
    s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t.send(Command::TrackChanged);
        Ok(())
    }))?;
    let t = tx.clone();
    s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t.send(Command::TimeChanged);
        Ok(())
    }))?;
    let t = tx.clone();
    s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t.send(Command::TimeChanged);
        Ok(())
    }))?;
    Ok(())
}

fn read_time(s: &Session, m: &mut Media) -> Result<()> {
    m.active = true;
    m.playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let t = s.GetTimelineProperties()?;
    m.duration = (t.EndTime()?.Duration - t.StartTime()?.Duration) as f64 / 1e7;
    m.position = t.Position()?.Duration as f64 / 1e7;
    if m.playing {
        // La posizione è quella dell'ultimo aggiornamento del programma.
        let ft = unsafe { GetSystemTimeAsFileTime() };
        let now = (ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64;
        let age = (now - t.LastUpdatedTime()?.UniversalTime) as f64 / 1e7;
        if (0.0..86400.0).contains(&age) {
            m.position += age;
        }
    }
    m.at = Some(Instant::now());
    Ok(())
}

fn read_track(s: &Session, m: &mut Media) -> Result<()> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    m.title = p.Title()?.to_string();
    m.artist = p.Artist()?.to_string();
    Ok(())
}

/// Copertina ritagliata al centro, ART x ART, BGRA premoltiplicato.
fn read_art(s: &Session) -> Result<Vec<u8>> {
    let stream = s.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let k = ART as f32 / w.min(h).max(1) as f32;
        let (sw, sh) = (((w as f32 * k).round() as u32).max(ART), ((h as f32 * k).round() as u32).max(ART));
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let area = WICRect {
            X: (sw - ART) as i32 / 2,
            Y: (sh - ART) as i32 / 2,
            Width: ART as i32,
            Height: ART as i32,
        };
        let mut px = vec![0u8; (ART * ART * 4) as usize];
        conv.CopyPixels(&area, ART * 4, &mut px)?;
        Ok(px)
    }
}
