//! Hiring creatures: in the fort of a town, in one of its dwellings, and in a dwelling of the
//! map. The rules are in [`h4_rules::towns`] and [`h4_rules::objects`]; here the windows follow.

use h4_rules::creatures::KEYWORDS;
use h4_rules::exchange::Exchange;
use h4_rules::{objects, towns};
use h4_state::army::{ArmyId, Slot};
use h4_state::map::{Content, ObjectId};

use super::Play;
use crate::army_rows::Rows;
use crate::hire_window::{stock, Offer, Told};
use crate::town_window::for_hire;
use crate::windows::{Window, WindowOrder};

impl Play {
    fn is_town(&self, object: ObjectId) -> bool {
        self.state.object(object).is_some_and(|o| matches!(o.content, Content::Town(_)))
    }

    /// The window of a town with a message over it.
    pub(super) fn tell_in_town(&mut self, town: ObjectId, message: Told) {
        if !matches!(self.window, Some(Window::Town { .. })) {
            self.show_town(town);
        }
        if let Some(Window::Town { told, .. }) = &mut self.window {
            *told = Some(message);
        }
    }

    /// The window of the fort, if there is anybody for hire at all (`4b8490`).
    pub(super) fn open_fort(&mut self, town: ObjectId) {
        let somebody = match self.state.object(town).map(|o| &o.content) {
            Some(Content::Town(t)) => for_hire(t).next().is_some(),
            _ => false,
        };
        if somebody {
            self.window = Some(Window::HireAll { town, told: None });
        } else {
            self.tell_in_town(town, Told::NoDwellings);
        }
    }

    /// The window of one dwelling, with as many chosen as can be paid for (`4b5250`, `1c5f90`;
    /// on the map `3d320`). If nobody could come, only a message tells why.
    pub(super) fn open_dwelling(&mut self, object: ObjectId, dwelling: usize, army: Option<ArmyId>) -> Result<(), String> {
        let offered = stock(&self.state, &self.tables, object, dwelling).ok_or("nobody lives there")?;
        let in_town = self.is_town(object);
        let built = match self.state.object(object).map(|o| &o.content) {
            Some(Content::Town(town)) => for_hire(town).any(|(d, ..)| d == dwelling),
            _ => true,
        };
        if !built {
            return Err("this dwelling isn't built".into());
        }
        if !in_town && army.is_none() {
            return Err("no army at the door".into());
        }
        let hosts = if in_town { self.state.garrison(object) } else { army.and_then(|id| self.state.army(id)) };
        let room = towns::has_room(hosts, offered.creature, &self.tables);
        let from_all = matches!(self.window, Some(Window::HireAll { .. }));
        if !in_town && offered.available < 1 {
            self.window = Some(Window::Notice { object, army, told: Told::Empty(offered.creature) });
        } else if room {
            self.window = Some(Window::Hire(Offer { object, dwelling, count: offered.most, army, from_all }));
        } else if !in_town {
            self.window = Some(Window::Notice { object, army, told: Told::NoRoom(offered.creature) });
        } else if from_all {
            self.window = Some(Window::HireAll { town: object, told: Some(Told::NoRoom(offered.creature)) });
        } else {
            self.tell_in_town(object, Told::NoRoom(offered.creature));
        }
        Ok(())
    }

    /// What is ordered in the window of one dwelling.
    pub(super) fn hire_order(&mut self, offer: Offer, order: WindowOrder) -> Result<(), String> {
        match order {
            WindowOrder::Amount(wanted) => {
                let most = stock(&self.state, &self.tables, offer.object, offer.dwelling).map_or(0, |s| s.most);
                let count = wanted.max(1).min(most);
                self.window = Some(Window::Hire(Offer { count, ..offer }));
                Ok(())
            }
            WindowOrder::Agree => {
                self.hire(offer.object, offer.army, offer.dwelling, Some(offer.count))?;
                self.after_hiring(offer);
                Ok(())
            }
            // what scripts order at a dwelling of the map without the window's own buttons
            WindowOrder::Hire { dwelling, count } => self.hire(offer.object, offer.army, dwelling, count),
            WindowOrder::Troops => {
                let army = offer.army.ok_or("no army at the door")?;
                self.show_army_at_door(army);
                Ok(())
            }
            WindowOrder::OtherPage if self.is_town(offer.object) => {
                self.window = Some(Window::Buildings { town: offer.object });
                Ok(())
            }
            _ => Err(format!("{order:?} is not for this window")),
        }
    }

    /// Back to where the window was opened from; in the town those who were hired are chosen.
    fn after_hiring(&mut self, offer: Offer) {
        let Offer { object, from_all, .. } = offer;
        if !self.is_town(object) {
            self.window = None;
        } else if from_all {
            self.window = Some(Window::HireAll { town: object, told: None });
        } else {
            let creature = stock(&self.state, &self.tables, object, offer.dwelling).map(|s| s.creature);
            let of_kind = |slot: &Option<Slot>| matches!(slot, Some(Slot::Creatures(s)) if Some(s.creature) == creature);
            let slot = self.state.garrison(object).and_then(|g| g.army.slots.iter().position(of_kind));
            self.show_town(object);
            if let (Some(Window::Town { rows, .. }), Some(slot)) = (&mut self.window, slot) {
                rows.shown = (0, slot);
            }
        }
    }

    /// The army at a dwelling, for instance to make room for the recruits.
    pub(super) fn show_army_at_door(&mut self, army: ArmyId) {
        match Exchange::of_army(&self.state, army) {
            Ok(exchange) => {
                let mut rows = Rows::new(exchange, (0, 0));
                rows.show_somebody(&self.state);
                self.window = Some(Window::Army(rows));
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// Everybody in the fort whom there is room and money for.
    pub(super) fn hire_most(&mut self, town: ObjectId) {
        let told = match towns::hire_most(&mut self.state, town, &self.tables) {
            Ok(hired) => Told::Hired(hired),
            Err(reason) => Told::NobodyHired(reason),
        };
        self.window = Some(Window::HireAll { town, told: Some(told) });
    }

    /// So many from a dwelling, or all that can be paid for. The open window stays.
    pub(super) fn hire(&mut self, object: ObjectId, army: Option<ArmyId>, dwelling: usize, count: Option<i32>) -> Result<(), String> {
        let offered = stock(&self.state, &self.tables, object, dwelling).ok_or("nobody lives there")?;
        let count = count.unwrap_or(offered.most);
        let hired = match army {
            _ if self.is_town(object) => towns::hire(&mut self.state, object, dwelling, count, &self.tables),
            Some(army) => objects::hire_from_dwelling(&mut self.state, army, object, count, &self.tables),
            None => return Err("no army at the door".into()),
        };
        hired.map_err(|e| e.to_string())?;
        self.message = format!("hired {count} {}", KEYWORDS.get(offered.creature).unwrap_or(&"?"));
        // no more can be chosen than can be paid for now
        if let Some(Window::Hire(offer)) = self.window {
            let most = stock(&self.state, &self.tables, offer.object, offer.dwelling).map_or(0, |s| s.most);
            self.window = Some(Window::Hire(Offer { count: offer.count.min(most), ..offer }));
        }
        Ok(())
    }
}
