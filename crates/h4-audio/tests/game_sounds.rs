//! Every sound of the installed game decodes to what its header promises. Skipped without
//! the game.

use std::collections::BTreeMap;

use h4_audio::decode::decode;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::sound::{Sound, SoundFormat};

/// Its header says stereo, the MP3 in it is mono (and the size is right for mono).
const WRONG_HEADER: &str = "sound.dialogue.view_world.h4d";

#[test]
fn every_sound_decodes() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let res = Resources::open(&dir).unwrap();
    let mut names: Vec<&str> = res.names().filter(|n| n.to_lowercase().starts_with("sound.")).collect();
    names.sort();
    assert!(!names.is_empty());
    // MP3 decoding takes most of the time, so share it out
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let results: Vec<(String, Result<i64, String>, SoundFormat)> = std::thread::scope(|scope| {
        let work: Vec<_> = (0..threads)
            .map(|t| {
                let (names, res) = (&names, &res);
                scope.spawn(move || {
                    let mine = names.iter().skip(t).step_by(threads);
                    mine.map(|name| {
                        let sound = Sound::read(&res.read(name).unwrap(), name).unwrap();
                        let format = sound.format;
                        (name.to_string(), check(name, sound), format)
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    let failures: Vec<_> = results.iter().filter_map(|(name, r, _)| Some((name, r.as_ref().err()?))).collect();
    assert!(failures.is_empty(), "{} failed: {:?}", failures.len(), &failures[..failures.len().min(15)]);
    let mut kinds = BTreeMap::new();
    for (_, missing, format) in &results {
        *kinds.entry((format!("{format:?}"), *missing.as_ref().unwrap())).or_insert(0) += 1;
    }
    println!("{} sounds; (format, samples missing at the end) -> how many: {kinds:?}", results.len());
}

/// Returns how many samples are missing at the end.
fn check(name: &str, sound: Sound) -> Result<i64, String> {
    let (mut channels, rate) = (usize::from(sound.channels), sound.sample_rate);
    let promised = i64::from(sound.pcm_size) / i64::from(sound.bits_per_sample / 8);
    if name.eq_ignore_ascii_case(WRONG_HEADER) {
        channels = 1;
    }
    let samples = decode(sound).map_err(|e| e.to_string())?;
    if (samples.channels, samples.rate) != (channels, rate) {
        return Err(format!("{} channels at {} Hz, not {channels} at {rate}", samples.channels, samples.rate));
    }
    let missing = promised - samples.data.len() as i64;
    // up to two frames of an MP3
    if missing < 0 || missing > 2 * 1152 * channels as i64 {
        return Err(format!("{missing} of {promised} samples are missing"));
    }
    Ok(missing)
}
