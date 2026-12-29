//! In-memory mono PCM for the optional local recognizer. Never release a truncated sentence.
use std::collections::VecDeque;

pub const RATE: usize = 16_000;
const PRE_ROLL: usize = RATE * 3 / 10;
const MIN_SPOKEN: usize = RATE / 6;
const END_PAUSE: usize = RATE;
const MAX_SAMPLES: usize = RATE * 28;

#[derive(Default)]
pub struct Utterance {
    pre: VecDeque<i16>,
    samples: Vec<i16>,
    voiced: usize,
    quiet: usize,
    overflow: bool,
    playback: bool,
    recent_playback: usize,
}

pub struct Phrase {
    pub pcm: Vec<i16>,
    /// Includes any clip overlapping playback, even if the synthesizer has since stopped.
    pub playback: bool,
}

pub fn rms(frame: &[i16]) -> f32 {
    if frame.is_empty() { return 0.0; }
    (frame.iter().map(|&s| f32::from(s).powi(2)).sum::<f32>() / frame.len() as f32).sqrt()
}

impl Utterance {
    pub fn push(&mut self, frame: &[i16], playing: bool) -> Result<Option<Phrase>, &'static str> {
        if frame.is_empty() { return Ok(None); }
        if frame.len() > RATE { return Err("Bloco de áudio inválido. Descartei a fala incompleta."); }
        // Two thresholds to keep quiet endings without waking on background hiss.
        let active = rms(frame) >= if self.voiced == 0 { 380.0 } else { 230.0 };
        if playing { self.recent_playback = PRE_ROLL; }
        if !active && self.voiced == 0 && !self.overflow {
            self.pre.extend(frame.iter().copied());
            self.pre.drain(..self.pre.len().saturating_sub(PRE_ROLL));
            if !playing { self.recent_playback = self.recent_playback.saturating_sub(frame.len()); }
            return Ok(None);
        }
        self.playback |= playing || self.recent_playback > 0;
        self.quiet = if active { 0 } else { self.quiet.saturating_add(frame.len()) };
        if self.samples.len() + frame.len() + self.pre.len() > MAX_SAMPLES {
            self.samples.clear();
            self.overflow = true;
        }
        if !self.overflow {
            if active { self.voiced += frame.len(); }
            self.samples.extend(self.pre.drain(..));
            self.samples.extend_from_slice(frame);
        }
        if self.quiet >= END_PAUSE { self.finish() } else { Ok(None) }
    }

    pub fn finish(&mut self) -> Result<Option<Phrase>, &'static str> {
        let old = std::mem::take(self);
        if old.overflow { return Err("A fala ultrapassou 28 segundos. Descartei toda a frase. Divida o pedido em partes."); }
        if old.voiced < MIN_SPOKEN { return Ok(None); }
        Ok(Some(Phrase { pcm: old.samples, playback: old.playback }))
    }
}

/// Standard PCM header and little-endian data, sent to the helper's stdin only.
pub fn wave(pcm: &[i16]) -> Option<Vec<u8>> {
    if pcm.is_empty() || pcm.len() > MAX_SAMPLES { return None; }
    let size = (pcm.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + size as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(size + 36).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(RATE as u32).to_le_bytes());
    b.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&size.to_le_bytes());
    for s in pcm { b.extend_from_slice(&s.to_le_bytes()); }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_and_transients_are_not_commands() {
        let mut stream = Utterance::default();
        for _ in 0..500 { assert!(stream.push(&[12; 800], false).unwrap().is_none()); }
        assert!(stream.pre.len() <= PRE_ROLL);
        stream.push(&[2700; 800], false).unwrap();
        assert!(stream.finish().unwrap().is_none());
    }

    #[test]
    fn retain_activation_and_interior_pause_and_detect_one_boundary() {
        let mut stream = Utterance::default();
        stream.push(&[31; 800], false).unwrap();
        for _ in 0..6 { stream.push(&[700; 800], false).unwrap(); }
        for _ in 0..14 { assert!(stream.push(&[0; 800], false).unwrap().is_none()); }
        stream.push(&[380; 800], false).unwrap();
        let p = stream.push(&[0; RATE], false).unwrap().unwrap();
        assert_eq!(p.pcm[0], 31);
        assert!(!p.playback);
        assert!(stream.finish().unwrap().is_none());
    }

    #[test]
    fn echo_tag_survives_until_the_final_result() {
        let mut stream = Utterance::default();
        stream.push(&[0; 800], true).unwrap();
        stream.push(&[640; 3200], false).unwrap();
        assert!(stream.finish().unwrap().unwrap().playback);
    }

    #[test]
    fn overlong_utterance_never_releases_a_partial_command() {
        let mut stream = Utterance::default();
        for _ in 0..30 { assert!(stream.push(&[1000; RATE], false).unwrap().is_none()); }
        assert!(stream.finish().is_err());
        assert!(stream.finish().unwrap().is_none());
    }

    #[test]
    fn audio_stream_is_mono_pcm16_little_endian() {
        let b = wave(&[-2, 1]).unwrap();
        assert_eq!(b.len(), 48);
        assert_eq!(&b[..4], b"RIFF");
        assert_eq!(&b[24..28], &16_000u32.to_le_bytes());
        assert_eq!(&b[40..44], &4u32.to_le_bytes());
        assert_eq!(&b[44..], &[254, 255, 1, 0]);
        assert!(wave(&[]).is_none());
    }
}
