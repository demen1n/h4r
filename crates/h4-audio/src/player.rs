//! What a program talks to: [`Audio`].
//!
//! A call only puts an order into a queue. A thread of its own opens the archives and the
//! device, reads and decodes sounds and keeps some music decoded ahead, so that neither a
//! slow disk nor megabytes of MP3 hold up a frame of the game. If anything there fails the
//! orders are simply not heard by anybody.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use h4_formats::archive::Resources;
use h4_formats::sound::Sound;

use crate::decode::{decode, Decoder, Samples};
use crate::mixer::{gain, Mixer};
use crate::output::Output;

/// Seconds of music kept ready, and how often the thread looks after it.
const MUSIC_AHEAD: f32 = 2.;
const REST: Duration = Duration::from_millis(100);
/// Decoded effects are kept up to this many samples (64 MB), then all are forgotten.
const CACHE_LIMIT: usize = 32 << 20;

/// How loud it is to be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// From 0 to 1; 1 is as recorded.
    pub sound: f32,
    pub music: f32,
}

/// What a volume in percent does to a sample, by the game's scale (`45d440`): every halving
/// takes ten decibels away, which the ear hears as half as loud.
fn volume(percent: u32) -> f32 {
    match percent {
        0 => 0.,
        percent => gain((1000. * (percent.min(100) as f32 / 100.).log2()) as i32),
    }
}

impl Settings {
    pub const SILENT: Settings = Settings { sound: 0., music: 0. };

    /// From 0 to 100.
    pub fn from_percent(sound: u32, music: u32) -> Settings {
        Settings { sound: volume(sound), music: volume(music) }
    }

    /// From the environment:
    /// - `H4_SOUND_VOLUME`, `H4_MUSIC_VOLUME` - percent, 100 if not given;
    /// - `H4_MUTE=1` - no sound at all;
    /// - `H4_SCREENSHOT` - the program runs by itself to take a picture, so it is silent.
    pub fn from_env() -> Settings {
        Settings::from_vars(|name| std::env::var(name).ok())
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Settings {
        if var("H4_SCREENSHOT").is_some() || var("H4_MUTE").is_some_and(|v| v != "0") {
            return Settings::SILENT;
        }
        let percent = |name: &str| match var(name) {
            None => 100,
            Some(text) => match text.trim().trim_end_matches('%').parse::<u32>() {
                Ok(percent) => percent,
                Err(_) => {
                    log::warn!("{name}: a number from 0 to 100 is expected, not {text:?}");
                    100
                }
            },
        };
        Settings::from_percent(percent("H4_SOUND_VOLUME"), percent("H4_MUSIC_VOLUME"))
    }
}

/// A repeated sound that can be stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopId(u64);

#[derive(Debug)]
enum Order {
    Play(Vec<String>),
    PlayLoop(u64, Vec<String>),
    LoopVolume(u64, f32),
    EndLoop(u64),
    Music(Option<String>),
    Volumes(Settings),
}

/// Plays sounds and music, or quietly does nothing if it can't.
pub struct Audio {
    /// `None`: nothing has to be heard yet, or nothing can be.
    orders: Option<Sender<Order>>,
    /// Where the sounds are, while the thread hasn't been started: who wants silence needs
    /// neither the thread nor the device.
    waiting: Option<PathBuf>,
    settings: Settings,
    loops: u64,
    music: Option<String>,
}

impl Audio {
    /// Start playing sounds from the game's archives in `data_dir`. Returns at once; what
    /// goes wrong is told in the log.
    pub fn start(data_dir: &Path, settings: Settings) -> Audio {
        let mut audio = Audio { waiting: Some(data_dir.to_path_buf()), ..Audio::silent() };
        audio.set_volumes(settings);
        audio
    }

    /// Silent for good, whatever is set later.
    pub fn silent() -> Audio {
        Audio { orders: None, waiting: None, settings: Settings::SILENT, loops: 0, music: None }
    }

    /// Louder or quieter from now on. Can be called every frame.
    pub fn set_volumes(&mut self, settings: Settings) {
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        match self.waiting.take() {
            Some(dir) => self.begin(dir),
            None => self.order(Order::Volumes(settings)),
        }
    }

    /// The first time that anything is to be heard. Sounds repeated since before then stay
    /// unheard until they begin again; the music comes in.
    fn begin(&mut self, dir: PathBuf) {
        let (orders, inbox) = channel();
        let settings = self.settings;
        let thread = std::thread::Builder::new().name("audio".into()).spawn(move || run(&dir, settings, &inbox));
        if let Err(e) = &thread {
            log::warn!("no sound: {e}");
        }
        self.orders = thread.is_ok().then_some(orders);
        if self.music.is_some() {
            self.order(Order::Music(self.music.clone()));
        }
    }

    fn order(&self, order: Order) {
        // An error means that the thread has given up, and said why.
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }

    /// Play the first of these sounds that exists. A name is that of a resource without
    /// `sound.` and `.h4d`.
    pub fn play(&self, names: Vec<String>) {
        self.order(Order::Play(names));
    }

    /// The same, over and over until [`Self::end_loop`].
    pub fn play_loop(&mut self, names: Vec<String>) -> LoopId {
        self.loops += 1;
        self.order(Order::PlayLoop(self.loops, names));
        LoopId(self.loops)
    }

    /// How loud a repeated sound is, in hundredths of a decibel: 0 is as recorded, -10000 is
    /// silence.
    pub fn set_loop_level(&self, id: LoopId, level: i32) {
        self.order(Order::LoopVolume(id.0, gain(level)));
    }

    /// Let a repeated sound fade away.
    pub fn end_loop(&self, id: LoopId) {
        self.order(Order::EndLoop(id.0));
    }

    /// The music from now on. Can be called every frame: nothing happens while it is the same.
    pub fn set_music(&mut self, track: Option<&str>) {
        if self.music.as_deref() != track {
            self.music = track.map(String::from);
            log::debug!("music: {}", track.unwrap_or("none"));
            self.order(Order::Music(self.music.clone()));
        }
    }
}

/// A lock is broken when another thread has panicked holding it. The worst that comes of it
/// here is a wrong sound, so go on.
pub(crate) fn lock(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    mixer.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// The audio thread.
fn run(dir: &Path, settings: Settings, inbox: &Receiver<Order>) {
    let mixer = Arc::new(Mutex::new(Mixer::new(48_000, settings.sound, settings.music)));
    let library = match Library::open(dir) {
        Ok(library) => library,
        Err(e) => return log::warn!("no sound: {e}"),
    };
    // The device can't move between threads on every system, so it lives here.
    let mut output = match Output::open(&mixer) {
        Ok(output) => output,
        Err(e) => return log::warn!("no sound: {e}"),
    };
    let mut worker = Worker::new(library, mixer.clone());
    loop {
        match inbox.recv_timeout(REST) {
            Ok(order) => worker.obey(order),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return, // the program ends
        }
        worker.decode_ahead();
        if output.has_failed() {
            // Another device may have taken its place.
            output = match Output::open(&mixer) {
                Ok(output) => output,
                Err(e) => return log::warn!("no more sound: {e}"),
            };
        }
    }
}

/// Finds and reads sounds. Each complaint is made once.
struct Library {
    res: Resources,
    path: PathBuf,
    complained: HashSet<String>,
}

impl Library {
    fn open(dir: &Path) -> h4_formats::Result<Library> {
        Ok(Library { res: Resources::open(dir)?, path: dir.into(), complained: HashSet::new() })
    }

    /// The first of the names that exists.
    fn find<'a>(&mut self, names: &'a [String]) -> Option<&'a str> {
        let found = names.iter().find(|name| self.res.entry(&resource(name)).is_some());
        if found.is_none() {
            if let Some(name) = names.first() {
                self.complain(name, &format!("not in the archives of {}", self.path.display()));
            }
        }
        found.map(String::as_str)
    }

    fn read(&self, name: &str) -> h4_formats::Result<Sound> {
        Sound::read(&self.res.read(&resource(name))?, name)
    }

    fn complain(&mut self, name: &str, why: &str) {
        if self.complained.insert(name.to_lowercase()) {
            log::warn!("sound {name}: {why}");
        }
    }
}

fn resource(name: &str) -> String {
    format!("sound.{name}.h4d")
}

/// Carries out the orders.
struct Worker {
    library: Library,
    mixer: Arc<Mutex<Mixer>>,
    /// Decoded effects by name; `None` for a broken one.
    effects: HashMap<String, Option<Arc<Samples>>>,
    cached: usize,
    /// The decoders of the mixer's tracks, in its order; `None` for one that broke.
    tracks: Vec<Option<Decoder>>,
    /// The mixer's numbers for them; `None` for music that can't be played.
    track_numbers: HashMap<String, Option<usize>>,
}

impl Worker {
    fn new(library: Library, mixer: Arc<Mutex<Mixer>>) -> Worker {
        Worker {
            library,
            mixer,
            effects: HashMap::new(),
            cached: 0,
            tracks: Vec::new(),
            track_numbers: HashMap::new(),
        }
    }

    fn obey(&mut self, order: Order) {
        log::trace!("{order:?}");
        match order {
            Order::Play(names) => {
                if let Some(samples) = self.effect(&names) {
                    lock(&self.mixer).play(samples);
                }
            }
            Order::PlayLoop(id, names) => {
                if let Some(samples) = self.effect(&names) {
                    lock(&self.mixer).play_loop(id, samples);
                }
            }
            Order::LoopVolume(id, volume) => lock(&self.mixer).set_loop_volume(id, volume),
            Order::EndLoop(id) => lock(&self.mixer).end_loop(id),
            Order::Music(name) => {
                let track = name.and_then(|name| self.track(name));
                lock(&self.mixer).set_music(track);
            }
            Order::Volumes(Settings { sound, music }) => lock(&self.mixer).set_volumes(sound, music),
        }
    }

    fn effect(&mut self, names: &[String]) -> Option<Arc<Samples>> {
        let name = self.library.find(names)?;
        if let Some(known) = self.effects.get(name) {
            return known.clone();
        }
        let samples = match self.library.read(name).and_then(decode) {
            Ok(samples) => Some(Arc::new(samples)),
            Err(e) => {
                self.library.complain(name, &e.to_string());
                None
            }
        };
        self.cached += samples.as_ref().map_or(0, |s| s.data.len());
        if self.cached > CACHE_LIMIT {
            self.effects.clear();
            self.cached = samples.as_ref().map_or(0, |s| s.data.len());
        }
        self.effects.insert(name.into(), samples.clone());
        samples
    }

    /// The mixer's number of this music. A decoder is kept with its place in the music for
    /// the whole game, as the track may come back.
    fn track(&mut self, name: String) -> Option<usize> {
        if let Some(&known) = self.track_numbers.get(&name) {
            return known;
        }
        let names = [name];
        let decoder = self.library.find(&names).map(String::from).and_then(|name| {
            let opened = self.library.read(&name).and_then(Decoder::new);
            opened.inspect_err(|e| self.library.complain(&name, &e.to_string())).ok()
        });
        let number = decoder.map(|decoder| {
            let number = lock(&self.mixer).add_track(decoder.channels(), decoder.rate());
            self.tracks.push(Some(decoder));
            number
        });
        let [name] = names;
        self.track_numbers.insert(name, number);
        number
    }

    /// Make sure that some music is ready. Decoding is done without holding the mixer, which
    /// the device may need at any moment.
    fn decode_ahead(&mut self) {
        let playing = lock(&self.mixer).playing_tracks();
        for (number, ready) in playing {
            let Some(place) = self.tracks.get_mut(number) else { continue };
            let Some(decoder) = place else { continue };
            let per_second = decoder.channels() * decoder.rate() as usize;
            let wanted = ((MUSIC_AHEAD - ready).max(0.) * per_second as f32) as usize;
            let mut samples = Vec::new();
            while samples.len() < wanted {
                match decoder.next_block() {
                    Some(block) => samples.extend(block),
                    // it begins again; `open` makes sure that there is at least one block
                    None => {
                        if let Err(e) = decoder.restart() {
                            log::warn!("music: {e}");
                            *place = None;
                            break;
                        }
                    }
                }
            }
            if !samples.is_empty() {
                log::trace!("music {number}: {ready:.2} s ready, {} samples more", samples.len());
            }
            lock(&self.mixer).feed(number, &samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(vars: &[(&str, &str)]) -> Settings {
        Settings::from_vars(|name| vars.iter().find(|v| v.0 == name).map(|v| v.1.into()))
    }

    #[test]
    fn volumes_from_the_environment() {
        assert_eq!(settings(&[]), Settings { sound: 1., music: 1. });
        assert_eq!(settings(&[("H4_SOUND_VOLUME", "50"), ("H4_MUSIC_VOLUME", "0")]), Settings::from_percent(50, 0));
        assert_eq!(settings(&[("H4_SOUND_VOLUME", "900"), ("H4_MUSIC_VOLUME", "loud")]), Settings { sound: 1., music: 1. });
        assert_eq!(settings(&[("H4_MUTE", "0")]), Settings { sound: 1., music: 1. });
        for quiet in [("H4_MUTE", "1"), ("H4_SCREENSHOT", "out.png")] {
            assert_eq!(settings(&[quiet, ("H4_SOUND_VOLUME", "100")]), Settings::SILENT);
        }
    }

    #[test]
    fn percents_are_heard_as_in_the_game() {
        assert_eq!(Settings::from_percent(100, 0), Settings { sound: 1., music: 0. });
        // ten decibels less for every halving
        let Settings { sound, music } = Settings::from_percent(50, 25);
        assert!((sound - 0.316).abs() < 0.001 && (music - 0.1).abs() < 0.001, "{sound} {music}");
    }

    #[test]
    fn the_thread_starts_when_something_is_to_be_heard() {
        let mut audio = Audio::start(Path::new("no such folder"), Settings::SILENT);
        audio.set_music(Some("tune"));
        assert!(audio.orders.is_none());
        audio.set_volumes(Settings::from_percent(50, 50));
        assert!(audio.orders.is_some() && audio.waiting.is_none());
        // silent for good stays so
        let mut audio = Audio::silent();
        audio.set_volumes(Settings::from_percent(50, 50));
        assert!(audio.orders.is_none());
    }

    #[test]
    fn silence_takes_orders() {
        let mut audio = Audio::silent();
        audio.play(vec!["anything".into()]);
        let id = audio.play_loop(vec!["anything".into()]);
        audio.end_loop(id);
        audio.set_music(Some("nothing"));
    }

    /// Without the game nothing breaks: the thread says so and ends.
    #[test]
    fn no_archives() {
        assert!(Library::open(Path::new("no such folder")).is_err());
        let (_orders, inbox) = channel();
        run(Path::new("no such folder"), Settings { sound: 0.01, music: 0. }, &inbox);
    }

    /// An archive with these sounds, in a folder of its own.
    fn library(test: &str, sounds: &[(&str, &[u8])]) -> Library {
        let mut archive = b"H4R\x05\0\0\0\0".to_vec();
        let mut directory = (sounds.len() as u32).to_le_bytes().to_vec();
        for (name, data) in sounds {
            let packed = gzip(data);
            let numbers = [archive.len(), packed.len(), data.len(), 0];
            directory.extend(numbers.iter().flat_map(|&n| (n as u32).to_le_bytes()));
            let name = resource(name);
            for text in [&name, "", ""] {
                directory.extend((text.len() as u16).to_le_bytes());
                directory.extend(text.bytes());
            }
            directory.extend([0; 4]);
            archive.extend(packed);
        }
        let start = archive.len() as u32;
        archive[4..8].copy_from_slice(&start.to_le_bytes());
        archive.extend(directory);
        let dir = std::env::temp_dir().join(format!("h4-audio-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("music.h4r"), archive).unwrap();
        Library::open(&dir).unwrap()
    }

    /// Stored without packing: a gzip header, one raw block, the checksum.
    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff, 1];
        let length = data.len() as u16;
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(data);
        let crc = data.iter().fold(!0u32, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 })
        });
        out.extend((!crc).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out
    }

    /// 8-bit mono at 1000 Hz.
    fn pcm(samples: &[u8]) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 8, 1];
        out.extend(1000u32.to_le_bytes());
        out.extend((samples.len() as u32).to_le_bytes());
        out.extend([1, 0]);
        out.extend(samples);
        out
    }

    /// Orders carried out from archive to mixer, without a device.
    #[test]
    fn orders_reach_the_mixer() {
        let (loud, broken) = (pcm(&[192; 100]), [9; 40]);
        let library = library("orders", &[("loud", &loud), ("broken", &broken), ("tune", &loud)]);
        let mixer = Arc::new(Mutex::new(Mixer::new(1000, 1., 1.)));
        let mut worker = Worker::new(library, mixer.clone());
        let listen = |frames: usize| {
            let mut out = vec![0.; frames * 2];
            lock(&mixer).fill(&mut out);
            out
        };
        // the first name that exists; a missing and a broken sound are left out
        worker.obey(Order::Play(vec!["missing".into(), "LOUD".into()]));
        worker.obey(Order::Play(vec!["missing".into()]));
        worker.obey(Order::Play(vec!["broken".into()]));
        assert_eq!(lock(&mixer).voice_count(), 1);
        assert_eq!(listen(10), [0.5; 20]);
        assert_eq!(worker.library.complained.len(), 2);
        listen(200);
        // the volume of effects, and back
        worker.obey(Order::Volumes(Settings { sound: 0.5, music: 1. }));
        listen(1);
        worker.obey(Order::Play(vec!["loud".into()]));
        assert_eq!(listen(10), [0.25; 20]);
        listen(200);

        // the music is shorter than what is kept ready: it starts over
        worker.obey(Order::Music(Some("tune".into())));
        worker.decode_ahead();
        assert!(lock(&mixer).playing_tracks()[0].1 >= MUSIC_AHEAD);
        for _ in 0..30 {
            listen(100);
            worker.decode_ahead();
        }
        assert_eq!(listen(100), [0.5; 200]);
        // music that doesn't exist is silence
        worker.obey(Order::Music(Some("missing".into())));
        listen(4000);
        assert!(lock(&mixer).playing_tracks().is_empty());
        let _ = std::fs::remove_dir_all(&worker.library.path);
    }
}
