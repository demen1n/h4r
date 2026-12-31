//! From a sound resource to samples.
//!
//! Everything becomes 16-bit signed samples with the channels interleaved. Short sounds are
//! decoded whole ([`decode`]); music, which would take a hundred megabytes that way, in
//! pieces as it is played ([`Decoder`]).

use std::io::Cursor;
use std::sync::Arc;

use h4_formats::sound::{Sound, SoundFormat};
use h4_formats::{Error, Result};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as Mp3Error;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::default::codecs::MpaDecoder;
use symphonia::default::formats::MpaReader;

/// A sound ready to be played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Samples {
    /// 1 or 2.
    pub channels: usize,
    /// Samples per second in each channel.
    pub rate: u32,
    /// The samples of the first moment for all channels, then of the next one, and so on.
    pub data: Vec<i16>,
}

/// The whole sound at once.
pub fn decode(sound: Sound) -> Result<Samples> {
    // the size after decoding, in samples
    let expected = sound.pcm_size as usize / usize::from(sound.bits_per_sample / 8);
    let is_mp3 = sound.format == SoundFormat::Mp3;
    let mut decoder = Decoder::new(sound)?;
    let mut data = Vec::new();
    while let Some(block) = decoder.next_block() {
        data.extend(block);
    }
    if is_mp3 {
        // An MP3 is made of whole frames, so there is a bit of silence after the end. The
        // header knows where the end is; a sound repeated over and over would limp otherwise.
        data.truncate(expected);
    }
    if data.is_empty() {
        return Err(Error::Format("no sound in it".into()));
    }
    Ok(Samples { channels: decoder.channels(), rate: decoder.rate(), data })
}

/// Decodes a sound piece by piece and can start over.
pub struct Decoder {
    channels: usize,
    rate: u32,
    source: Source,
}

enum Source {
    /// Decoded already; `None` once it has been handed out.
    Pcm { samples: Arc<[i16]>, given: bool },
    Mp3 { data: Arc<[u8]>, stream: Box<Mp3Stream> },
}

impl Decoder {
    /// There is always something to play: whoever repeats a sound without end would never get
    /// a sample out of an empty one.
    pub fn new(sound: Sound) -> Result<Decoder> {
        if sound.data.is_empty() {
            return Err(Error::Format("no sound in it".into()));
        }
        match sound.format {
            SoundFormat::Pcm => Ok(Decoder {
                channels: sound.channels.into(),
                rate: sound.sample_rate,
                source: Source::Pcm { samples: pcm_samples(sound.bits_per_sample, &sound.data).into(), given: false },
            }),
            SoundFormat::Mp3 => {
                let data: Arc<[u8]> = sound.data.into();
                let stream = Mp3Stream::open(data.clone())?;
                // the MP3 itself knows better than the header around it
                let (channels, rate) = (stream.channels, stream.rate);
                Ok(Decoder { channels, rate, source: Source::Mp3 { data, stream: Box::new(stream) } })
            }
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The next piece, some hundredths of a second of an MP3. `None` at the end.
    pub fn next_block(&mut self) -> Option<Vec<i16>> {
        match &mut self.source {
            Source::Pcm { samples, given } => (!std::mem::replace(given, true)).then(|| samples.to_vec()),
            Source::Mp3 { stream, .. } => stream.next_block(),
        }
    }

    /// Back to the beginning.
    pub fn restart(&mut self) -> Result<()> {
        match &mut self.source {
            Source::Pcm { given, .. } => *given = false,
            Source::Mp3 { data, stream } => **stream = Mp3Stream::open(data.clone())?,
        }
        Ok(())
    }
}

/// 8-bit samples are stored without a sign, silence is 128; 16-bit ones are signed.
fn pcm_samples(bits: u8, data: &[u8]) -> Vec<i16> {
    if bits == 8 {
        data.iter().map(|&b| (i16::from(b) - 128) << 8).collect()
    } else {
        data.as_chunks().0.iter().map(|&two| i16::from_le_bytes(two)).collect()
    }
}

struct Mp3Stream {
    reader: MpaReader<'static>,
    decoder: MpaDecoder,
    channels: usize,
    rate: u32,
    /// Decoded while looking for the first good frame, not handed out yet.
    first: Option<Vec<i16>>,
}

impl Mp3Stream {
    fn open(data: Arc<[u8]>) -> Result<Mp3Stream> {
        let wrong = |e: Mp3Error| Error::Format(format!("MP3: {e}"));
        let source = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
        let reader = MpaReader::try_new(source, FormatOptions::default()).map_err(wrong)?;
        let track = reader.tracks().first().and_then(|track| track.codec_params.as_ref()?.audio());
        let params = track.ok_or_else(|| Error::Format("MP3: no audio".into()))?;
        let decoder = MpaDecoder::try_new(params, &AudioDecoderOptions::default()).map_err(wrong)?;
        let mut stream = Mp3Stream { reader, decoder, channels: 0, rate: 0, first: None };
        // the first good frame tells what the rest is like
        stream.first = stream.next_block();
        match stream.first {
            Some(_) => Ok(stream),
            None => Err(Error::Format("MP3: no frame can be decoded".into())),
        }
    }

    fn next_block(&mut self) -> Option<Vec<i16>> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        loop {
            // A broken stream ends where it breaks. Each packet takes some of the data, so
            // this comes to an end.
            let packet = self.reader.next_packet().ok()??;
            // a bad frame is left out
            let Ok(decoded) = self.decoder.decode(&packet) else { continue };
            let (channels, rate) = (decoded.spec().channels().count(), decoded.spec().rate());
            if self.channels == 0 && (1..=2).contains(&channels) && rate > 0 {
                (self.channels, self.rate) = (channels, rate);
            }
            // Nothing may change halfway; in a sound file only garbage looks as if it did.
            if (channels, rate) != (self.channels, self.rate) || decoded.frames() == 0 {
                continue;
            }
            let mut samples = Vec::new();
            decoded.copy_to_vec_interleaved(&mut samples);
            return Some(samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(format: SoundFormat, bits: u8, channels: u8, data: Vec<u8>) -> Sound {
        let pcm_size = data.len() as u32;
        Sound { format, bits_per_sample: bits, channels, sample_rate: 22050, pcm_size, unknown: 1, data }
    }

    #[test]
    fn pcm_of_both_sizes() {
        let eight = decode(sound(SoundFormat::Pcm, 8, 1, vec![0, 128, 255])).unwrap();
        assert_eq!(eight, Samples { channels: 1, rate: 22050, data: vec![-32768, 0, 127 << 8] });
        let sixteen = decode(sound(SoundFormat::Pcm, 16, 2, vec![1, 0, 0xff, 0xff])).unwrap();
        assert_eq!(sixteen, Samples { channels: 2, rate: 22050, data: vec![1, -1] });
    }

    #[test]
    fn a_decoder_starts_over() {
        let mut decoder = Decoder::new(sound(SoundFormat::Pcm, 8, 1, vec![128; 4])).unwrap();
        assert_eq!(decoder.next_block(), Some(vec![0; 4]));
        assert_eq!(decoder.next_block(), None);
        decoder.restart().unwrap();
        assert_eq!(decoder.next_block(), Some(vec![0; 4]));
    }

    /// Music of no length would keep the audio thread starting over for good.
    #[test]
    fn nothing_to_play() {
        for format in [SoundFormat::Pcm, SoundFormat::Mp3] {
            assert!(Decoder::new(sound(format, 16, 2, Vec::new())).is_err());
        }
    }

    /// Frames of silence: MPEG 1 layer III, 128 kbit/s, 44100 Hz, stereo, all data zero.
    fn silent_mp3(frames: usize) -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x00];
        frame.resize(417, 0);
        frame.repeat(frames)
    }

    #[test]
    fn mp3_frames() {
        let mut silence = sound(SoundFormat::Mp3, 16, 2, silent_mp3(8));
        silence.pcm_size = 1152 * 4 * 5;
        let samples = decode(silence).unwrap();
        assert_eq!((samples.channels, samples.rate), (2, 44100));
        // cut where the header says it ends
        assert_eq!(samples.data, vec![0; 1152 * 2 * 5]);
    }

    /// Damaged data must end in an error or in fewer samples, never in a panic or a hang.
    #[test]
    fn damaged_mp3() {
        assert!(decode(sound(SoundFormat::Mp3, 16, 2, Vec::new())).is_err());
        assert!(decode(sound(SoundFormat::Mp3, 16, 2, vec![0; 5000])).is_err());
        assert!(decode(sound(SoundFormat::Mp3, 16, 2, vec![0xff; 5000])).is_err());
        let good = silent_mp3(6);
        for cut in (0..good.len()).step_by(97) {
            let _ = decode(sound(SoundFormat::Mp3, 16, 2, good[..cut].to_vec()));
        }
        // bytes overwritten by a simple generator, the same in every run
        let mut state = 1u32;
        for _ in 0..300 {
            let mut bytes = good.clone();
            for _ in 0..12 {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (state >> 8) as usize % bytes.len();
                bytes[at] = state as u8;
            }
            let _ = decode(sound(SoundFormat::Mp3, 16, 2, bytes));
        }
    }
}
