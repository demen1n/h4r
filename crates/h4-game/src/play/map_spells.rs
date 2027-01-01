//! A person casts a spell on the map (`h4_rules::map_magic`): from the open book at once, or
//! after choosing a wounded hero in a window, or an enemy army on the map.

use h4_rules::magic;
use h4_rules::map_magic::{self, Asks, Done, Refusal, Target};
use h4_rules::tables::Tables;
use h4_state::army::{ArmyId, Slot};
use h4_state::GameState;

use super::{state_pos, view_pos, Play};
use crate::eyes::Eyes;
use crate::windows::{describe, Window, WindowOrder};
use crate::world::Pos;

/// A spell that waits for a click on an army.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aiming {
    army: ArmyId,
    slot: usize,
    spell: u8,
}

/// What the rules say, as far as the person at the screen knows: that somebody unseen could be
/// a target must not show.
pub fn can_cast(state: &GameState, tables: &Tables, eyes: &Eyes, (army, slot): (ArmyId, usize), spell: u8) -> Result<Asks, Refusal> {
    let asks = map_magic::can_cast(state, army, slot, spell, tables)?;
    let Asks::Army(armies) = asks else { return Ok(asks) };
    let seen = |id: &ArmyId| state.army(*id).is_some_and(|a| eyes.see(state, a, a.at));
    let armies: Vec<ArmyId> = armies.into_iter().filter(seen).collect();
    if armies.is_empty() { Err(Refusal::NobodyNear) } else { Ok(Asks::Army(armies)) }
}

impl Play {
    /// A spell of the open book was clicked.
    pub(super) fn choose_spell(&mut self, army: ArmyId, slot: usize, spell: u8) -> Result<(), String> {
        let asks = can_cast(&self.state, &self.tables, &self.eyes, (army, slot), spell);
        match asks.map_err(|e| format!("{}: {e}", self.spell_name(spell)))? {
            Asks::Nothing => self.cast(army, slot, spell, Target::Nothing),
            // only one is wounded: the game doesn't ask either
            Asks::Hero(heroes) if heroes.len() == 1 => self.cast(army, slot, spell, Target::Hero(heroes[0])),
            Asks::Hero(_) => {
                self.window = Some(Window::Heal { army, slot, spell });
                Ok(())
            }
            Asks::Army(_) => {
                self.window = None;
                self.aiming = Some(Aiming { army, slot, spell });
                self.message = format!("{}: click on an enemy army (Esc: don't cast)", self.spell_name(spell));
                Ok(())
            }
        }
    }

    /// Cast a spell and tell what it did.
    pub(super) fn cast(&mut self, army: ArmyId, slot: usize, spell: u8, target: Target) -> Result<(), String> {
        let done = map_magic::cast(&mut self.state, (army, slot), spell, target, &self.tables, &mut self.rng);
        let done = done.map_err(|e| format!("{}: {e}", self.spell_name(spell)))?;
        self.window = None;
        self.route = None;
        let what = match done {
            Done::Healed(heroes) if heroes.is_empty() => "nobody is healed".into(),
            Done::Healed(heroes) => {
                let healed = heroes.iter().map(|&(slot, wounds)| format!("{} +{wounds} hit points", self.hero_name(army, slot)));
                healed.collect::<Vec<_>>().join(", ")
            }
            // whoever it is aimed at may resist
            Done::LiesOn { army: on, slots } => {
                let who = self.state.army(on).map(|a| describe(&a.army)).unwrap_or_default();
                let all = self.state.army(on).map_or(0, |a| a.army.slots.iter().flatten().count());
                match slots.len() {
                    _ if on == army => "until the turn ends".into(),
                    0 => format!("{who} resist"),
                    some if some < all => format!("works on {some} of {all} in {who}"),
                    _ => format!("works on {who}"),
                }
            }
            Done::Arrived { at, town, gifts } => {
                // a garrison has just marched out and has no figure yet
                self.figures_stale = true;
                self.selected = Some(army);
                self.show_arrival(army, at);
                let gifts = gifts.iter().map(|(slot, gift)| format!("; {}", self.gift_text(army, *slot, gift)));
                format!("the army is at {}{}", self.town_name(town), gifts.collect::<String>())
            }
        };
        self.message = format!("{}: {what}", self.spell_name(spell));
        Ok(())
    }

    /// A spell is being aimed: a click on a tile casts it, or tells why not. `false`: the click
    /// means what it always does.
    pub(super) fn aim_spell(&mut self, target: Pos) -> bool {
        let Some(Aiming { army, slot, spell }) = self.aiming else { return false };
        let there = self.target_at(target);
        match there {
            Some(enemy) => {
                self.aiming = None;
                if let Err(why) = self.cast(army, slot, spell, Target::Army(enemy)) {
                    self.message = why;
                }
            }
            None => self.message = format!("{}: {}", self.spell_name(spell), Refusal::BadTarget),
        }
        true
    }

    /// The army on a tile, if the spell that is being aimed may hit it.
    fn target_at(&self, p: Pos) -> Option<ArmyId> {
        let there = self.state.army_at(state_pos(self.level, p))?.id;
        self.targets().contains(&there).then_some(there)
    }

    fn targets(&self) -> Vec<ArmyId> {
        let Some(Aiming { army, slot, spell }) = self.aiming else { return Vec::new() };
        match can_cast(&self.state, &self.tables, &self.eyes, (army, slot), spell) {
            Ok(Asks::Army(armies)) => armies,
            _ => Vec::new(),
        }
    }

    /// Where the armies on this level stand that the spell being aimed may hit.
    pub fn spell_targets(&self) -> Vec<Pos> {
        let armies = self.targets().into_iter().filter_map(|id| self.state.army(id));
        armies.filter(|a| a.at.level == self.level).map(|a| view_pos(a.at)).collect()
    }

    pub fn is_aiming(&self) -> bool {
        self.aiming.is_some()
    }

    pub(super) fn may_hit(&self, p: Pos) -> bool {
        self.target_at(p).is_some()
    }

    /// The spell isn't cast after all; nothing has been paid.
    pub fn stop_aiming(&mut self) {
        if self.aiming.take().is_some() {
            self.message.clear();
        }
    }

    /// The first hero of the selected army casts a spell: what a script orders.
    pub fn order_spell(&mut self, spell: u8) {
        if !matches!(self.window, Some(Window::Book { .. })) {
            self.open_spells();
        }
        self.window_order(WindowOrder::Cast(spell));
    }

    /// Open the book of the first hero of the selected army, at the spells for the map. One who
    /// can't cast any leaves it to others, if there are any.
    pub fn open_spells(&mut self) {
        if self.busy() || self.is_over() {
            return;
        }
        let Some(army) = self.selected.and_then(|id| self.state.army(id)) else { return };
        let heroes = || army.army.slots.iter().enumerate().filter_map(|(slot, member)| match member {
            Some(Slot::Hero(hero)) => Some((slot, hero)),
            _ => None,
        });
        let knows = |spell: &u8| self.tables.spells.get(usize::from(*spell)).is_some_and(|s| s.on_map);
        let casts = heroes().find(|(_, h)| !h.dead && magic::most_points(h) > 0 && h.spells.iter().any(knows));
        match casts.or_else(|| heroes().next()) {
            Some((slot, _)) => {
                self.aiming = None;
                // opened from the map: there is no older window to go back to
                self.behind = None;
                self.window = Some(Window::Book { army: army.id, slot, bookmark: crate::magic_window::ADVENTURE, page: 0 });
            }
            None => self.message = "no hero in this army".into(),
        }
    }
}
