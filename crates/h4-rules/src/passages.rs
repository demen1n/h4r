//! Passages carry an army on foot to another place of the map: gateways, one-way teleporters,
//! tunnels to the underground and ferries. The rules are the game's, see `decomp/passages.md`.
//!
//! An army comes into a passage through its door ([`crate::objects::visit`]) and comes out at
//! a door of another one. A tunnel has one other end and takes the army there at once. The
//! others ask where to go, even if there is only one place ([`VisitEvent::ExitChoice`], then
//! [`travel`]). The way itself costs no movement: the army walks on with what it has left.
//!
//! Whirlpools do the same for ships, which there aren't yet (#86).

use h4_state::army::{ArmyId, MapArmy};
use h4_state::map::{Content, Door, MapObject, ObjectId, Passage};
use h4_state::{GameState, Pos};

use crate::creatures::CreatureStats;
use crate::movement::{hostile, DIRECTIONS};
use crate::objects::VisitEvent;
use crate::vision;

/// What a passage of the map file is; `major` is its group there, from 1. Each tunnel still has
/// to find its other end ([`join_tunnels`]).
pub(crate) fn content_of(type_name: &str, major: &str, name: Option<&str>) -> Option<Content> {
    let group = || major.parse::<u8>().ok()?.checked_sub(1);
    let passage = match type_name {
        "gateway" => Passage::Gateway { group: group()? },
        "teleporter_entrance" => Passage::Entrance { group: group()? },
        "teleporter_exit" => Passage::Exit { group: group()? },
        "subterranean_gate" => Passage::Tunnel { to: None },
        // ferries have groups too, but the game doesn't look at them (`3fbe0`)
        "ferry" => Passage::Ferry,
        _ => return None,
    };
    Some(Content::Passage { passage, name: name.unwrap_or_default().to_string() })
}

fn passage_of(object: &MapObject) -> Option<Passage> {
    match object.content {
        Content::Passage { passage, .. } => Some(passage),
        _ => None,
    }
}

/// Find the other end of every tunnel, once at the start of a game.
pub(crate) fn join_tunnels(state: &mut GameState) {
    let tunnels = state.objects.iter().filter(|o| matches!(passage_of(o), Some(Passage::Tunnel { .. })));
    let (ids, places): (Vec<ObjectId>, Vec<Pos>) = tunnels.map(|o| (o.id, o.at)).unzip();
    for (id, partner) in ids.iter().zip(tunnel_partners(&places)) {
        if let Some(Content::Passage { passage, .. }) = state.object_mut(*id).map(|o| &mut o.content) {
            *passage = Passage::Tunnel { to: partner.map(|i| ids[i]) };
        }
    }
}

/// Which tunnels belong together, by their places: for each the index of the other one
/// (`6e790`; 300 cases compared with the exe). The two that lie nearest above each other are
/// joined first, then the nearest of the rest. Whether a tunnel looks like going up or down
/// doesn't matter.
pub fn tunnel_partners(places: &[Pos]) -> Vec<Option<usize>> {
    let on_level = |level: u8| places.iter().enumerate().filter(move |(_, at)| at.level == level);
    let mut pairs = Vec::new();
    for (above, a) in on_level(0) {
        for (below, b) in on_level(1) {
            let (rows, cols) = (a.row - b.row, a.col - b.col);
            // the places decide between equal distances (`6e6a0`)
            pairs.push((rows * rows + cols * cols, (a.row, a.col), (b.row, b.col), above, below));
        }
    }
    pairs.sort_unstable();
    let mut partners = vec![None; places.len()];
    for (_, _, _, above, below) in pairs {
        if partners[above].is_none() && partners[below].is_none() {
            partners[above] = Some(below);
            partners[below] = Some(above);
        }
    }
    partners
}

/// Where a passage leads to, in the order of the map. It may be full there. All of them are
/// known to everybody, however little of the map they have seen.
pub fn exits(state: &GameState, object: ObjectId) -> Vec<ObjectId> {
    let Some(passage) = state.object(object).and_then(passage_of) else { return Vec::new() };
    let wanted = match passage {
        Passage::Gateway { .. } | Passage::Ferry => passage,
        Passage::Entrance { group } => Passage::Exit { group },
        Passage::Exit { .. } => return Vec::new(),
        Passage::Tunnel { to } => return to.filter(|&id| state.object(id).is_some()).into_iter().collect(),
    };
    let others = state.objects.iter().filter(|o| o.id != object && passage_of(o) == Some(wanted));
    others.map(|o| o.id).collect()
}

/// The doors of an exit in the order in which the game tries them (`f9fe0`): cell by cell, and
/// around each cell in the order of [`DIRECTIONS`].
fn doors_in_order(object: &MapObject) -> Vec<Door> {
    let mut doors = object.doors.clone();
    let direction = |d: &Door| {
        let out = (d.outside.row - d.inside.row, d.outside.col - d.inside.col);
        DIRECTIONS.iter().position(|&step| step == out)
    };
    doors.sort_by_key(|d| (d.inside.row, d.inside.col, direction(d)));
    doors
}

/// Where an army comes out at this exit: the first door that is free to stand at.
fn way_out(state: &GameState, exit: &MapObject) -> Option<Pos> {
    let free = |at: Pos| state.map.tile(at).is_some_and(|t| t.is_walkable()) && state.army_at(at).is_none();
    doors_in_order(exit).into_iter().map(|d| d.outside).find(|&at| free(at))
}

/// A player's army comes through the door of a passage.
pub(crate) fn enter(state: &mut GameState, army: ArmyId, object: ObjectId, passage: Passage) -> VisitEvent {
    match (passage, &exits(state, object)[..]) {
        (_, []) => VisitEvent::LeadsNowhere,
        (Passage::Tunnel { .. }, &[exit, ..]) => carry(state, army, passage, exit),
        _ => VisitEvent::ExitChoice { object },
    }
}

/// The army at the door of the passage `object` goes to `exit`, one of its [`exits`]
/// (`323c10`).
///
/// If all places there are taken, an enemy is attacked ([`VisitEvent::ExitHeld`]): the caller
/// begins the battle. The game asks nobody before that.
pub fn travel(state: &mut GameState, army: ArmyId, object: ObjectId, exit: ObjectId, creatures: &[CreatureStats]) -> VisitEvent {
    let at = state.army(army).filter(|a| a.garrison_of.is_none()).map(|a| a.at);
    let passage = state.object(object).filter(|o| o.doors.iter().any(|d| Some(d.outside) == at)).and_then(passage_of);
    let Some(passage) = passage.filter(|_| exits(state, object).contains(&exit)) else { return VisitEvent::LeadsNowhere };
    let event = carry(state, army, passage, exit);
    vision::refresh(state, creatures);
    event
}

fn carry(state: &mut GameState, army: ArmyId, passage: Passage, exit: ObjectId) -> VisitEvent {
    let Some(exit) = state.object(exit) else { return VisitEvent::LeadsNowhere };
    let Some(to) = way_out(state, exit) else {
        return state.army(army).map_or(VisitEvent::LeadsNowhere, |army| met_at(state, army, passage, exit));
    };
    if let Some(army) = state.army_mut(army) {
        army.at = to;
        // the way it had in mind began at the other end
        army.goal = None;
    }
    VisitEvent::Carried { to }
}

/// Whom an army runs into at an exit where nobody can come out (`323990`).
fn met_at(state: &GameState, army: &MapArmy, passage: Passage, exit: &MapObject) -> VisitEvent {
    // People can't meet their own through a one-way teleporter; the computer can (its flag in
    // `70e10` is another one).
    let person = army.owner.and_then(|color| state.player(color)).is_some_and(|p| p.human);
    let one_way = matches!(passage, Passage::Entrance { .. }) && person;
    let standing = doors_in_order(exit).into_iter().filter_map(|d| state.army_at(d.outside)).filter(|a| a.id != army.id);
    let (mut own, mut ally, mut enemy) = (None, None, None);
    for other in standing {
        let kind = match other.owner {
            _ if hostile(state, army.owner, other.owner) => &mut enemy,
            owner if owner == army.owner => &mut own,
            _ => &mut ally,
        };
        kind.get_or_insert(other.id);
    }
    match (own, enemy, ally) {
        (Some(with), _, _) if !one_way => VisitEvent::ExitShared { with },
        (_, Some(defender), _) => VisitEvent::ExitHeld { defender },
        // the game opens the window of two armies with an ally's too; we have none for that
        (Some(by), _, _) | (_, _, Some(by)) => VisitEvent::ExitBlocked { by },
        (None, None, None) => VisitEvent::NoRoomAtExit,
    }
}

/// Whether a passage that armies can meet through has a door at each of these places, so that
/// those who stand there can exchange troops.
pub(crate) fn join(state: &GameState, a: Pos, b: Pos) -> bool {
    let is_at = |object: &MapObject, at: Pos| object.doors.iter().any(|d| d.outside == at);
    let both_ways = |o: &&MapObject| !matches!(passage_of(o), None | Some(Passage::Entrance { .. } | Passage::Exit { .. }));
    state.objects.iter().filter(both_ways).filter(|o| is_at(o, a)).any(|o| {
        exits(state, o.id).into_iter().filter_map(|exit| state.object(exit)).any(|exit| is_at(exit, b))
    })
}

/// A way through a passage as the search for ways sees it: from the tile `outside`, over the
/// threshold `inside`, and out at `to`, where nobody stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shortcut {
    pub outside: Pos,
    pub inside: Pos,
    pub exit: ObjectId,
    pub to: Pos,
}

/// All ways through passages that can be used now. The game's computer players know them all
/// (`ff580`, `100850`); in the search for a person's way they don't occur, it ends at the door.
pub(crate) fn shortcuts(state: &GameState) -> Vec<Shortcut> {
    let mut found = Vec::new();
    for object in state.objects.iter().filter(|o| passage_of(o).is_some()) {
        for exit in exits(state, object.id) {
            let Some(to) = state.object(exit).and_then(|o| way_out(state, o)) else { continue };
            let ways = object.doors.iter().filter(|d| d.outside != to);
            found.extend(ways.map(|d| Shortcut { outside: d.outside, inside: d.inside, exit, to }));
        }
    }
    found
}
