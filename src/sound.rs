//! Alert sounds and speech. Built-in sounds are synthesised, so there are no asset files.
use std::{cell::RefCell, fs, ptr};
use windows::{
    core::HSTRING,
    Win32::{
        Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_IS_NOT_XML},
        System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED},
    },
};
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

/// (value in the profile, label)
pub const BUILT_IN: [(&str, &str); 3] = [("chime", "Chime"), ("bell", "Bell"), ("alert", "Alert")];

thread_local! {
    static PLAYING: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static VOICE: Option<ISpVoice> = unsafe {
        // Already initialised by someone else is fine too.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok()
    };
}

fn synth(notes: &[(f32, f32)], volume: f32) -> Vec<u8> {
    const RATE: u32 = 22050;
    let mut pcm: Vec<u8> = vec![];
    for (freq, secs) in notes {
        let n = (RATE as f32 * secs) as u32;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let fade = (i as f32 / 100.0).min(1.0) * (1.0 - i as f32 / n as f32);
            let s = (t * freq * std::f32::consts::TAU).sin() * fade * volume.clamp(0.0, 1.0);
            pcm.extend(((s * 32000.0) as i16).to_le_bytes());
        }
    }
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]); // PCM, mono
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(pcm);
    wav
}

/// Scales 16-bit PCM in place. Other formats keep their own volume.
fn set_volume(wav: &mut [u8], volume: f32) {
    let u16_at = |w: &[u8], i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
    let u32_at = |w: &[u8], i: usize| u32::from_le_bytes([w[i], w[i + 1], w[i + 2], w[i + 3]]) as usize;
    let (mut i, mut pcm16) = (12, false);
    while i + 8 <= wav.len() {
        let (body, len) = (i + 8, u32_at(wav, i + 4));
        match &wav[i..i + 4] {
            b"fmt " if body + 16 <= wav.len() => pcm16 = u16_at(wav, body) == 1 && u16_at(wav, body + 14) == 16,
            b"data" if pcm16 => {
                let end = body.saturating_add(len).min(wav.len());
                for s in wav[body..end].chunks_exact_mut(2) {
                    let v = i16::from_le_bytes([s[0], s[1]]) as f32 * volume.clamp(0.0, 1.0);
                    s.copy_from_slice(&(v as i16).to_le_bytes());
                }
                return;
            }
            _ => {}
        }
        i = body.saturating_add(len).saturating_add(len & 1);
    }
}

/// Plays a built-in sound or a .wav file. False if it can't be played.
pub fn play(sound: &str, volume: f32) -> bool {
    let wav = match sound {
        "" | "chime" => synth(&[(880.0, 0.12), (1318.5, 0.16)], volume),
        "bell" => synth(&[(1568.0, 0.5)], volume),
        "alert" => synth(&[(622.0, 0.1), (622.0, 0.1), (622.0, 0.16)], volume),
        path => match fs::read(path) {
            Ok(mut w) if w.len() > 44 && w.starts_with(b"RIFF") => {
                set_volume(&mut w, volume);
                w
            }
            _ => return false,
        },
    };
    PLAYING.with_borrow_mut(|buf| unsafe {
        // Async playback reads this buffer, so stop it before replacing the data.
        PlaySoundW(ptr::null(), ptr::null_mut(), 0);
        *buf = wav;
        PlaySoundW(buf.as_ptr().cast(), ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) != 0
    })
}

/// Says it with the default Windows voice. False if there is none.
pub fn speak(text: &str, volume: f32) -> bool {
    VOICE.with(|v| {
        let Some(v) = v else { return false };
        unsafe {
            let _ = v.SetVolume((volume.clamp(0.0, 1.0) * 100.0) as u16);
            v.Speak(&HSTRING::from(text), (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None).is_ok()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_scales_pcm() {
        let peak = |w: &[u8]| {
            w[44..].chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap()
        };
        let mut w = synth(&[(440.0, 0.1)], 1.0);
        let full = peak(&w);
        set_volume(&mut w, 0.5);
        assert!((peak(&w) as i32 - full as i32 / 2).abs() <= 1);
    }

    #[test]
    fn broken_wav_does_not_panic() {
        let mut w = b"RIFF....WAVEdata\xff\xff\xff\xff".to_vec();
        set_volume(&mut w, 0.5);
        assert!(!play("no such file.wav", 1.0));
    }
}
