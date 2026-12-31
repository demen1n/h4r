//! The audio device: asks the mixer for samples whenever it runs out of them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::mixer::Mixer;
use crate::player::lock;

/// An open device. It plays until dropped.
pub struct Output {
    _stream: cpal::Stream,
    failed: Arc<AtomicBool>,
}

impl Output {
    /// Open the default device and let it play what `mixer` says.
    pub fn open(mixer: &Arc<Mutex<Mixer>>) -> Result<Output, String> {
        let device = cpal::default_host().default_output_device().ok_or("no audio device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let format = config.sample_format();
        let config: StreamConfig = config.into();
        lock(mixer).set_rate(config.sample_rate);
        log::debug!("audio device: {} Hz, {} channels, {format}", config.sample_rate, config.channels);
        let failed = Arc::new(AtomicBool::new(false));
        let parts = (mixer.clone(), failed.clone());
        // Each device has its own kind of numbers; the same code is compiled for every kind.
        let stream = match format {
            SampleFormat::F32 => stream::<f32>(&device, config, parts),
            SampleFormat::F64 => stream::<f64>(&device, config, parts),
            SampleFormat::I8 => stream::<i8>(&device, config, parts),
            SampleFormat::I16 => stream::<i16>(&device, config, parts),
            SampleFormat::I24 => stream::<cpal::I24>(&device, config, parts),
            SampleFormat::I32 => stream::<i32>(&device, config, parts),
            SampleFormat::U8 => stream::<u8>(&device, config, parts),
            SampleFormat::U16 => stream::<u16>(&device, config, parts),
            other => return Err(format!("the audio device wants samples of an unknown kind, {other}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output { _stream: stream, failed })
    }

    /// The device has gone (headphones pulled out, for example) or can't go on.
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    (mixer, failed): (Arc<Mutex<Mixer>>, Arc<AtomicBool>),
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels).max(1);
    let mut stereo = Vec::new();
    let fill = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        stereo.resize(out.len() / channels * 2, 0.);
        lock(&mixer).fill(&mut stereo);
        for (out, from) in out.chunks_exact_mut(channels).zip(stereo.as_chunks().0) {
            // Several loud sounds together may leave the range; that is cut off, as the
            // game's DirectSound does.
            let [left, right] = from.map(|side: f32| side.clamp(-1., 1.));
            for (i, sample) in out.iter_mut().enumerate() {
                *sample = T::from_sample(match i {
                    _ if channels == 1 => (left + right) / 2.,
                    0 => left,
                    1 => right,
                    // speakers behind and below have nothing to say
                    _ => 0.,
                });
            }
        }
    };
    let on_error = move |error: cpal::Error| match error.kind() {
        // It plays on after these.
        ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => log::debug!("audio device: {error}"),
        _ => {
            if !failed.swap(true, Ordering::Relaxed) {
                log::warn!("audio device: {error}");
            }
        }
    };
    device.build_output_stream(config, fill, on_error, None)
}
