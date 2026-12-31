//! Play one sound of the game, or list them:
//!
//! ```sh
//! cargo run --release -p h4-audio --example play_sound -- list Griffin
//! cargo run --release -p h4-audio --example play_sound -- Griffin.melee
//! H4_MUSIC_VOLUME=30 cargo run --release -p h4-audio --example play_sound -- terrain.grass 20
//! ```
//!
//! The number is for how many seconds at most, 10 if not given.

use std::time::Duration;

use h4_audio::{Audio, Settings};
use h4_formats::archive::{data_dir, Resources};
use h4_formats::sound::{Sound, SoundFormat};

fn main() -> h4_formats::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("h4_audio=debug")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = data_dir(None);
    let res = Resources::open(&dir)?;
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["list", ref part @ ..] => {
            let part = part.first().map_or(String::new(), |p| p.to_lowercase());
            let mut names: Vec<&str> = res.names().filter(|n| n.to_lowercase().starts_with("sound.")).collect();
            names.sort();
            for name in names.iter().filter(|n| n.to_lowercase().contains(&part)) {
                println!("{}", name.trim_start_matches("sound.").trim_end_matches(".h4d"));
            }
        }
        [name, ref seconds @ ..] => {
            let most = seconds.first().and_then(|s| s.parse().ok()).unwrap_or(10.);
            let sound = Sound::read(&res.read(&format!("sound.{name}.h4d"))?, name)?;
            let (length, rate) = (sound.duration(), sound.sample_rate);
            println!("{:?}, {rate} Hz, {} channels, {length:.2} s", sound.format, sound.channels);
            let mut audio = Audio::start(&dir, Settings::from_env());
            match sound.format {
                SoundFormat::Pcm => audio.play(vec![name.into()]),
                // music and long speeches, decoded as they play
                SoundFormat::Mp3 => audio.set_music(Some(name)),
            }
            // a second more: the device takes a moment to open
            std::thread::sleep(Duration::from_secs_f64(length.min(most) + 1.));
        }
        [] => println!("usage: play_sound <name> [seconds] | list [part of a name]"),
    }
    Ok(())
}
