use crate::config::microphone::SAMPLE_RATE;

use super::detector::MAX_BYTES;

pub(crate) fn encode_pcm(pcm: &[u8]) -> Option<Vec<u8>> {
    if pcm.is_empty() || pcm.len() > MAX_BYTES || !pcm.len().is_multiple_of(2) {
        return None;
    }

    const CHANNELS: u16 = 1;
    const BITS_PER_SAMPLE: u16 = 16;
    const BLOCK_ALIGN: u16 = CHANNELS * (BITS_PER_SAMPLE / 8);
    let sample_rate = SAMPLE_RATE as u32;
    let data_size = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data_size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes()); // PCM format chunk length.
    wav.extend(1_u16.to_le_bytes()); // Linear PCM.
    wav.extend(CHANNELS.to_le_bytes());
    wav.extend(sample_rate.to_le_bytes());
    wav.extend((sample_rate * u32::from(BLOCK_ALIGN)).to_le_bytes());
    wav.extend(BLOCK_ALIGN.to_le_bytes());
    wav.extend(BITS_PER_SAMPLE.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data_size.to_le_bytes());
    wav.extend_from_slice(pcm);
    Some(wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_samples_in_a_mono_16_khz_pcm_header() {
        let samples = [0x34, 0x12, 0xfe, 0xff];
        let wav = encode_pcm(&samples).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[4..8], &40_u32.to_le_bytes());
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(&wav[20..24], &[1, 0, 1, 0]);
        assert_eq!(&wav[24..28], &16_000_u32.to_le_bytes());
        assert_eq!(&wav[28..32], &32_000_u32.to_le_bytes());
        assert_eq!(&wav[32..36], &[2, 0, 16, 0]);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(&wav[40..44], &4_u32.to_le_bytes());
        assert_eq!(&wav[44..], &samples);
    }

    #[test]
    fn rejects_empty_partial_or_over_limit_audio() {
        assert!(encode_pcm(&[]).is_none());
        assert!(encode_pcm(&[1]).is_none());
        assert!(encode_pcm(&vec![0; MAX_BYTES + 2]).is_none());
        assert_eq!(
            encode_pcm(&vec![0; MAX_BYTES]).unwrap().len(),
            MAX_BYTES + 44
        );
    }
}
