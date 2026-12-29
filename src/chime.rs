//! Suono di fine timer, generato qui: nessun file da portarsi dietro.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

const RATE: u32 = 22_050;
/// Una frase dura quanto basta a farsi notare; in tutto quanto l'avviso sullo schermo.
const PHRASE: f32 = 1.2;
const TIMES: usize = 4;
/// Inizio in secondi e altezza in hertz: la, mi, la.
const NOTES: [(f32, f32); 3] = [(0.0, 880.0), (0.15, 1318.5), (0.30, 1760.0)];

static PLAYING: AtomicBool = AtomicBool::new(false);

fn sample(t: f32) -> f32 {
    let note = |(start, hz): (f32, f32)| {
        let t = t - start;
        if t < 0.0 {
            return 0.0;
        }
        let w = std::f32::consts::TAU * hz * t;
        // Attacco morbido e coda che si spegne: niente schiocchi.
        (t / 0.005).min(1.0) * (-t * 7.0).exp() * (w.sin() + 0.18 * (2.0 * w).sin())
    };
    let end = ((PHRASE - t) / 0.02).clamp(0.0, 1.0);
    NOTES.into_iter().map(note).sum::<f32>() * 0.28 * end
}

/// File WAV completo: 16 bit, un canale.
fn wav() -> Vec<u8> {
    let phrase: Vec<u8> = (0..(PHRASE * RATE as f32) as u32)
        .flat_map(|i| ((sample(i as f32 / RATE as f32) * 32767.0) as i16).to_le_bytes())
        .collect();
    let size = (phrase.len() * TIMES) as u32;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
    out.extend([RATE, RATE * 2].into_iter().flat_map(u32::to_le_bytes));
    out.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(phrase.repeat(TIMES));
    out
}

/// Suona senza aspettare. I dati restano in memoria: Windows li legge mentre suona.
pub fn play() -> bool {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    let data = WAV.get_or_init(wav);
    let ok = unsafe { PlaySoundW(PCWSTR(data.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) }.as_bool();
    PLAYING.store(ok, Ordering::Relaxed);
    ok
}

pub fn stop() {
    if PLAYING.swap(false, Ordering::Relaxed) {
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_ASYNC) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suono_ben_formato() {
        let w = wav();
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
        let peak = (0..26_460).map(|i| sample(i as f32 / RATE as f32).abs()).fold(0.0, f32::max);
        assert!((0.2..0.9).contains(&peak), "si sente e non distorce: {peak}");
        assert!(sample(0.0) == 0.0 && sample(PHRASE).abs() < 0.001, "si ripete senza schiocchi");
    }
}
