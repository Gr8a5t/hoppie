use std::time::Duration;

use crate::config::microphone::SAMPLE_RATE;

use super::detector::MAX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleFormat {
    U8,
    S16Le,
    S24Le,
    S32Le,
    F32Le,
}

impl SampleFormat {
    fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::S16Le => 2,
            Self::S24Le => 3,
            Self::S32Le | Self::F32Le => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AudioFormat {
    pub rate: u32,
    pub channels: u16,
    pub samples: SampleFormat,
}

impl AudioFormat {
    fn block_size(self) -> usize {
        usize::from(self.channels) * self.samples.bytes()
    }

    pub(crate) fn duration(self, pcm_bytes: usize) -> Duration {
        let byte_rate = self.rate as usize * self.block_size();
        Duration::from_secs_f64(pcm_bytes as f64 / byte_rate as f64)
    }
}

pub(crate) struct PcmAudio {
    pub format: AudioFormat,
    pub pcm: Vec<u8>,
}

pub(crate) fn decode_pcm(mut wav: Vec<u8>) -> Option<PcmAudio> {
    if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
        return None;
    }
    let riff_size = u32::from_le_bytes(wav.get(4..8)?.try_into().ok()?);
    // WAVs written to a nonseekable stream can mark their sizes as unknown.
    // The HTTP client has already read and bounded the complete response.
    let streamed = riff_size == u32::MAX;
    let end = if streamed {
        wav.len()
    } else {
        8_usize.checked_add(riff_size as usize)?
    };
    if !(12..=wav.len()).contains(&end) {
        return None;
    }
    let mut offset = 12_usize;
    let mut format = None;
    let mut data = None;
    while offset < end {
        let header = wav.get(offset..offset.checked_add(8)?)?;
        let size = u32::from_le_bytes(header[4..8].try_into().ok()?);
        let start = offset + 8;
        let final_streamed_data = streamed && size == u32::MAX && &header[..4] == b"data";
        let stop = if final_streamed_data {
            end
        } else {
            start.checked_add(size as usize)?
        };
        if stop > end {
            return None;
        }
        match &header[..4] {
            b"fmt " if format.is_none() => format = Some(parse_format(&wav[start..stop])?),
            b"data" if data.is_none() => data = Some(start..stop),
            _ => (),
        }
        offset = stop.checked_add(if final_streamed_data {
            0
        } else {
            size as usize % 2
        })?;
        if offset > end {
            return None;
        }
    }
    let format = format?;
    let data = data?;
    let size = data.len();
    if size == 0 || !size.is_multiple_of(format.block_size()) {
        return None;
    }
    wav.copy_within(data, 0);
    wav.truncate(size);
    Some(PcmAudio { format, pcm: wav })
}

fn parse_format(chunk: &[u8]) -> Option<AudioFormat> {
    let mut tag = u16::from_le_bytes(chunk.get(..2)?.try_into().ok()?);
    let channels = u16::from_le_bytes(chunk.get(2..4)?.try_into().ok()?);
    let rate = u32::from_le_bytes(chunk.get(4..8)?.try_into().ok()?);
    let byte_rate = u32::from_le_bytes(chunk.get(8..12)?.try_into().ok()?);
    let align = u16::from_le_bytes(chunk.get(12..14)?.try_into().ok()?);
    let bits = u16::from_le_bytes(chunk.get(14..16)?.try_into().ok()?);
    if tag == 0xfffe {
        let extension_size = u16::from_le_bytes(chunk.get(16..18)?.try_into().ok()?);
        let guid = chunk.get(24..40)?;
        if !(22..=chunk.len() - 18).contains(&usize::from(extension_size))
            || guid[2..] != [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]
        {
            return None;
        }
        tag = u16::from_le_bytes(guid[..2].try_into().ok()?);
    }
    let samples = match (tag, bits) {
        (1, 8) => SampleFormat::U8,
        (1, 16) => SampleFormat::S16Le,
        (1, 24) => SampleFormat::S24Le,
        (1, 32) => SampleFormat::S32Le,
        (3, 32) => SampleFormat::F32Le,
        _ => return None,
    };
    let format = AudioFormat {
        rate,
        channels,
        samples,
    };
    if !(8_000..=192_000).contains(&rate)
        || !(1..=8).contains(&channels)
        || usize::from(align) != format.block_size()
        || byte_rate != rate * u32::from(align)
    {
        return None;
    }
    Some(format)
}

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
    fn reads_the_playback_format_and_skips_padded_chunks() {
        let mut wav = encode_pcm(&[0x12, 0x34]).unwrap();
        wav.splice(12..12, *b"JUNK\x01\x00\x00\x00\x55\x00");
        let size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&size.to_le_bytes());
        let audio = decode_pcm(wav).unwrap();
        assert_eq!(
            audio.format,
            AudioFormat {
                rate: 16_000,
                channels: 1,
                samples: SampleFormat::S16Le
            }
        );
        assert_eq!(audio.pcm, [0x12, 0x34]);
    }

    #[test]
    fn rejects_truncated_or_inconsistent_playback_wav() {
        let mut wav = encode_pcm(&[0x12, 0x34]).unwrap();
        let mut truncated = wav.clone();
        truncated.pop();
        assert!(decode_pcm(truncated).is_none());
        wav[32] = 1;
        assert!(decode_pcm(wav).is_none());
    }

    #[test]
    fn reads_streamed_wav_with_unknown_lengths() {
        let mut wav = encode_pcm(&[0x12, 0x34, 0x56, 0x78]).unwrap();
        wav[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        wav[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            decode_pcm(wav.clone()).unwrap().pcm,
            [0x12, 0x34, 0x56, 0x78]
        );
        wav.pop();
        assert!(decode_pcm(wav).is_none());
    }

    #[test]
    fn reads_pcm_wav_with_an_extensible_format_header() {
        let mut wav = encode_pcm(&[0x12, 0x34]).unwrap();
        wav[20..22].copy_from_slice(&0xfffe_u16.to_le_bytes());
        wav[16..20].copy_from_slice(&40_u32.to_le_bytes());
        wav.splice(
            36..36,
            [
                22, 0, 16, 0, 4, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38,
                0x9b, 0x71,
            ],
        );
        let riff_size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(
            decode_pcm(wav.clone()).unwrap().format.samples,
            SampleFormat::S16Le
        );
        wav[49] ^= 1;
        assert!(decode_pcm(wav).is_none());
    }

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
