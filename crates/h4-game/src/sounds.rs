//! What is heard on the map: steps, small sounds of what happens, and the music.
//!
//! The rules and [`Play`] know nothing of this. Every frame [`GameSounds::update`] looks at
//! what is going on ([`Scene`]) and works out what should be heard; only things that leave no
//! trace, like picking something up, are told by `Play` as a [`MapSound`]. Battles bring
//! their sounds themselves (`h4_battle_view::sounds`), here is only their music.
//!
//! Which sound and which music belongs where was read from the exe, see `decomp/sound.md`.

use h4_audio::{Audio, LoopId};
use h4_rules::creatures::KEYWORDS;
use h4_rules::marketplace::Market;
use h4_rules::objects::VisitEvent;
use h4_state::army::{Army, ArmyId, BonusSource};
use h4_state::map::{Content, Passage};
use h4_state::GameState;
use macroquad::rand::gen_range;

use crate::hire_window::{Offer, Told};
use crate::market_window::Counter;
use crate::windows::Window;

/// The music of the kinds of ground that have one, in the exe's order (`3a4a70`).
const GROUND_MUSIC: [&str; 9] =
    ["water", "grass", "rough", "swamp", "volcanic", "snow", "sand", "dirt", "subterranean"];
/// Which of them goes for each terrain of the map (`4842b0`): a river sounds like water, lava
/// like volcanic land, ice like snow; of the magic lands two like volcanic, five like grass.
const MUSIC_OF_TERRAIN: [usize; 19] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 4, 5, 1, 1, 1, 4, 4, 1, 1];
/// By town type (`h4_rules::creatures::TOWN_TYPES`; `4aaea0`).
const TOWN_MUSIC: [&str; 6] = ["life", "order", "death", "chaos", "nature", "might"];
/// Pieces for battles (`22b220`).
const BATTLE_MUSIC: u32 = 6;

/// Something that has just happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapSound {
    /// Materials were picked up.
    PickUp,
    /// An artifact was found.
    Treasure,
    /// A mine or another place belongs to the player now.
    Flag,
    /// A shrine told its spell.
    Shrine,
    /// A town has a new building.
    Built,
    /// An army goes into a passage and comes out of it.
    Vanish,
    Appear,
}

impl MapSound {
    /// What a visit of a person's army sounds like. The game plays a sound only for piles and
    /// mines; an artifact and a shrine have windows with a melody there, here just a line of
    /// text, so the melody comes without silencing the music.
    pub fn of_visit(events: &[VisitEvent]) -> Vec<MapSound> {
        // in this order at the same moment (`323c10`)
        if events.iter().any(|event| matches!(event, VisitEvent::Carried { .. })) {
            return vec![MapSound::Vanish, MapSound::Appear];
        }
        let all = events.iter().filter_map(|event| match event {
            VisitEvent::Found { .. } => Some(MapSound::Treasure),
            VisitEvent::SpellLearned { .. } | VisitEvent::NobodyLearns { spell: Some(_) } => Some(MapSound::Shrine),
            VisitEvent::Captured { .. } => Some(MapSound::Flag),
            VisitEvent::Received { .. } => Some(MapSound::PickUp),
            _ => None,
        });
        // only the most important of them
        let first = all.min_by_key(|sound| match sound {
            MapSound::Treasure => 0,
            MapSound::Shrine => 1,
            MapSound::Flag => 2,
            _ => 3,
        });
        first.into_iter().collect()
    }
}

/// What an open window means for the ear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSound {
    /// The music of a town of this type.
    Town(usize),
    /// A short melody as it opens, without other music (`102660`).
    Melody(&'static str),
}

impl WindowSound {
    /// `None`: whatever was heard goes on.
    pub fn of(window: Window, state: &GameState) -> Option<WindowSound> {
        let town = |object| match &state.object(object)?.content {
            Content::Town(town) => Some(WindowSound::Town(town.town_type)),
            _ => None,
        };
        // a dwelling of the map has a melody, those of a town go on with its music
        let hiring = |object| town(object).or(Some(WindowSound::Melody("recruit")));
        match window {
            Window::Town { town: id, .. } | Window::Buildings { town: id } | Window::Guild { town: id, .. } | Window::Tavern { town: id, .. } => town(id),
            Window::Troops { town: id, .. } | Window::HireAll { town: id, .. } => town(id),
            // the same melody as in the window before it, if there was one
            Window::Notice { object, told: Told::Place(_), .. } | Window::Academy { object, .. } | Window::Place { object, .. } => {
                place_melody(&state.object(object)?.content).map(WindowSound::Melody)
            }
            Window::Hire(Offer { object, .. }) | Window::Notice { object, .. } => hiring(object),
            // the game's numbers of these melodies are mixed up: a shipyard has got that of the shrine
            Window::Shipyard { object, .. } => town(object).or(Some(WindowSound::Melody("shrine"))),
            // a bottle sounds like a sign, whose melody is mixed up with that of a shipyard (`6d730`)
            Window::SeaFind { is_letter } => Some(WindowSound::Melody(if is_letter { "shipyard" } else { "treasure" })),
            // only a trading post has a melody (`73ca0`)
            Window::Market(Counter { market: Market::TradingPost, .. }) => Some(WindowSound::Melody("marketplace")),
            Window::Market(Counter { town: id, .. }) => town(id?),
            Window::Vortex { .. } => Some(WindowSound::Melody("mana")),
            Window::Chest { .. } => Some(WindowSound::Melody("treasure_chest")),
            // the ferry asks for the melody of the shrine by mistake (`3fbe0`)
            Window::Passage { object, .. } => match &state.object(object)?.content {
                Content::Passage { passage: Passage::Ferry, .. } => Some(WindowSound::Melody("shrine")),
                _ => Some(WindowSound::Melody("portal")),
            },
            Window::Bank { .. } => Some(WindowSound::Melody("creature_bank")),
            Window::Gem { .. } => Some(WindowSound::Melody("power_up")),
            Window::Altar { .. } => Some(WindowSound::Melody("university")),
            Window::School { .. } => Some(WindowSound::Melody("military")),
            Window::Skill { .. } => Some(WindowSound::Melody("level_up")),
            Window::Army(_) | Window::FullArmy(_) | Window::Garrison { .. } | Window::Book { .. } | Window::Heal { .. } | Window::End { .. } => None,
            Window::Offers { .. } | Window::EnemyRuns { .. } => None,
        }
    }
}

/// The melody of a place of the map that tells something (the numbers at the calls of `102660`).
fn place_melody(content: &Content) -> Option<&'static str> {
    Some(match content {
        Content::Academy(_) => "university",
        Content::KnowledgeTree { .. } => "experience",
        Content::ManaWell { .. } | Content::ManaVortex { .. } => "mana",
        Content::Bonus(BonusSource::Temple { .. }) => "morale",
        Content::Bonus(BonusSource::Pathfinders { .. }) => "power_up",
        _ => return None,
    })
}

/// What is going on now.
pub struct Scene<'a> {
    pub in_battle: bool,
    /// Computer players move.
    pub others_move: bool,
    pub window: Option<WindowSound>,
    /// The ground under the selected army.
    pub terrain: Option<u8>,
    /// The army that is seen walking.
    pub walker: Option<Walker<'a>>,
}

pub struct Walker<'a> {
    pub id: ArmyId,
    pub army: &'a Army,
    pub at_sea: bool,
    /// How far from the middle of the screen it is, in cells.
    pub distance: f32,
}

/// Nothing on the map is heard from farther away, in cells (`103c80`).
const EARSHOT: f32 = 12.;

/// How loud something on the map is, in hundredths of a decibel (`103c80`).
fn level_at(distance: f32) -> i32 {
    let far = (distance / EARSHOT).min(1.);
    (-10_000. * far * far) as i32
}

/// The sound of an army that walks. Without one it is still remembered who walks.
struct Steps {
    who: ArmyId,
    sound: Option<LoopId>,
    level: i32,
}

#[derive(Default)]
pub struct GameSounds {
    walking: Option<Steps>,
    window: Option<WindowSound>,
    /// The piece for the battle under way.
    battle: Option<u32>,
    /// The music of the ground, going on while nobody is selected.
    ground: Option<usize>,
}

impl GameSounds {
    pub fn update(&mut self, scene: &Scene, happened: Vec<MapSound>, audio: &mut Audio) {
        self.steps(scene.walker.as_ref(), audio);
        for sound in happened {
            audio.play(vec![name_of(sound)]);
        }
        if scene.window != self.window {
            self.window = scene.window;
            if let Some(WindowSound::Melody(name)) = scene.window {
                audio.play(vec![format!("dialogue.{name}")]);
            }
        }
        let music = self.music(scene, || gen_range(1, BATTLE_MUSIC + 1));
        audio.set_music(music.as_deref());
    }

    /// The steps of whoever walks, repeated all the way (`1459d0`).
    fn steps(&mut self, walker: Option<&Walker>, audio: &mut Audio) {
        if self.walking.as_ref().map(|steps| steps.who) != walker.map(|w| w.id) {
            if let Some(old) = self.walking.take().and_then(|steps| steps.sound) {
                audio.end_loop(old);
            }
            self.walking = walker.map(|w| {
                let sound = steps_of(w.army, w.at_sea).map(|name| audio.play_loop(vec![name]));
                Steps { who: w.id, sound, level: 0 }
            });
        }
        if let (Some(Steps { sound: Some(sound), level, .. }), Some(walker)) = (&mut self.walking, walker) {
            let now = level_at(walker.distance);
            if now != *level {
                *level = now;
                audio.set_loop_level(*sound, now);
            }
        }
    }

    /// `any_battle` picks a piece when a battle begins. The game asks its global generator;
    /// here that one decides the rules, and turning the sound off mustn't change a game.
    fn music(&mut self, scene: &Scene, any_battle: impl Fn() -> u32) -> Option<String> {
        if let Some(terrain) = scene.terrain {
            self.ground = MUSIC_OF_TERRAIN.get(usize::from(terrain)).copied().or(self.ground);
        }
        self.battle = scene.in_battle.then(|| self.battle.unwrap_or_else(any_battle));
        if let Some(number) = self.battle {
            return Some(format!("combat.music.{number}"));
        }
        match scene.window {
            Some(WindowSound::Town(town)) => return TOWN_MUSIC.get(town).map(|name| format!("town.{name}")),
            Some(WindowSound::Melody(_)) => return None,
            None => {}
        }
        if scene.others_move {
            return Some("end_turn".into());
        }
        self.ground.map(|ground| format!("terrain.{}", GROUND_MUSIC[ground]))
    }
}

fn name_of(sound: MapSound) -> String {
    match sound {
        // one of six, by chance (`391890`)
        MapSound::PickUp => format!("miscellaneous.pick_up.{:02}", gen_range(1, 7)),
        MapSound::Flag => "miscellaneous.flag_mine".into(),
        MapSound::Built => "miscellaneous.town_build".into(),
        MapSound::Vanish => "miscellaneous.teleport_out".into(),
        MapSound::Appear => "miscellaneous.teleport_in".into(),
        MapSound::Treasure => "dialogue.treasure".into(),
        // The game really plays this one: in its list of melodies the signpost, the shipyard and
        // the shrine have got each other's places (`6b450`).
        MapSound::Shrine => "dialogue.sign".into(),
    }
}

/// The sound of an army walking: that of its ship, or of its leader, who is seen too. All heroes
/// ride.
fn steps_of(army: &Army, at_sea: bool) -> Option<String> {
    if at_sea {
        return Some("hero ship.walk".into());
    }
    if army.heroes().any(|h| !h.dead) {
        return Some("hero horse.walk".into());
    }
    KEYWORDS.get(army.stacks().next()?.creature).map(|keyword| format!("{keyword}.walk"))
}

#[cfg(test)]
mod tests {
    use h4_formats::archive::{data_dir, Resources};
    use h4_state::army::Stack;

    use super::*;

    const QUIET: Scene = Scene { in_battle: false, others_move: false, window: None, terrain: None, walker: None };

    #[test]
    fn music_follows_what_goes_on() {
        let mut sounds = GameSounds::default();
        let mut music = |scene| sounds.music(&scene, || 4);
        assert_eq!(music(QUIET), None);
        assert_eq!(music(Scene { terrain: Some(5), ..QUIET }).as_deref(), Some("terrain.snow"));
        assert_eq!(music(QUIET).as_deref(), Some("terrain.snow"), "nobody selected");
        assert_eq!(music(Scene { terrain: Some(10), ..QUIET }).as_deref(), Some("terrain.volcanic"), "lava");
        assert_eq!(music(Scene { window: Some(WindowSound::Town(2)), ..QUIET }).as_deref(), Some("town.death"));
        assert_eq!(music(Scene { window: Some(WindowSound::Melody("tavern")), ..QUIET }), None);
        assert_eq!(music(Scene { others_move: true, ..QUIET }).as_deref(), Some("end_turn"));
        assert_eq!(music(Scene { in_battle: true, others_move: true, ..QUIET }).as_deref(), Some("combat.music.4"));
        assert_eq!(music(QUIET).as_deref(), Some("terrain.volcanic"));
    }

    #[test]
    fn a_battle_keeps_its_piece() {
        let mut sounds = GameSounds::default();
        let battle = Scene { in_battle: true, ..QUIET };
        assert_eq!(sounds.music(&battle, || 2).as_deref(), Some("combat.music.2"));
        assert_eq!(sounds.music(&battle, || 5).as_deref(), Some("combat.music.2"));
        sounds.music(&QUIET, || 5);
        assert_eq!(sounds.music(&battle, || 5).as_deref(), Some("combat.music.5"));
    }

    #[test]
    fn far_steps_are_not_heard() {
        assert_eq!([0., 6., 12., 40.].map(level_at), [0, -2500, -10_000, -10_000]);
    }

    #[test]
    fn steps_of_an_army() {
        let wolves = KEYWORDS.iter().position(|&k| k == "wolf").unwrap();
        assert_eq!(steps_of(&Army::of(&[Stack { creature: wolves, count: 3 }]), false).as_deref(), Some("wolf.walk"));
        assert_eq!(steps_of(&Army::of(&[]), false), None);
    }

    #[test]
    fn a_visit_makes_one_sound() {
        let (gold, ring) = (VisitEvent::Received { material: 0, amount: 1 }, VisitEvent::Found { artifact: 1, hero_slot: 0 });
        assert_eq!(MapSound::of_visit(&[VisitEvent::NeedsHero, gold.clone()]), [MapSound::PickUp]);
        assert_eq!(MapSound::of_visit(&[gold, ring]), [MapSound::Treasure]);
        assert_eq!(MapSound::of_visit(&[VisitEvent::Nothing]), []);
    }

    /// Every name used here is in the archives. Skipped without the game.
    #[test]
    fn the_game_has_these_sounds() {
        let dir = data_dir(None);
        if !dir.is_dir() {
            println!("skipped: no game data at {}", dir.display());
            return;
        }
        let res = Resources::open(dir).unwrap();
        let melodies =
            ["experience", "morale", "recruit", "mana", "treasure_chest", "creature_bank", "power_up", "university", "military", "level_up", "portal", "shrine"];
        let mut names: Vec<String> = vec!["hero horse.walk".into(), "hero ship.walk".into(), "end_turn".into()];
        names.extend((1..=BATTLE_MUSIC).map(|n| format!("combat.music.{n}")));
        names.extend(GROUND_MUSIC.map(|name| format!("terrain.{name}")));
        names.extend(TOWN_MUSIC.map(|name| format!("town.{name}")));
        names.extend((1..=6).map(|n| format!("miscellaneous.pick_up.{n:02}")));
        names.extend([MapSound::Flag, MapSound::Built, MapSound::Shrine, MapSound::Treasure, MapSound::Vanish, MapSound::Appear].map(name_of));
        names.extend(melodies.map(|name| format!("dialogue.{name}")));
        for name in names {
            assert!(res.entry(&format!("sound.{name}.h4d")).is_some(), "{name}");
        }
    }
}
