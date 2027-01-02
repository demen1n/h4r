//! Everything heard at one moment, added up into one stereo stream.
//!
//! The mixer is pure arithmetic: [`Mixer::fill`] is asked for the next samples, by the audio
//! device or by a test. It holds two kinds of things. *Voices* are effects, played once or
//! repeated until told to stop. *Tracks* are music: there is one at a time, the last one
//! fades out while the next one fades in, and a track that comes back goes on from where it
//! stopped. Both the fading and the going on are as in the game (`decomp/sound.md`).

use std::collections::VecDeque;
use std::sync::Arc;

use crate::decode::Samples;

/// Loudness is counted as DirectSound does, in hundredths of a decibel: 0 is the sound as it
/// was recorded, this is silence.
const SILENCE: i32 = -10_000;
/// The game changes a fading volume four times a second (`45b920`). Here it slides between
/// those values, so that there are no steps to be heard.
const FADES_PER_SECOND: u32 = 4;
/// More effects at once than anybody can tell apart; the oldest gives way.
const MAX_VOICES: usize = 32;
/// Samples end here; the arithmetic is done with numbers from -1 to 1.
const FULL_SCALE: f32 = 32768.;

/// What a volume in hundredths of a decibel does to a sample.
pub fn gain(level: i32) -> f32 {
    if level <= SILENCE {
        0.
    } else {
        10f32.powf(level as f32 / 2000.)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    In,
    Out,
    Still,
}

/// A volume on its way up or down.
#[derive(Debug, Clone, Copy)]
struct Fade {
    level: i32,
    direction: Direction,
    /// The volume changes from the first of these to the second in the current quarter of a
    /// second.
    from: f32,
    to: f32,
}

impl Fade {
    fn at(level: i32, direction: Direction) -> Fade {
        Fade { level, direction, from: gain(level), to: gain(level) }
    }

    /// The next step of the game's fading (`45ce80`): the quieter, the larger. Fading in
    /// takes two seconds, fading out three and a half.
    fn step(&mut self) {
        let step = 20 - self.level / 2;
        self.from = self.to;
        match self.direction {
            Direction::In => {
                self.level = (self.level + step).min(0);
                if self.level == 0 {
                    self.direction = Direction::Still;
                }
            }
            Direction::Out => self.level = (self.level - step).max(SILENCE),
            Direction::Still => {}
        }
        self.to = gain(self.level);
    }

    fn is_silent(&self) -> bool {
        self.direction == Direction::Out && self.from == 0. && self.to == 0.
    }
}

struct Voice {
    /// Given to repeated ones only, to stop them.
    id: Option<u64>,
    samples: Arc<Samples>,
    /// The next moment to be heard, counted in the sound's own samples.
    at: f64,
    fade: Fade,
    /// How loud it is to be, and how loud it was so far: a repeated sound may move away.
    volume: f32,
    volume_was: f32,
}

struct Track {
    channels: usize,
    rate: u32,
    /// Decoded music that hasn't been heard yet.
    waiting: VecDeque<i16>,
    /// How far between the first waiting sample and the next one, from 0 to 1.
    between: f64,
    fade: Fade,
    playing: bool,
}

/// How loud all effects or all music are to be, and how loud they were so far. A change is
/// spread over the next samples: a sudden one would be heard as a click.
#[derive(Debug, Clone, Copy)]
struct Volume {
    was: f32,
    now: f32,
}

impl Volume {
    fn at(volume: f32) -> Volume {
        Volume { was: volume, now: volume }
    }
}

pub struct Mixer {
    /// Samples per second going out, in each channel.
    rate: u32,
    sound_volume: Volume,
    music_volume: Volume,
    voices: Vec<Voice>,
    tracks: Vec<Track>,
    /// The music that is to be heard now; others are fading out or silent.
    current: Option<usize>,
    /// Samples since the volumes last made a step.
    since_step: u32,
}

impl Mixer {
    /// Volumes are factors: 0 is silence, 1 is as recorded.
    pub fn new(rate: u32, sound_volume: f32, music_volume: f32) -> Mixer {
        Mixer {
            rate: rate.max(1),
            sound_volume: Volume::at(sound_volume),
            music_volume: Volume::at(music_volume),
            voices: Vec::new(),
            tracks: Vec::new(),
            current: None,
            since_step: 0,
        }
    }

    /// Louder or quieter from now on, also what is being heard already.
    pub fn set_volumes(&mut self, sound: f32, music: f32) {
        self.sound_volume.now = sound;
        self.music_volume.now = music;
    }

    /// The device works at another speed from now on.
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate.max(1);
        self.since_step = 0;
    }

    pub fn play(&mut self, samples: Arc<Samples>) {
        self.add_voice(samples, None);
    }

    /// Repeat a sound until [`Self::end_loop`] is called with the same number.
    pub fn play_loop(&mut self, id: u64, samples: Arc<Samples>) {
        self.add_voice(samples, Some(id));
    }

    fn add_voice(&mut self, samples: Arc<Samples>, id: Option<u64>) {
        if samples.data.len() < samples.channels {
            return;
        }
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice { id, samples, at: 0., fade: Fade::at(0, Direction::Still), volume: 1., volume_was: 1. });
    }

    /// A repeated sound fades out.
    pub fn end_loop(&mut self, id: u64) {
        for voice in self.voices.iter_mut().filter(|v| v.id == Some(id)) {
            voice.fade.direction = Direction::Out;
        }
    }

    /// Change the volume of a repeated sound.
    pub fn set_loop_volume(&mut self, id: u64, volume: f32) {
        for voice in self.voices.iter_mut().filter(|v| v.id == Some(id)) {
            voice.volume = volume;
        }
    }

    /// Effects being heard now, those fading out too.
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Get ready for a piece of music. Returns its number for the other calls.
    pub fn add_track(&mut self, channels: usize, rate: u32) -> usize {
        self.tracks.push(Track {
            channels: channels.max(1),
            rate,
            waiting: VecDeque::new(),
            between: 0.,
            fade: Fade::at(SILENCE, Direction::Still),
            playing: false,
        });
        self.tracks.len() - 1
    }

    /// Change the music; `None` is no music at all.
    pub fn set_music(&mut self, track: Option<usize>) {
        if self.current == track {
            return;
        }
        if let Some(old) = self.current.and_then(|i| self.tracks.get_mut(i)) {
            old.fade.direction = Direction::Out;
        }
        if let Some(new) = track.and_then(|i| self.tracks.get_mut(i)) {
            // from whatever volume it has: it may still be fading out
            new.fade.direction = Direction::In;
            new.playing = true;
        }
        self.current = track;
    }

    /// Tracks being heard, and how many seconds of each are ready.
    pub fn playing_tracks(&self) -> Vec<(usize, f32)> {
        let playing = self.tracks.iter().enumerate().filter(|(_, t)| t.playing);
        playing.map(|(i, t)| (i, (t.waiting.len() / t.channels) as f32 / t.rate.max(1) as f32)).collect()
    }

    /// More of a track's music. If this comes too late there is silence, nothing is lost.
    pub fn feed(&mut self, track: usize, samples: &[i16]) {
        if let Some(track) = self.tracks.get_mut(track) {
            track.waiting.extend(samples);
        }
    }

    /// Write the next samples, left and right in turn, over whatever is in `out`.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.);
        let quarter = (self.rate / FADES_PER_SECOND).max(1);
        let mut rest = out;
        // Cut into parts in which every volume changes evenly.
        while rest.len() >= 2 {
            let frames = (rest.len() / 2).min((quarter - self.since_step) as usize);
            let (part, later) = rest.split_at_mut(frames * 2);
            rest = later;
            let times = (self.since_step as f32 / quarter as f32, 1. / quarter as f32);
            for voice in &mut self.voices {
                voice.mix(part, self.rate, self.sound_volume, times);
            }
            for track in self.tracks.iter_mut().filter(|t| t.playing) {
                track.mix(part, self.rate, self.music_volume, times);
            }
            self.sound_volume.was = self.sound_volume.now;
            self.music_volume.was = self.music_volume.now;
            self.voices.retain(|v| !v.is_over() && !v.fade.is_silent());
            self.since_step += frames as u32;
            if self.since_step >= quarter {
                self.since_step = 0;
                self.voices.iter_mut().for_each(|v| v.fade.step());
                for track in self.tracks.iter_mut().filter(|t| t.playing) {
                    track.fade.step();
                    // silent now; the music that hasn't been heard waits for its next turn
                    track.playing = !track.fade.is_silent();
                }
            }
        }
    }
}

/// Add one moment of a sound to the left and right channels.
fn add(out: &mut [f32; 2], channels: usize, volume: f32, sample: impl Fn(usize) -> f32) {
    out[0] += sample(0) * volume;
    out[1] += sample(channels - 1) * volume;
}

impl Voice {
    fn frames(&self) -> usize {
        self.samples.data.len() / self.samples.channels
    }

    fn is_over(&self) -> bool {
        self.id.is_none() && self.at >= self.frames() as f64
    }

    /// `times`: where in the current quarter of a second this part begins, and how much of
    /// it one sample takes.
    fn mix(&mut self, out: &mut [f32], rate: u32, all: Volume, (begin, tick): (f32, f32)) {
        let frames = self.frames();
        let Samples { channels, data, .. } = &*self.samples;
        let step = f64::from(self.samples.rate) / f64::from(rate);
        let moments = (out.len() / 2) as f32;
        for (i, out) in out.as_chunks_mut().0.iter_mut().enumerate() {
            if self.at >= frames as f64 {
                if self.id.is_none() {
                    return;
                }
                self.at %= frames as f64;
            }
            let (now, part) = (self.at as usize, self.at.fract() as f32);
            // After the last sample comes the first one again, or silence.
            let next = if now + 1 < frames { Some(now + 1) } else { self.id.map(|_| 0) };
            let along = i as f32 / moments;
            let volume = lerp(all.was, all.now, along) * lerp(self.volume_was, self.volume, along) * lerp(self.fade.from, self.fade.to, begin + tick * i as f32);
            add(out, *channels, volume, |channel| {
                let value = |frame: usize| f32::from(data[frame * channels + channel]) / FULL_SCALE;
                lerp(value(now), next.map_or(0., value), part)
            });
            self.at += step;
        }
        self.volume_was = self.volume;
    }
}

impl Track {
    fn mix(&mut self, out: &mut [f32], rate: u32, all: Volume, (begin, tick): (f32, f32)) {
        let moments = (out.len() / 2) as f32;
        let step = f64::from(self.rate) / f64::from(rate);
        let frames = self.waiting.len() / self.channels;
        let mut at = self.between;
        for (i, out) in out.as_chunks_mut().0.iter_mut().enumerate() {
            let (now, part) = (at as usize, at.fract() as f32);
            if now + 1 >= frames {
                break; // nothing decoded in time
            }
            let volume = lerp(all.was, all.now, i as f32 / moments) * lerp(self.fade.from, self.fade.to, begin + tick * i as f32);
            add(out, self.channels, volume, |channel| {
                let value = |frame: usize| f32::from(self.waiting[frame * self.channels + channel]) / FULL_SCALE;
                lerp(value(now), value(now + 1), part)
            });
            at += step;
        }
        // what has been heard isn't needed any more
        let heard = (at as usize).min(frames);
        self.waiting.drain(..heard * self.channels);
        self.between = at - heard as f64;
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: i16 = 16384;

    fn constant(channels: usize, rate: u32, data: Vec<i16>) -> Arc<Samples> {
        Arc::new(Samples { channels, rate, data })
    }

    /// `frames` moments of what the mixer says.
    fn listen(mixer: &mut Mixer, frames: usize) -> Vec<(f32, f32)> {
        let mut out = vec![9.; frames * 2];
        mixer.fill(&mut out);
        out.chunks(2).map(|s| (s[0], s[1])).collect()
    }

    #[test]
    fn plays_once() {
        let mut mixer = Mixer::new(100, 1., 1.);
        mixer.play(constant(1, 100, vec![HALF, -HALF]));
        assert_eq!(listen(&mut mixer, 4), [(0.5, 0.5), (-0.5, -0.5), (0., 0.), (0., 0.)]);
        assert_eq!(mixer.voice_count(), 0);
    }

    #[test]
    fn stereo_and_volume() {
        let mut mixer = Mixer::new(100, 0.5, 1.);
        mixer.play(constant(2, 100, vec![HALF, -HALF]));
        assert_eq!(listen(&mut mixer, 1), [(0.25, -0.25)]);
    }

    #[test]
    fn volumes_change_while_something_plays() {
        let mut mixer = Mixer::new(100, 1., 1.);
        mixer.play_loop(1, constant(1, 100, vec![HALF; 10]));
        assert_eq!(listen(&mut mixer, 5), [(0.5, 0.5); 5]);
        mixer.set_volumes(0., 1.);
        // it goes down evenly, and then stays there
        let left: Vec<f32> = listen(&mut mixer, 5).iter().map(|s| s.0).collect();
        assert!((1..5).all(|i| left[i] < left[i - 1]), "{left:?}");
        assert_eq!(listen(&mut mixer, 5), [(0., 0.); 5]);
        // the sound has gone on unheard
        assert_eq!(mixer.voice_count(), 1);
        mixer.set_volumes(1., 1.);
        listen(&mut mixer, 5);
        assert_eq!(listen(&mut mixer, 5), [(0.5, 0.5); 5]);

        // music has a volume of its own
        let track = mixer.add_track(1, 100);
        mixer.feed(track, &[HALF; 2000]);
        mixer.end_loop(1);
        mixer.set_music(Some(track));
        listen(&mut mixer, 600);
        mixer.set_volumes(1., 0.5);
        listen(&mut mixer, 5);
        assert_eq!(listen(&mut mixer, 5), [(0.25, 0.25); 5]);
    }

    #[test]
    fn sounds_add_up() {
        let mut mixer = Mixer::new(100, 1., 1.);
        mixer.play(constant(1, 100, vec![HALF; 10]));
        mixer.play(constant(1, 100, vec![HALF / 2; 10]));
        assert_eq!(listen(&mut mixer, 1), [(0.75, 0.75)]);
    }

    #[test]
    fn other_rates_are_stretched() {
        let mut mixer = Mixer::new(200, 1., 1.);
        mixer.play(constant(1, 100, vec![0, HALF, HALF]));
        let left: Vec<f32> = listen(&mut mixer, 6).iter().map(|s| s.0).collect();
        assert_eq!(left, [0., 0.25, 0.5, 0.5, 0.5, 0.25]);
    }

    #[test]
    fn a_loop_repeats_and_fades_out() {
        let mut mixer = Mixer::new(100, 1., 1.);
        mixer.play_loop(7, constant(1, 100, vec![HALF; 3]));
        assert!(listen(&mut mixer, 100).iter().all(|s| s.0 == 0.5));
        mixer.end_loop(7);
        let end: Vec<f32> = listen(&mut mixer, 500).iter().map(|s| s.0).collect();
        assert!(end.windows(2).all(|w| w[1] <= w[0]), "only quieter");
        // three and a half seconds, as in the game
        assert!(end[200] > 0. && end[425] == 0.);
        assert_eq!(mixer.voice_count(), 0);
    }

    #[test]
    fn a_loop_moves_away() {
        let mut mixer = Mixer::new(100, 1., 1.);
        mixer.play_loop(7, constant(1, 100, vec![HALF; 3]));
        listen(&mut mixer, 5);
        mixer.set_loop_volume(7, 0.);
        let sliding: Vec<f32> = listen(&mut mixer, 4).iter().map(|s| s.0).collect();
        assert_eq!(sliding, [0.5, 0.375, 0.25, 0.125]);
        assert_eq!(listen(&mut mixer, 1), [(0., 0.)]);
        assert_eq!(mixer.voice_count(), 1, "it may come back");
    }

    #[test]
    fn the_steps_of_fading() {
        let mut out = Fade::at(0, Direction::Out);
        let mut levels = Vec::new();
        for _ in 0..6 {
            out.step();
            levels.push(out.level);
        }
        assert_eq!(levels, [-20, -50, -95, -162, -263, -414]);
        let mut fade_in = Fade::at(SILENCE, Direction::In);
        let steps = (1..).find(|_| {
            fade_in.step();
            fade_in.level == 0
        });
        assert_eq!((steps, fade_in.direction), (Some(8), Direction::Still));
    }

    #[test]
    fn music_goes_on_where_it_stopped() {
        let mut mixer = Mixer::new(100, 1., 1.);
        let (first, second) = (mixer.add_track(1, 100), mixer.add_track(1, 100));
        let climbing: Vec<i16> = (0..3000).map(|i| i * 10).collect();
        mixer.feed(first, &climbing);
        mixer.feed(second, &[HALF; 3000]);
        mixer.set_music(Some(first));
        let start = listen(&mut mixer, 400);
        assert!(start[0].0 == 0. && (start[399].0 - 3990. / FULL_SCALE).abs() < 1e-4);

        mixer.set_music(Some(second));
        assert_eq!(mixer.playing_tracks().len(), 2, "one fades out, one in");
        listen(&mut mixer, 500);
        assert_eq!(mixer.playing_tracks().iter().map(|t| t.0).collect::<Vec<_>>(), [second]);
        let heard = 3000 - mixer.tracks[first].waiting.len();
        assert!((700..900).contains(&heard), "{heard}: it stops when it can't be heard");

        listen(&mut mixer, 500);
        mixer.set_music(Some(first));
        assert_eq!(3000 - mixer.tracks[first].waiting.len(), heard);
        // by then the other one can't be heard any more
        let (now, expected) = (listen(&mut mixer, 500)[499].0, (heard + 499) as f32 * 10. / FULL_SCALE);
        assert!((now - expected).abs() < 1e-3, "{now}, not {expected}");
    }

    #[test]
    fn late_music_is_silence() {
        let mut mixer = Mixer::new(100, 1., 1.);
        let track = mixer.add_track(2, 100);
        mixer.set_music(Some(track));
        assert_eq!(listen(&mut mixer, 300)[299], (0., 0.));
        mixer.feed(track, &[HALF; 40]);
        assert_eq!(listen(&mut mixer, 10)[9], (0.5, 0.5));
    }

    #[test]
    fn too_many_sounds() {
        let mut mixer = Mixer::new(100, 1., 1.);
        for _ in 0..100 {
            mixer.play(constant(1, 100, vec![1; 10]));
        }
        assert_eq!(mixer.voice_count(), MAX_VOICES);
        mixer.play(constant(1, 100, Vec::new()));
        listen(&mut mixer, 20);
        assert_eq!(mixer.voice_count(), 0);
    }
}
