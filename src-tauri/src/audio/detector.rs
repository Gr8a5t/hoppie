use std::time::Duration;

use crate::config::microphone::{
    CALIBRATION, FRAME_MS, MIN_RMS, NO_SPEECH_TIMEOUT, NOISE_MULTIPLIER, RECORDING_CAP,
    SAMPLE_RATE, SILENCE,
};

const SAMPLES_PER_FRAME: usize = SAMPLE_RATE * FRAME_MS / 1000;
const CALIBRATION_FRAMES: usize = frame_count(CALIBRATION);
pub(super) const FRAME_BYTES: usize = SAMPLES_PER_FRAME * size_of::<i16>();
pub(super) const MAX_BYTES: usize = frame_count(RECORDING_CAP) * FRAME_BYTES;

const fn frame_count(duration: Duration) -> usize {
    duration.as_millis() as usize / FRAME_MS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Silence,
    NoSpeech,
    Cap,
}

#[derive(Default)]
pub(super) struct Detector {
    frames: usize,
    calibration_power: [u64; CALIBRATION_FRAMES],
    speech_threshold: u64,
    last_voiced_frame: Option<usize>,
}

impl Detector {
    pub(super) fn push(&mut self, frame: &[u8; FRAME_BYTES]) -> Option<End> {
        self.frames += 1;
        let power = frame
            .chunks_exact(2)
            .map(|bytes| {
                let sample = i64::from(i16::from_le_bytes([bytes[0], bytes[1]]));
                (sample * sample) as u64
            })
            .sum::<u64>()
            / SAMPLES_PER_FRAME as u64;
        if self.frames <= CALIBRATION_FRAMES {
            self.calibration_power[self.frames - 1] = power;
            if self.frames == CALIBRATION_FRAMES {
                self.calibration_power.sort_unstable();
                let floor = self.calibration_power[CALIBRATION_FRAMES / 2];
                self.speech_threshold = MIN_RMS.pow(2).max(floor * NOISE_MULTIPLIER.pow(2));
            }
        } else if power > self.speech_threshold {
            self.last_voiced_frame = Some(self.frames);
        }

        if self.frames >= frame_count(RECORDING_CAP) {
            return Some(End::Cap);
        }
        match self.last_voiced_frame {
            Some(last) if self.frames - last >= frame_count(SILENCE) => Some(End::Silence),
            None if self.frames >= frame_count(NO_SPEECH_TIMEOUT) => Some(End::NoSpeech),
            _ => None,
        }
    }

    pub(super) fn last_frame_voiced(&self) -> bool {
        self.last_voiced_frame == Some(self.frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: i16) -> [u8; FRAME_BYTES] {
        let mut frame = [0; FRAME_BYTES];
        for (index, sample) in frame.chunks_exact_mut(2).enumerate() {
            let value = if index % 20 < 10 {
                amplitude
            } else {
                -amplitude
            };
            sample.copy_from_slice(&value.to_le_bytes());
        }
        frame
    }

    fn feed(detector: &mut Detector, frame: &[u8; FRAME_BYTES], count: usize) {
        for _ in 0..count {
            assert_eq!(detector.push(frame), None);
        }
    }

    #[test]
    fn silence_waits_the_full_no_speech_timeout() {
        let mut detector = Detector::default();
        let silence = tone(0);
        feed(&mut detector, &silence, frame_count(NO_SPEECH_TIMEOUT) - 1);
        assert!(!detector.last_frame_voiced());
        assert_eq!(detector.push(&silence), Some(End::NoSpeech));
    }

    #[test]
    fn loud_tone_followed_by_a_second_of_silence_ends_listening() {
        let mut detector = Detector::default();
        let silence = tone(0);
        feed(&mut detector, &silence, frame_count(CALIBRATION));
        assert_eq!(detector.push(&tone(2048)), None);
        assert!(detector.last_frame_voiced());
        feed(&mut detector, &silence, frame_count(SILENCE) - 1);
        assert_eq!(detector.push(&silence), Some(End::Silence));
    }

    #[test]
    fn calibration_raises_the_threshold_above_the_background() {
        let mut detector = Detector::default();
        feed(&mut detector, &tone(512), frame_count(CALIBRATION));
        assert_eq!(detector.push(&tone(1024)), None);
        assert!(!detector.last_frame_voiced());
        assert_eq!(detector.push(&tone(2048)), None);
        assert!(detector.last_frame_voiced());
    }

    #[test]
    fn a_startup_spike_does_not_hide_speech_after_calibration() {
        let mut detector = Detector::default();
        feed(&mut detector, &tone(12_000), 1);
        feed(&mut detector, &tone(128), CALIBRATION_FRAMES - 1);
        assert_eq!(detector.push(&tone(800)), None);
        assert!(detector.last_frame_voiced());
    }

    #[test]
    fn minimum_level_ignores_quiet_frames_on_a_zero_floor() {
        let mut detector = Detector::default();
        feed(&mut detector, &tone(0), frame_count(CALIBRATION));
        assert_eq!(detector.push(&tone(MIN_RMS as i16)), None);
        assert!(!detector.last_frame_voiced());
    }

    #[test]
    fn sustained_speech_cannot_exceed_the_recording_cap() {
        let mut detector = Detector::default();
        let loud = tone(2048);
        feed(&mut detector, &tone(0), frame_count(CALIBRATION));
        feed(
            &mut detector,
            &loud,
            frame_count(RECORDING_CAP - CALIBRATION) - 1,
        );
        assert_eq!(detector.push(&loud), Some(End::Cap));
        assert_eq!(MAX_BYTES, 960_000);
    }
}
