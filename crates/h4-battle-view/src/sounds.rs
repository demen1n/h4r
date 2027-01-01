//! What is heard in a battle: the cues of the playback as names of sounds.
//!
//! The names are put together as the game does it (`decomp/sound.md`): the creature or the
//! kind of hero and the action, or the spell. A sound that isn't there is replaced as in the
//! game: a hero's by the mage's, a spell's by that of a curse.

use h4_audio::{Audio, LoopId};
use h4_rules::battle::state::{BattleState, BattleUnit, UnitId, UnitKind};
use h4_rules::creatures;
use h4_rules::spells;

use crate::playback::Cue;

/// The creature whose sounds a hero without its own makes (`210be0`).
const MAGE: usize = 0x23;
/// The spell heard instead of one without a sound (`211030`).
const CURSE: usize = 0x17;
/// The game asks for `spell.fireball`, but its file has a space in the name, so by the rule
/// above a fireball would curse. We play the sound that was made for it.
const FIREBALL: (u8, &str) = (0x2b, "fire ball");

/// Plays the cues of one battle.
pub(crate) struct BattleSounds {
    /// The steps or wings of whoever is moving.
    moving: Option<LoopId>,
    /// Whose castle it is: `life`, `order`… Empty without one.
    castle: String,
}

impl BattleSounds {
    pub(crate) fn of_castle(castle: &str) -> BattleSounds {
        BattleSounds { moving: None, castle: castle.into() }
    }

    pub(crate) fn play(&mut self, cues: Vec<Cue>, battle: &BattleState, audio: &mut Audio) {
        for cue in cues {
            match cue {
                Cue::Action(unit, action) => {
                    if let Some(names) = names_for(battle, unit, action) {
                        audio.play(names);
                    }
                }
                Cue::Spell(spell) => audio.play(of_spell(spell)),
                Cue::WalkBegins(unit) => {
                    self.stop(audio);
                    self.moving = names_for(battle, unit, "walk").map(|names| audio.play_loop(names));
                }
                Cue::WalkEnds => self.stop(audio),
                // Closing sounds like opening (`1c0090`).
                Cue::GateMoves => audio.play(self.of_gate("open")),
                Cue::GateStruck(broken) => audio.play(self.of_gate(if broken { "die" } else { "flinch" })),
            }
        }
    }

    fn of_gate(&self, action: &str) -> Vec<String> {
        vec![format!("castle.{}.{action}", self.castle)]
    }

    fn stop(&mut self, audio: &mut Audio) {
        if let Some(id) = self.moving.take() {
            audio.end_loop(id);
        }
    }
}

fn names_for(battle: &BattleState, unit: UnitId, action: &str) -> Option<Vec<String>> {
    of_unit(battle.unit(unit)?, action)
}

/// The sounds of a unit's action, the best one first.
pub fn of_unit(unit: &BattleUnit, action: &str) -> Option<Vec<String>> {
    // the heroes' sounds are named as their models
    let own = format!("{}.{action}", unit.model_name().ok()?);
    Some(match unit.kind {
        UnitKind::Hero { .. } => vec![own, format!("{}.{action}", creatures::KEYWORDS[MAGE])],
        UnitKind::Creature { .. } => vec![own],
    })
}

/// The sounds of a spell or an effect, the best one first.
pub fn of_spell(spell: u8) -> Vec<String> {
    let curse = spells::KEYWORDS[CURSE];
    let own = match spell {
        spell if spell == FIREBALL.0 => FIREBALL.1,
        _ => spells::KEYWORDS.get(usize::from(spell)).copied().unwrap_or(curse),
    };
    [own, curse].map(|keyword| format!("spell.{keyword}")).into()
}

#[cfg(test)]
mod tests {
    use h4_formats::archive::{data_dir, Resources};

    use super::*;

    #[test]
    fn who_stands_in() {
        assert_eq!(creatures::KEYWORDS[MAGE], "mage");
        assert_eq!(of_spell(0x2b), ["spell.fire ball", "spell.curse"]);
        assert_eq!(of_spell(10), ["spell.bless", "spell.curse"]);
        assert_eq!(of_spell(255), ["spell.curse", "spell.curse"]);
    }

    /// The names are right if nearly everything is found under them. Skipped without the game.
    #[test]
    fn the_game_has_these_sounds() {
        let dir = data_dir(None);
        if !dir.is_dir() {
            println!("skipped: no game data at {}", dir.display());
            return;
        }
        let res = Resources::open(dir).unwrap();
        let missing = |names: Vec<String>| -> Vec<String> {
            names.into_iter().filter(|n| res.entry(&format!("sound.{n}.h4d")).is_none()).collect()
        };
        for action in ["melee", "die", "flinch"] {
            let names = creatures::KEYWORDS.iter().map(|keyword| format!("{keyword}.{action}")).collect();
            assert_eq!(missing(names), Vec::<String>::new());
        }
        for castle in ["life", "order", "death", "chaos", "nature", "might"] {
            let sounds = BattleSounds::of_castle(castle);
            let names = ["open", "die", "flinch"].into_iter().flat_map(|action| sounds.of_gate(action)).collect();
            assert_eq!(missing(names), Vec::<String>::new());
        }
        let walks = missing(creatures::KEYWORDS.iter().map(|keyword| format!("{keyword}.walk")).collect());
        let spells = missing((0..spells::KEYWORDS.len() as u8).map(|spell| of_spell(spell).swap_remove(0)).collect());
        println!("no walk: {walks:?}\n{} spells and effects without a sound: {spells:?}", spells.len());
    }
}
