//! Rearranging armies in the open window: the army window, the garrison of a mine and the
//! troops of a town. The rules are [`h4_rules::exchange`]; here the window follows
//! what has happened, and the map hears of it.

use h4_rules::exchange::{leave_homeless, Exchange, Place, Row};
use h4_rules::{equipment, special_buildings};
use h4_state::army::{ArmyId, Slot, Stack, SLOTS};
use h4_state::map::{Content, ObjectId};

use super::{describe_stacks, hero_in, Play};
use crate::army_rows::{Question, Rows};
use crate::windows::{Window, WindowOrder};

impl Window {
    /// The armies that can be rearranged in it.
    fn rows(&mut self) -> Option<&mut Rows> {
        match self {
            Window::Army(rows) | Window::FullArmy(rows) | Window::Garrison { rows, .. } | Window::Troops { rows, .. } | Window::Town { rows, .. } => Some(rows),
            _ => None,
        }
    }
}

/// In which row the player's army is that members are given from: below the garrison, or above
/// the army it has met. Those who have no room are above too.
fn own_row(exchange: &Exchange) -> usize {
    usize::from(exchange.is_full_army() || matches!(exchange.row(0), Some(Row::Garrison(_))))
}

impl Play {
    /// Open the window of the selected army, at its first hero if it has one.
    pub fn open_army(&mut self) {
        let Some(army) = self.selected else {
            self.message = "no army is selected".into();
            return;
        };
        self.open_member(army, self.first_to_show(army));
    }

    fn first_to_show(&self, army: ArmyId) -> usize {
        let Some(army) = self.state.army(army) else { return 0 };
        let slots = &army.army.slots;
        slots.iter().position(|s| matches!(s, Some(Slot::Hero(_)))).or_else(|| slots.iter().position(Option::is_some)).unwrap_or(0)
    }

    /// Open the window of an army of one's own at one of its members.
    pub fn open_member(&mut self, army: ArmyId, slot: usize) {
        if self.busy() || self.is_over() {
            return;
        }
        self.show_rows(Exchange::of_army(&self.state, army).map(|e| Window::Army(Rows::new(e, (0, slot)))));
    }

    /// The window of two armies of one's own that have met.
    pub(super) fn open_two_armies(&mut self, army: ArmyId, other: ArmyId) {
        let place = |id| self.state.army(id).map(|a| Row::Tile(a.at));
        let Some((first, second)) = place(army).zip(place(other)) else { return };
        let shown = (0, self.first_to_show(army));
        self.show_rows(Exchange::between(&self.state, first, second).map(|e| Window::Army(Rows::new(e, shown))));
    }

    /// A town, a dwelling or a mine, and the army at its door.
    pub(super) fn open_object(&mut self, object: ObjectId, army: Option<ArmyId>) {
        let content = self.state.object(object).map(|o| &o.content);
        let window = match (content, army) {
            (Some(Content::Mine { .. }), _) => {
                Exchange::of_object(&self.state, object, army).map(|e| Window::Garrison { object, rows: Rows::new(e, (0, 0)) })
            }
            (Some(Content::Dwelling { .. }), _) => {
                if let Err(e) = self.open_dwelling(object, 0, army) {
                    self.message = e;
                }
                return;
            }
            _ => Exchange::of_object(&self.state, object, army).map(|e| Window::Town { town: object, rows: Rows::new(e, (0, 0)), told: None }),
        };
        self.show_rows(window);
    }

    /// Creatures have joined an army. If it had no room for all of them, so that a `new_army`
    /// stands beside or some are `lost`, the player chooses who stays.
    pub(super) fn choose_who_stays(&mut self, army: ArmyId, new_army: Option<ArmyId>, lost: &[Stack]) {
        if new_army.is_some() || !lost.is_empty() {
            let exchange = Exchange::full_army(&mut self.state, army, new_army, lost, &self.tables.creatures);
            self.show_rows(exchange.map(|e| Window::FullArmy(Rows::new(e, (1, 0)))));
        }
    }

    /// It is chosen: the rest stands beside, or is lost.
    pub(super) fn others_go(&mut self, rows: &Rows) {
        self.window = None;
        let lost = leave_homeless(&mut self.state);
        if !lost.is_empty() {
            self.message += &format!("; no room for {}", describe_stacks(&lost));
        } else if matches!(rows.exchange.row(0), Some(Row::Tile(_))) && rows.exchange.army(&self.state, 0).is_some() {
            self.message += "; those without room stand beside";
        }
    }

    fn show_rows(&mut self, window: Result<Window, h4_rules::armies::TransferError>) {
        match window {
            Ok(mut window) => {
                if let Some(rows) = window.rows() {
                    rows.show_somebody(&self.state);
                }
                self.window = Some(window);
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// The hero that the army window or the one of a town's troops shows.
    pub(super) fn hero_shown(&self) -> Option<(ArmyId, usize)> {
        let Some(Window::Army(rows) | Window::Troops { rows, .. }) = &self.window else { return None };
        let (row, slot) = rows.shown;
        let army = rows.exchange.army(&self.state, row)?;
        matches!(army.army.slots.get(slot)?, Some(Slot::Hero(_))).then_some((army.id, slot))
    }

    /// From the spell book back to the window it was opened from, with its rows as they were.
    pub(super) fn back_from_book(&mut self, army: ArmyId, slot: usize) {
        self.window = self.behind.take();
        if self.hero_shown() != Some((army, slot)) {
            let window = Exchange::of_army(&self.state, army).map(|e| Window::Army(Rows::new(e, (0, slot))));
            self.show_rows(window);
        }
    }

    /// Two members of the selected army change places in the frame of the map.
    pub fn rearrange(&mut self, from: usize, to: usize) {
        if self.busy() || self.is_over() || self.window.is_some() {
            return;
        }
        let Some(army) = self.selected else { return };
        let moved = Exchange::of_army(&self.state, army).and_then(|mut e| e.move_member(&mut self.state, (0, from), (0, to), None));
        match moved {
            Ok(()) => {
                self.route = None;
                self.figures_stale = true;
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// Do what was asked for in a window with armies. `None`: this order is about something else.
    pub(super) fn rows_order(&mut self, order: WindowOrder) -> Option<Result<(), String>> {
        let mut window = self.window?;
        let rows = window.rows()?;
        // while a question is open nothing else can be done
        if let Some(question) = rows.question {
            return Some(self.answer(question, order));
        }
        let own = own_row(&rows.exchange);
        let done = match order {
            WindowOrder::Close if rows.picked.is_some() || rows.dividing => {
                (rows.picked, rows.dividing) = (None, false);
                self.window = Some(window);
                Ok(())
            }
            WindowOrder::Choose(number) => {
                let place = Rows::place(number);
                if rows.exchange.member(&self.state, place).is_none() {
                    return Some(Err(format!("nobody is in slot {number}")));
                }
                rows.shown = place;
                self.window = Some(window);
                Ok(())
            }
            WindowOrder::PickUp(place) => {
                let there = rows.exchange.member(&self.state, place).is_some();
                rows.picked = (there && rows.picked != Some(place)).then_some(place);
                self.window = Some(window);
                Ok(())
            }
            WindowOrder::DivideNext => {
                rows.dividing = !rows.dividing;
                self.window = Some(window);
                Ok(())
            }
            WindowOrder::Divide { from, to } => {
                (rows.picked, rows.dividing) = (None, false);
                let division = rows.exchange.division(&self.state, from, to);
                rows.question = division.map(|division| Question::Divide { from, to, division, wanted: division.first() });
                self.window = Some(window);
                division.map(|_| ()).ok_or_else(|| "this can't be divided so".into())
            }
            WindowOrder::Dismiss(place) => {
                let there = rows.exchange.member(&self.state, place).is_some();
                rows.question = there.then_some(Question::Dismiss(place));
                self.window = Some(window);
                there.then_some(()).ok_or_else(|| "nobody is there".into())
            }
            WindowOrder::Move { from, to, count } => self.exchange(|play, rows| play.move_member(rows, from, to, count)),
            WindowOrder::Give { slot } => self.exchange(|play, rows| play.send_over(rows, (own, slot))),
            WindowOrder::Take { slot } => self.exchange(|play, rows| play.send_over(rows, (1 - own, slot))),
            WindowOrder::MoveAll { from } => self.exchange(|play, rows| {
                let moved = rows.exchange.move_all(&mut play.state, from).map_err(|e| e.to_string())?;
                if moved.stayed > 0 {
                    play.message = format!("{} of them can't go over", moved.stayed);
                }
                Ok(())
            }),
            WindowOrder::SwapRows => {
                self.exchange(|play, rows| rows.exchange.swap_rows(&mut play.state).map_err(|e| e.to_string()))
            }
            WindowOrder::HandOver { thing, to } => self.exchange(|play, rows| {
                let given = rows.exchange.hand_over(&mut play.state, rows.shown, thing, to, &play.tables.artifacts);
                given.map_err(|e| e.to_string())
            }),
            WindowOrder::PutOn(_) | WindowOrder::TakeOff(_) => self.change_equipment(order),
            WindowOrder::ShowArmy(army) => {
                let level = self.state.army(army).map_or(self.level, |a| a.at.level);
                let shown = (0, self.first_to_show(army));
                let exchange = Exchange::of_army(&self.state, army).map_err(|e| e.to_string());
                exchange.map(|e| {
                    self.window = Some(Window::Army(Rows::new(e, shown)));
                    self.look_at(army, level);
                })
            }
            _ => return None,
        };
        Some(done)
    }

    /// The hero shown puts on something from the backpack, or takes something off.
    fn change_equipment(&mut self, order: WindowOrder) -> Result<(), String> {
        let (army, slot) = self.hero_shown().ok_or("no hero is shown")?;
        let hero = hero_in(&mut self.state, army, slot).ok_or("no hero is shown")?;
        match order {
            WindowOrder::PutOn(index) if !equipment::put_on(hero, index, &self.tables.artifacts) => Err("this can't be worn".into()),
            WindowOrder::TakeOff(place) if !equipment::take_off(hero, place) => Err("nothing is worn there".into()),
            _ => Ok(()),
        }
    }

    /// What is ordered while a question is open.
    fn answer(&mut self, question: Question, order: WindowOrder) -> Result<(), String> {
        let Some(rows) = self.window.as_mut().and_then(Window::rows) else { return Ok(()) };
        match (order, question) {
            (WindowOrder::Close, _) => rows.question = None,
            (WindowOrder::Amount(wanted), Question::Divide { from, to, division, .. }) => {
                let wanted = wanted.clamp(division.least, division.most);
                rows.question = Some(Question::Divide { from, to, division, wanted });
            }
            (WindowOrder::Agree, Question::Divide { from, to, division, wanted }) => {
                rows.question = None;
                if let Some((from, to, count)) = division.order(from, to, wanted) {
                    return self.exchange(|play, rows| play.move_member(rows, from, to, Some(count)));
                }
            }
            (WindowOrder::Agree, Question::Dismiss(place)) => {
                rows.question = None;
                self.exchange(|play, rows| rows.exchange.dismiss(&mut play.state, place).map_err(|e| e.to_string()))?;
                self.check_standing();
            }
            _ => return Err("answer the question first".into()),
        }
        Ok(())
    }

    fn move_member(&mut self, rows: &mut Rows, from: Place, to: Place, count: Option<i32>) -> Result<(), String> {
        rows.exchange.move_member(&mut self.state, from, to, count).map_err(|e| e.to_string())?;
        // the window keeps telling about the same one
        if count.is_none() && rows.shown == from {
            rows.shown = to;
        } else if count.is_none() && rows.shown == to {
            rows.shown = from;
        }
        Ok(())
    }

    /// Somebody goes to the other row: to their own kind, or else into the first empty slot.
    fn send_over(&mut self, rows: &mut Rows, from: Place) -> Result<(), String> {
        let exchange = rows.exchange;
        let kind = |place| match exchange.member(&self.state, place) {
            Some(Slot::Creatures(stack)) => Some(stack.creature),
            _ => None,
        };
        let others = || (0..SLOTS).map(|slot| (1 - from.0, slot));
        let same = others().find(|&to| kind(from).is_some() && kind(to) == kind(from));
        let to = same.or_else(|| others().find(|&to| exchange.member(&self.state, to).is_none()));
        self.move_member(rows, from, to.ok_or("no room there")?, None)
    }

    /// Change the armies of the open window, and then all that depends on them. If the change
    /// fails, everything stays.
    fn exchange(&mut self, change: impl FnOnce(&mut Play, &mut Rows) -> Result<(), String>) -> Result<(), String> {
        let Some(mut window) = self.window else { return Ok(()) };
        let Some(rows) = window.rows() else { return Ok(()) };
        (rows.picked, rows.dividing) = (None, false);
        // what was picked up is put back also if it can't go there
        self.window = Some(window);
        let Some(rows) = window.rows() else { return Ok(()) };
        change(self, rows)?;
        rows.show_somebody(&self.state);
        let exchange = rows.exchange;
        self.window = Some(window);
        self.figures_stale = true;
        let armies: Vec<ArmyId> = (0..2)
            .filter(|&row| matches!(exchange.row(row), Some(Row::Tile(_))))
            .filter_map(|row| exchange.army(&self.state, row).map(|a| a.id))
            .collect();
        // whoever gave away everybody is gone: the player goes on with those who have them
        if self.selected.is_some_and(|id| self.state.army(id).is_none()) {
            self.selected = armies.first().copied();
        }
        // enemies near by may fall upon them, once the window is closed (`126580`); but not in
        // the middle of a meeting, whose window doesn't look for them (`2b5510`)
        for id in armies {
            if !exchange.is_full_army() && !self.arrivals.contains(&id) {
                self.arrivals.push(id);
            }
        }
        for row in 0..2 {
            if let (Some(Row::Garrison(object)), Some(garrison)) = (exchange.row(row), exchange.army(&self.state, row).map(|a| a.id)) {
                self.welcome(object, garrison);
            }
        }
        // nobody is left whom the window could show
        if (0..2).all(|row| exchange.army(&self.state, row).is_none()) && matches!(window, Window::Army(_)) {
            self.window = None;
        }
        Ok(())
    }

    /// Whoever comes into a town reads its books and visits its schools.
    fn welcome(&mut self, town: ObjectId, garrison: ArmyId) {
        let gifts = special_buildings::welcome(&mut self.state, town, &[garrison], &self.tables);
        let said: Vec<String> = gifts.iter().map(|(army, slot, gift)| self.gift_text(*army, *slot, gift)).collect();
        if !said.is_empty() {
            self.message = said.join("; ");
        }
    }
}

#[cfg(test)]
mod tests {
    use h4_battle_view::files::BattleData;
    use h4_formats::archive::{data_dir, Resources};
    use h4_rules::random::GlobalRandom;
    use h4_rules::tables::Tables;
    use h4_state::army::{Army, Hero};
    use h4_rules::objects::STOCK_UNIT;
    use h4_rules::towns::{self, building, TownError, POPULATION_UNIT};
    use h4_state::map::{AdventureMap, Door, MapObject};
    use h4_state::town::{BuildingSet, Town};
    use h4_state::{GameState, Player, Pos};

    use super::*;
    use crate::actor_view::Actors;
    use crate::armies::ArmyLooks;
    use crate::hire_window::{Offer, Told};

    /// The windows of a small game without objects: a hero, 20 pikemen and 5 crossbowmen at
    /// (4, 4) and 10 pikemen beside them. Needs the game's files for the figures.
    fn with_play(check: impl FnOnce(Play, [ArmyId; 2])) {
        let Ok(res) = Resources::open(data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let player = |color| Player { color, team: color, human: true, resources: [1000; 7], gold_fraction: 0, alive: true };
        let mut state = GameState::new(AdventureMap::new(12, 1), vec![player(0), player(1)]);
        let [pikeman, crossbowman] = ["pikeman", "crossbowman"].map(|name| h4_rules::creatures::KEYWORDS.iter().position(|k| *k == name).unwrap());
        let mut troops = Army::of(&[Stack { creature: pikeman, count: 20 }, Stack { creature: crossbowman, count: 5 }]);
        troops.slots[6] = Some(Slot::Hero(Hero { name: "Tamara".into(), ..Hero::new(0, true) }));
        let at = |col| Pos { level: 0, row: 4, col };
        let first = state.add_army(Some(0), at(4), troops);
        let second = state.add_army(Some(0), at(5), Army::of(&[Stack { creature: pikeman, count: 10 }]));
        let (actors, looks) = (Actors::new(&res), ArmyLooks::new(&res));
        let data = BattleData::load(&res).unwrap();
        let tables = Tables { creatures: creatures(&res), ..Tables::default() };
        let play = Play::new(true, state, tables, GlobalRandom::new(1), data, 0, &actors, &looks);
        check(play, [first, second]);
    }

    fn creatures(res: &Resources) -> Vec<h4_rules::creatures::CreatureStats> {
        let data = res.read("table.creatures.h4d").unwrap();
        h4_rules::creatures::from_table(&h4_formats::table::Table::read(&data, "creatures").unwrap()).unwrap()
    }

    /// What the map has planned for the first day comes also to a game begun from the menu, and
    /// once more when the map is begun again. A loaded game has had it.
    #[test]
    fn every_new_game_brings_the_gifts_of_its_first_day() {
        with_play(|mut play, _| {
            let gift = h4_state::TimedEvent {
                message: "A gift".into(),
                resources: [500, 0, 0, 0, 0, 0, 0],
                first_day: 1,
                colors: 1,
                for_people: true,
                ..Default::default()
            };
            let mut fresh = play.state.clone();
            fresh.timed_events.push(gift);
            // with an enemy alive the game isn't over at once
            fresh.standing = h4_state::Standing::Open;
            fresh.players[1].alive = true;
            fresh.add_army(Some(1), Pos { level: 0, row: 9, col: 9 }, Army::of(&[Stack { creature: 0, count: 10 }]));
            let res = Resources::open(data_dir(None)).unwrap();
            let (actors, looks) = (Actors::new(&res), ArmyLooks::new(&res));
            for _ in 0..2 {
                play.restart(fresh.clone(), GlobalRandom::new(1), 0, &actors, &looks);
                assert_eq!(play.state.players[0].resources[0], 1500);
                assert!(play.message.ends_with("A gift: +500 gold"), "{}", play.message);
            }
            let saved = play.state.clone();
            play.load(saved, GlobalRandom::new(1), 0, &actors, &looks);
            assert_eq!(play.state.players[0].resources[0], 1500);
        });
    }

    fn town_with(built: &[usize]) -> Town {
        Town {
            name: String::new(),
            town_type: 0,
            built: BuildingSet::of(built),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        }
    }

    /// A building of the player at (4, 3), with the first army at its door.
    fn put(play: &mut Play, content: Content) -> ObjectId {
        let tile = |col| Pos { level: 0, row: 4, col };
        play.state.add_object(MapObject {
            id: ObjectId(0), // given when it is added
            model: String::new(),
            type_name: String::new(),
            at: tile(3),
            size: (1, 1),
            owner: Some(0),
            map_index: None,
            blocks: Vec::new(),
            doors: vec![Door { outside: tile(4), inside: tile(3) }],
            sworn: false,
            content,
        })
    }

    fn rows(play: &Play) -> Rows {
        let mut window = play.window.expect("a window is open");
        *window.rows().expect("it has armies")
    }

    fn count(play: &Play, army: ArmyId, slot: usize) -> i32 {
        match play.state.army(army).and_then(|a| a.army.slots[slot].as_ref()) {
            Some(Slot::Creatures(stack)) => stack.count,
            _ => 0,
        }
    }

    #[test]
    fn a_stack_is_divided_by_a_number() {
        with_play(|mut play, [first, second]| {
            play.open_two_armies(first, second);
            // the hero is shown first
            assert_eq!(rows(&play).shown, (0, 6));
            play.window_order(WindowOrder::Divide { from: (0, 0), to: (1, 0) });
            // nothing else until this is answered
            play.window_order(WindowOrder::MoveAll { from: 0 });
            assert!(rows(&play).question.is_some());
            play.window_order(WindowOrder::Amount(17));
            play.window_order(WindowOrder::Agree);
            assert_eq!((count(&play, first, 0), count(&play, second, 0)), (13, 17));
            assert_eq!(rows(&play).question, None);
            // the map waits for both when the window is closed
            assert!(!play.busy());
            play.window_order(WindowOrder::Close);
            assert!(play.window.is_none() && play.busy());
            assert_eq!(play.arrivals, [first, second]);
        });
    }

    #[test]
    fn materials_are_exchanged_in_the_marketplace() {
        with_play(|mut play, [first, _]| {
            use h4_rules::{marketplace::Market, objects};
            let chosen = |play: &Play| match play.window {
                Some(Window::Market(counter)) => (counter.sell, counter.buy, counter.steps),
                other => panic!("{other:?}"),
            };
            // the other player has nothing, so the game would be over
            (play.state.standing, play.window) = (h4_state::Standing::Open, None);
            play.open_market();
            // nothing is chosen yet
            play.window_order(WindowOrder::Agree);
            assert_eq!(play.state.players[0].resources, [1000; 7]);
            play.window_order(WindowOrder::Buy(1));
            play.window_order(WindowOrder::Sell(0));
            play.window_order(WindowOrder::Amount(9));
            assert_eq!(chosen(&play), (Some(0), Some(1), 2));
            // the same material again changes nothing, another one begins anew
            play.window_order(WindowOrder::Sell(0));
            assert_eq!(chosen(&play), (Some(0), Some(1), 2));
            play.window_order(WindowOrder::Buy(3));
            assert_eq!(chosen(&play), (Some(0), Some(3), 0));
            play.window_order(WindowOrder::HireMost);
            play.window_order(WindowOrder::Agree);
            assert_eq!(play.state.players[0].resources, [250, 1000, 1000, 1001, 1000, 1000, 1000]);
            // it stays open for the next trade
            assert_eq!(chosen(&play), (None, None, 0));
            play.step_back();
            assert!(play.window.is_none());

            // over a town it leads back to the town; the town's own orders go on there
            let town = put(&mut play, Content::Town(town_with(&[building::DWELLING])));
            play.open_object(town, Some(first));
            play.open_market();
            assert_eq!(play.window.unwrap().within_town(&play.state), Some(town));
            play.window_order(WindowOrder::HireMost);
            assert_eq!(chosen(&play), (None, None, 0));
            play.step_back();
            assert!(matches!(play.window, Some(Window::Town { .. })));
            play.window_order(WindowOrder::Close);

            // a trading post of the map is an object without anything of its own in the state
            let post = put(&mut play, Content::Plain);
            play.state.objects.iter_mut().find(|o| o.id == post).unwrap().type_name = "trading_post".into();
            let events = objects::visit(&mut play.state, first, post, &play.tables, &mut play.rng);
            assert_eq!(events, [objects::VisitEvent::TradingPost { object: post }]);
            play.tell_visit(first, events);
            assert!(matches!(play.window, Some(Window::Market(counter)) if counter.market == Market::TradingPost));
            // any other window is in the way
            play.open_market();
            assert!(matches!(play.window, Some(Window::Market(counter)) if counter.market == Market::TradingPost));
        });
    }

    #[test]
    fn a_ship_is_bought_from_a_town_and_from_a_shipyard() {
        with_play(|mut play, [first, _]| {
            let water = |col| Pos { level: 0, row: 6, col };
            for col in 3..7 {
                play.state.map.tile_mut(water(col)).unwrap().terrain = h4_state::map::terrain::WATER;
            }
            let town = put(&mut play, Content::Town(town_with(&[])));
            play.open_object(town, Some(first));
            play.window_order(WindowOrder::Shipyard);
            assert!(matches!(play.window, Some(Window::Town { .. })), "there is none");
            if let Content::Town(town) = &mut play.state.object_mut(town).unwrap().content {
                town.built.insert(h4_rules::ships::SHIPYARD);
            }
            play.window_order(WindowOrder::Shipyard);
            play.window_order(WindowOrder::Refuse);
            assert!(play.state.ships.is_empty() && matches!(play.window, Some(Window::Town { .. })));
            play.window_order(WindowOrder::Shipyard);
            play.window_order(WindowOrder::Agree);
            assert_eq!((play.state.ships.len(), gold(&play)), (1, 0));
            assert!(matches!(play.window, Some(Window::Town { .. })));
            play.window_order(WindowOrder::Close);

            // on the map only a message is left, and the next one is too expensive: the window stays
            play.state.players[0].resources[0] = 1000;
            let yard = put(&mut play, Content::Shipyard);
            for _ in 0..2 {
                play.tell_visit(first, vec![h4_rules::objects::VisitEvent::Shipyard { object: yard }]);
                play.window_order(WindowOrder::Agree);
            }
            assert_eq!((play.state.ships.len(), gold(&play)), (2, 0));
            assert!(matches!(play.window, Some(Window::Shipyard { .. })));
            play.window_order(WindowOrder::Close);
            assert!(play.window.is_none());
        });
    }

    #[test]
    fn the_windows_of_a_town_lead_back_to_it() {
        with_play(|mut play, [first, _]| {
            let town = put(&mut play, Content::Town(town_with(&[building::TAVERN, building::DWELLING])));
            play.open_object(town, Some(first));
            assert!(matches!(play.window, Some(Window::Town { .. })));
            // what a building is for is told over the town
            play.window_order(WindowOrder::Describe(building::TAVERN));
            assert!(matches!(play.window, Some(Window::Town { told: Some(Told::Building(building::TAVERN)), .. })));
            play.step_back();
            assert!(matches!(play.window, Some(Window::Town { told: None, .. })));
            // each window goes back to the town, and the town to the map
            for order in [WindowOrder::Buildings, WindowOrder::Troops, WindowOrder::HireAll, WindowOrder::OpenDwelling(0), WindowOrder::Tavern] {
                play.window_order(order);
                let window = play.window.expect("it is open");
                assert_eq!(window.within_town(&play.state), Some(town), "{order:?}");
                play.step_back();
                assert!(matches!(play.window, Some(Window::Town { .. })), "{order:?}");
            }
            play.step_back();
            assert!(play.window.is_none());
            // the order of scripts leaves at once
            play.open_object(town, None);
            play.window_order(WindowOrder::Troops);
            play.window_order(WindowOrder::Close);
            assert!(play.window.is_none());
        });
    }

    fn gold(play: &Play) -> i32 {
        play.state.players[0].resources[0]
    }

    #[test]
    fn creatures_are_hired_in_the_fort_and_in_a_dwelling() {
        with_play(|mut play, [first, _]| {
            play.tables.creature_costs = vec![[100, 0, 0, 0, 0, 0, 0]; h4_rules::creatures::KEYWORDS.len()];
            let mut town = town_with(&[building::DWELLING, building::DWELLING + 2]);
            (town.population[0], town.population[2]) = (20 * POPULATION_UNIT, 4 * POPULATION_UNIT);
            let town = put(&mut play, Content::Town(town));
            let garrison = |play: &Play| play.state.garrison(town).map(|a| a.id).expect("somebody is hired");
            play.open_object(town, Some(first));

            // from the town to one dwelling: as many are offered as can be paid for
            play.window_order(WindowOrder::OpenDwelling(0));
            let count_offered = |play: &Play| match play.window {
                Some(Window::Hire(offer)) => offer.count,
                other => panic!("{other:?}"),
            };
            assert_eq!(count_offered(&play), 10);
            play.window_order(WindowOrder::Amount(50));
            assert_eq!(count_offered(&play), 10);
            play.window_order(WindowOrder::Amount(3));
            play.window_order(WindowOrder::Agree);
            assert_eq!((count(&play, garrison(&play), 0), gold(&play)), (3, 700));
            // back in the town, where they are shown
            assert!(matches!(play.window, Some(Window::Town { told: None, .. })));
            assert_eq!(rows(&play).shown, (0, 0));

            // from the fort, and back to it
            play.window_order(WindowOrder::HireAll);
            play.window_order(WindowOrder::OpenDwelling(2));
            play.step_back();
            assert!(matches!(play.window, Some(Window::HireAll { told: None, .. })));
            play.window_order(WindowOrder::OpenDwelling(2));
            play.window_order(WindowOrder::Amount(1));
            play.window_order(WindowOrder::Agree);
            assert!(matches!(play.window, Some(Window::HireAll { told: None, .. })));
            // all the others: first the better ones
            play.window_order(WindowOrder::HireMost);
            assert!(matches!(play.window, Some(Window::HireAll { told: Some(Told::Hired([3, 0, 3, 0, 0, 0, 0, 0])), .. })));
            assert_eq!(gold(&play), 0);
            play.step_back();
            play.window_order(WindowOrder::HireMost);
            assert!(matches!(play.window, Some(Window::HireAll { told: Some(Told::NobodyHired(TownError::TooExpensive)), .. })));
            play.step_back();
            // nobody can be paid: the window opens, but there is nothing to agree to
            play.window_order(WindowOrder::OpenDwelling(0));
            assert_eq!(count_offered(&play), 0);
            play.window_order(WindowOrder::Agree);
            assert_eq!(count_offered(&play), 0);
            play.step_back();
            play.step_back();
            assert!(matches!(play.window, Some(Window::Town { .. })));

            // a double click on a member shows all about it, and closing leads back
            play.window_order(WindowOrder::ShowMember((1, 6)));
            assert!(matches!(play.window, Some(Window::Troops { .. })));
            assert_eq!(play.hero_shown(), Some((first, 6)));
            play.window_order(WindowOrder::Spells);
            assert!(matches!(play.window, Some(Window::Book { .. })));
            play.window_order(WindowOrder::OtherPage);
            assert!(matches!(play.window, Some(Window::Troops { .. })));
            play.step_back();
            assert!(matches!(play.window, Some(Window::Town { .. })));
        });
    }

    #[test]
    fn a_town_tells_why_nobody_can_be_hired() {
        with_play(|mut play, _| {
            let town = put(&mut play, Content::Town(town_with(&[])));
            play.open_object(town, None);
            play.window_order(WindowOrder::HireAll);
            assert!(matches!(play.window, Some(Window::Town { told: Some(Told::NoDwellings), .. })));
            play.step_back();

            // seven heroes leave no room
            let hero = || Some(Slot::Hero(Hero::new(0, true)));
            towns::set_garrison(&mut play.state, town, Army { slots: std::array::from_fn(|_| hero()), ..Army::default() });
            if let Some(Content::Town(t)) = play.state.object_mut(town).map(|o| &mut o.content) {
                t.built = BuildingSet::of(&[building::DWELLING]);
                t.population[0] = POPULATION_UNIT;
            }
            play.window_order(WindowOrder::OpenDwelling(0));
            assert!(matches!(play.window, Some(Window::Town { told: Some(Told::NoRoom(_)), .. })));
            play.step_back();
            play.window_order(WindowOrder::HireAll);
            play.window_order(WindowOrder::OpenDwelling(0));
            assert!(matches!(play.window, Some(Window::HireAll { told: Some(Told::NoRoom(_)), .. })));
            play.step_back();
            play.window_order(WindowOrder::HireMost);
            assert!(matches!(play.window, Some(Window::HireAll { told: Some(Told::NobodyHired(TownError::NoRoom)), .. })));
        });
    }

    #[test]
    fn a_dwelling_of_the_map_has_the_same_window() {
        with_play(|mut play, [first, _]| {
            let pikeman = h4_rules::creatures::KEYWORDS.iter().position(|k| *k == "pikeman").unwrap();
            let dwelling = put(&mut play, Content::Dwelling { creature: pikeman, stock: 12 * STOCK_UNIT });
            play.open_object(dwelling, Some(first));
            assert!(matches!(play.window, Some(Window::Hire(Offer { count: 12, .. }))));
            // scripts hire without the buttons, and the window stays
            play.window_order(WindowOrder::Hire { dwelling: 0, count: Some(5) });
            assert!(matches!(play.window, Some(Window::Hire(Offer { count: 7, .. }))));
            play.window_order(WindowOrder::Agree);
            assert_eq!((play.window, count(&play, first, 0)), (None, 32));
            // nobody is left
            play.open_object(dwelling, Some(first));
            assert!(matches!(play.window, Some(Window::Notice { told: Told::Empty(_), .. })));
            play.step_back();
            assert_eq!(play.window, None);

            // a full army without pikemen
            if let Some(Content::Dwelling { stock, .. }) = play.state.object_mut(dwelling).map(|o| &mut o.content) {
                *stock = STOCK_UNIT;
            }
            let army = &mut play.state.army_mut(first).unwrap().army;
            army.slots = std::array::from_fn(|i| Some(Slot::Creatures(Stack { creature: pikeman + 1 + i, count: 1 })));
            play.open_object(dwelling, Some(first));
            assert!(matches!(play.window, Some(Window::Notice { told: Told::NoRoom(_), .. })));
            play.window_order(WindowOrder::Troops);
            assert!(matches!(play.window, Some(Window::Army(_))));
        });
    }

    #[test]
    fn escape_goes_back_step_by_step() {
        with_play(|mut play, [first, second]| {
            play.open_two_armies(first, second);
            play.window_order(WindowOrder::PickUp((0, 1)));
            assert_eq!(rows(&play).picked, Some((0, 1)));
            play.window_order(WindowOrder::Close);
            assert_eq!(rows(&play).picked, None);
            play.window_order(WindowOrder::Dismiss((0, 1)));
            play.window_order(WindowOrder::Close);
            assert_eq!((rows(&play).question, count(&play, first, 1)), (None, 5));
            play.window_order(WindowOrder::Close);
            assert!(play.window.is_none());
            // nobody has moved: the map goes on at once
            assert!(!play.busy());
        });
    }

    #[test]
    fn a_book_closes_to_the_same_two_armies() {
        with_play(|mut play, [first, second]| {
            play.open_two_armies(first, second);
            let before = rows(&play);
            play.window_order(WindowOrder::Spells);
            assert!(matches!(play.window, Some(Window::Book { .. })));
            play.window_order(WindowOrder::OtherPage);
            assert_eq!(rows(&play), before);
        });
    }

    #[test]
    fn whoever_gives_everybody_away_is_not_selected_any_more() {
        with_play(|mut play, [first, second]| {
            play.selected = Some(second);
            play.open_two_armies(second, first);
            play.window_order(WindowOrder::Give { slot: 0 });
            assert!(play.state.army(second).is_none());
            assert_eq!(play.selected, Some(first));
            // those who are left are shown
            assert_eq!(rows(&play).shown, (1, 0));
            assert_eq!(count(&play, first, 0), 30);
            // and then they are all sent home
            for slot in [0, 1, 6] {
                play.window_order(WindowOrder::Dismiss((1, slot)));
                play.window_order(WindowOrder::Agree);
            }
            assert!(play.state.army(first).is_none());
            assert!(!matches!(play.window, Some(Window::Army(_))));
        });
    }

    #[test]
    fn who_stays_in_a_full_army_is_chosen_before_the_battle() {
        with_play(|mut play, [first, second]| {
            // as after an offer: 7 of the ninth kind have found no room, and no tile either
            let newcomers = Stack { creature: 9, count: 7 };
            play.choose_who_stays(first, None, &[newcomers]);
            // a saved game doesn't know them
            assert!(play.busy());
            assert!(matches!(play.window, Some(Window::FullArmy(_))));
            // the crossbowmen make room
            play.window_order(WindowOrder::Move { from: (0, 0), to: (1, 1), count: None });
            assert_eq!(count(&play, first, 1), 7);
            play.window_order(WindowOrder::Close);
            assert!(play.window.is_none() && play.state.homeless.is_none());
            assert!(play.message.contains("no room for 5 crossbowman"), "{}", play.message);
            // nobody looks at the neighbours now
            assert!(play.arrivals.is_empty());

            // now they stand beside as a new army, and all find room after all
            play.message.clear();
            play.choose_who_stays(first, Some(second), &[]);
            play.window_order(WindowOrder::Give { slot: 1 });
            assert_eq!((count(&play, first, 1), count(&play, second, 1)), (0, 7));
            play.window_order(WindowOrder::MoveAll { from: 0 });
            play.window_order(WindowOrder::Close);
            assert!(play.state.army(second).is_none());
            assert_eq!((count(&play, first, 0), play.message.as_str()), (30, ""));
        });
    }
}
