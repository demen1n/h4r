//! What a person chooses in the window of settings, and the small file it is kept in.
//!
//! Every setting is a number with a [`Key`]; a switch is 1 or 0. All that is known about one -
//! its name in the file and in scripts, its limits, the variable of the environment that
//! overrides it - is a line of [`ABOUT`], so a new setting begins there. The window is
//! [`crate::settings_window`]; what the game's own has is in `decomp/system_menu.md`.

use std::path::{Path, PathBuf};

use crate::saves;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    SoundVolume,
    MusicVolume,
    Mute,
    /// The computer plays all battles, and only their result is shown.
    QuickCombat,
    /// The way of an army is shown first, with arrows, and a second click sends it.
    ShowPath,
    /// How fast armies walk on screen, in percent: people's and the computer's.
    ArmySpeed,
    EnemySpeed,
    /// The same for what happens in a battle.
    CombatSpeed,
    /// The grid on the field of battle (key G there).
    CombatGrid,
}

/// At this speed the armies of the computer aren't seen walking, they are there at once.
pub const NOT_SHOWN: u32 = 800;

struct About {
    key: Key,
    name: &'static str,
    /// What it is without a file.
    usual: u32,
    least: u32,
    most: u32,
    /// The variable that overrides the file.
    variable: Option<&'static str>,
}

const SWITCH: u32 = 1;

const fn about(key: Key, name: &'static str, usual: u32, (least, most): (u32, u32), variable: Option<&'static str>) -> About {
    About { key, name, usual, least, most, variable }
}

/// In the order of [`Key`]. The names are those of the game where it has them (`3c9480`), and so
/// is what is usual - but the computer's armies walk faster here (there 200).
const ABOUT: [About; 9] = [
    about(Key::SoundVolume, "sound_volume", 100, (0, 100), Some("H4_SOUND_VOLUME")),
    about(Key::MusicVolume, "music_volume", 100, (0, 100), Some("H4_MUSIC_VOLUME")),
    about(Key::Mute, "mute", 0, (0, SWITCH), Some("H4_MUTE")),
    about(Key::QuickCombat, "quick_combat", 0, (0, SWITCH), Some("H4_AUTO_BATTLE")),
    about(Key::ShowPath, "show_move_path", 1, (0, SWITCH), Some("H4_SHOW_PATH")),
    about(Key::ArmySpeed, "army_speed", 150, (50, 800), Some("H4_WALK_SPEED")),
    about(Key::EnemySpeed, "enemy_speed", 600, (50, NOT_SHOWN), None),
    about(Key::CombatSpeed, "combat_speed", 150, (50, 800), None),
    about(Key::CombatGrid, "show_combat_grid", 0, (0, SWITCH), None),
];

impl Key {
    fn about(self) -> &'static About {
        &ABOUT[self as usize]
    }

    pub fn is_switch(self) -> bool {
        self.about().most == SWITCH
    }

    pub fn from_name(name: &str) -> Option<Key> {
        ABOUT.iter().find(|about| about.name == name).map(|about| about.key)
    }

    /// A value as it is written in the file and in scripts: a number, or `on` and `off`.
    pub fn parse(self, text: &str) -> Result<u32, String> {
        let About { name, least, most, .. } = self.about();
        if self.is_switch() {
            return match text {
                "on" | "1" => Ok(1),
                "off" | "0" => Ok(0),
                _ => Err(format!("{name} is \"on\" or \"off\", not {text:?}")),
            };
        }
        let value = text.parse().ok().filter(|value| (*least..=*most).contains(value));
        value.ok_or_else(|| format!("{name} is a number from {least} to {most}, not {text:?}"))
    }

    fn write(self, value: u32) -> String {
        match (self.is_switch(), value) {
            (false, number) => number.to_string(),
            (true, 0) => "off".into(),
            (true, _) => "on".into(),
        }
    }
}

/// The value of every setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings([u32; ABOUT.len()]);

impl Default for Settings {
    fn default() -> Settings {
        Settings(ABOUT.each_ref().map(|about| about.usual))
    }
}

impl Settings {
    pub fn get(&self, key: Key) -> u32 {
        self.0[key as usize]
    }

    pub fn is_on(&self, key: Key) -> bool {
        self.get(key) != 0
    }

    fn set(&mut self, key: Key, value: u32) {
        self.0[key as usize] = value;
    }

    /// A line for each: `name = value`.
    fn to_text(self) -> String {
        ABOUT.iter().map(|about| format!("{} = {}\n", about.name, about.key.write(self.get(about.key)))).collect()
    }

    /// Whatever can't be understood stays as usual, and is complained about: a file written by
    /// another version, or by hand, must not stop the game.
    fn from_text(text: &str) -> (Settings, Vec<String>) {
        let (mut settings, mut complaints) = (Settings::default(), Vec::new());
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let read = line.split_once('=').ok_or(format!("{line:?} is not \"name = value\"")).and_then(|(name, value)| {
                let key = Key::from_name(name.trim()).ok_or(format!("there is no setting {:?}", name.trim()))?;
                Ok((key, key.parse(value.trim())?))
            });
            match read {
                Ok((key, value)) => settings.set(key, value),
                Err(e) => complaints.push(e),
            }
        }
        (settings, complaints)
    }
}

/// The settings with the file they are kept in, and what overrides them.
pub struct Options {
    /// `None`: a script is running. It gets the usual settings and leaves a person's alone.
    file: Option<PathBuf>,
    /// As in the file.
    kept: Settings,
    /// Given by variables of the environment, for this run only; they never get into the file.
    forced: Vec<(Key, u32)>,
}

impl Options {
    /// Beside the folder with the saved games; `H4_SETTINGS` names another file. `unattended`: a
    /// script is running.
    pub fn usual(unattended: bool) -> Options {
        let chosen = std::env::var_os("H4_SETTINGS").filter(|v| !v.is_empty()).map(PathBuf::from);
        let file = chosen.or_else(|| (!unattended).then(|| saves::our_folder().join("settings.txt")));
        Options::new(file, |name| std::env::var(name).ok())
    }

    fn new(file: Option<PathBuf>, var: impl Fn(&str) -> Option<String>) -> Options {
        let kept = file.as_deref().map_or_else(Settings::default, read);
        Options { file, kept, forced: forced(var) }
    }

    /// Without a file and a word from the environment.
    #[cfg(test)]
    pub fn for_test() -> Options {
        Options::new(None, |_| None)
    }

    /// What holds now.
    pub fn now(&self) -> Settings {
        let mut now = self.kept;
        self.forced.iter().for_each(|&(key, value)| now.set(key, value));
        now
    }

    /// A variable has decided it: the window can't change it.
    pub fn is_forced(&self, key: Key) -> bool {
        self.forced.iter().any(|&(forced, _)| forced == key)
    }

    /// It holds at once, but is only kept after [`Self::write`].
    pub fn set(&mut self, key: Key, value: u32) {
        if self.is_forced(key) {
            log::warn!("{} is set by {} now", key.about().name, key.about().variable.unwrap_or("another variable"));
        } else {
            self.kept.set(key, value);
        }
    }

    /// What [`Self::back_to`] can return to.
    pub fn kept(&self) -> Settings {
        self.kept
    }

    pub fn back_to(&mut self, before: Settings) {
        self.kept = before;
    }

    /// Write the file, beside its place first: a failure halfway leaves the old one.
    pub fn write(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let failed = |e: std::io::Error| format!("{}: {e}", file.display());
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        let part = file.with_extension("part");
        std::fs::write(&part, self.kept.to_text()).map_err(failed)?;
        std::fs::rename(&part, file).map_err(failed)
    }

    /// The grid is switched during a battle, and kept at once. `grid`: whether the battle on
    /// screen has one now, if there is a battle.
    pub fn keep_grid(&mut self, grid: Option<bool>) {
        let Some(grid) = grid.filter(|&grid| grid != self.now().is_on(Key::CombatGrid)) else { return };
        self.set(Key::CombatGrid, grid.into());
        if let Err(e) = self.write() {
            log::warn!("settings not saved: {e}");
        }
    }

    pub fn volumes(&self) -> h4_audio::Settings {
        let now = self.now();
        if now.is_on(Key::Mute) {
            return h4_audio::Settings::SILENT;
        }
        h4_audio::Settings::from_percent(now.get(Key::SoundVolume), now.get(Key::MusicVolume))
    }
}

fn read(file: &Path) -> Settings {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) => {
            // the first time there is none
            log::info!("settings as usual: {}: {e}", file.display());
            return Settings::default();
        }
    };
    let (settings, complaints) = Settings::from_text(&String::from_utf8_lossy(&bytes));
    complaints.iter().for_each(|e| log::warn!("{}: {e}", file.display()));
    settings
}

/// What the variables say. They are for trying things out, so their numbers may go beyond what
/// the window offers.
fn forced(var: impl Fn(&str) -> Option<String>) -> Vec<(Key, u32)> {
    let mut forced = Vec::new();
    for about in &ABOUT {
        let Some((name, text)) = about.variable.and_then(|name| Some((name, var(name)?))) else { continue };
        if about.key.is_switch() {
            forced.push((about.key, u32::from(text != "0")));
            continue;
        }
        match text.trim().trim_end_matches('%').parse::<u32>() {
            Ok(volume) if about.most == 100 => forced.push((about.key, volume.min(100))),
            Ok(speed) => {
                // whoever wants to wait less for armies wants it for the computer's too
                let speed = speed.clamp(1, 100_000);
                forced.extend([(about.key, speed), (Key::EnemySpeed, 4 * speed)]);
            }
            Err(_) => log::warn!("{name}: a number is expected, not {text:?}"),
        }
    }
    forced
}

/// The steps of the bars for speeds (`2ec7e0`): every second one doubles the speed.
pub const SPEED_STEPS: (i32, i32) = (-2, 6);

pub fn speed_of_step(step: i32) -> u32 {
    (100. * 2f64.powf(f64::from(step) / 2.)).round() as u32
}

/// The step nearest to a speed (`2ebba0`).
pub fn step_of_speed(percent: u32) -> i32 {
    let step = (2. * (f64::from(percent.max(1)) / 100.).log2()).round() as i32;
    step.clamp(SPEED_STEPS.0, SPEED_STEPS.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("h4-settings-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder.join("settings.txt")
    }

    fn vars<'a>(vars: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| vars.iter().find(|v| v.0 == name).map(|v| v.1.into())
    }

    #[test]
    fn the_table_is_in_order() {
        for (i, about) in ABOUT.iter().enumerate() {
            assert_eq!(about.key as usize, i, "{}", about.name);
            assert!((about.least..=about.most).contains(&about.usual), "{}", about.name);
            assert_eq!(Key::from_name(about.name), Some(about.key));
        }
    }

    #[test]
    fn what_is_written_is_read_again() {
        let file = file("write");
        let mut options = Options::new(Some(file.clone()), vars(&[]));
        assert_eq!(options.now(), Settings::default(), "there is no file yet");
        options.set(Key::MusicVolume, 30);
        options.set(Key::QuickCombat, 1);
        options.write().unwrap();
        let again = Options::new(Some(file.clone()), vars(&[])).now();
        assert_eq!(again, options.now());
        assert_eq!((again.get(Key::MusicVolume), again.is_on(Key::QuickCombat)), (30, true));
        assert!(!file.with_extension("part").exists());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_damaged_file_spoils_only_itself() {
        let text = "# by hand\n\nmusic_volume = 30\nsound_volume=900\nmute = perhaps\nweather = rain\n}{\nshow_move_path = off";
        let (settings, complaints) = Settings::from_text(text);
        assert_eq!(complaints.len(), 4, "{complaints:?}");
        let mut expected = Settings::default();
        expected.set(Key::MusicVolume, 30);
        expected.set(Key::ShowPath, 0);
        assert_eq!(settings, expected);

        // not even a text
        let file = file("damaged");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, [0, 255, 200, b'\n', 7]).unwrap();
        assert_eq!(read(&file), Settings::default());
        // and a folder in its place
        assert_eq!(read(file.parent().unwrap()), Settings::default());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn variables_win_and_are_not_kept() {
        let file = file("forced");
        let mut options = Options::new(Some(file.clone()), vars(&[("H4_MUTE", "1"), ("H4_MUSIC_VOLUME", "900%"), ("H4_WALK_SPEED", "1000"), ("H4_SHOW_PATH", "0"), ("H4_SOUND_VOLUME", "loud")]));
        let now = options.now();
        assert_eq!([Key::MusicVolume, Key::SoundVolume, Key::ArmySpeed, Key::EnemySpeed].map(|key| now.get(key)), [100, 100, 1000, 4000]);
        assert!(now.is_on(Key::Mute) && !now.is_on(Key::ShowPath) && !now.is_on(Key::QuickCombat));
        assert_eq!(options.volumes(), h4_audio::Settings::SILENT);
        options.set(Key::Mute, 0);
        options.set(Key::CombatSpeed, 200);
        assert!(options.now().is_on(Key::Mute));
        options.write().unwrap();
        let mut expected = Settings::default();
        expected.set(Key::CombatSpeed, 200);
        assert_eq!(read(&file), expected);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn the_grid_is_kept_when_it_is_switched() {
        let mut options = Options::for_test();
        for (grid, kept) in [(None, false), (Some(true), true), (None, true), (Some(false), false)] {
            options.keep_grid(grid);
            assert_eq!(options.now().is_on(Key::CombatGrid), kept);
        }
    }

    #[test]
    fn steps_of_speeds() {
        let speeds: Vec<u32> = (SPEED_STEPS.0..=SPEED_STEPS.1).map(speed_of_step).collect();
        assert_eq!(speeds, [50, 71, 100, 141, 200, 283, 400, 566, 800]);
        assert!((SPEED_STEPS.0..=SPEED_STEPS.1).all(|step| step_of_speed(speed_of_step(step)) == step));
        assert_eq!([0, 150, 200, 600, 100_000].map(step_of_speed), [-2, 1, 2, 5, 6]);
    }
}
