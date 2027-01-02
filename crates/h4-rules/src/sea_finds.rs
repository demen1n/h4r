//! What floats in the sea of a map: flotsam, sea chests, the survivors of shipwrecks and bottles
//! with a message. An army on a ship comes to them as to any other object, and takes them without
//! being asked. From the exe, see `decomp/sea_finds.md`.

use h4_state::army::{ArmyId, Slot};
use h4_state::map::{Content, ObjectId, SeaFind};
use h4_state::GameState;

use crate::artifacts::ArtifactPool;
use crate::equipment;
use crate::objects::{give, VisitEvent};
use crate::random::GlobalRandom;
use crate::tables::Tables;

/// [`crate::artifacts::LEVELS`]: what chests and survivors have is of this one.
const TREASURE: usize = 1;

const GOLD: usize = 0;
const WOOD: usize = 1;

/// What is in an object of the map with this type and subtype, if it is one of those in the sea.
/// `text` is what the map maker wrote for it. `None` too if the map has no artifact for it.
pub fn draw(
    type_name: &str,
    major: &str,
    text: Option<&str>,
    artifacts: &mut ArtifactPool,
    rng: &mut GlobalRandom,
) -> Option<SeaFind> {
    Some(match (type_name, major) {
        // the more wood, the less gold (`31ad60`)
        ("flotsam", _) => {
            let wood = (rng.next() % 6) as i32 + 5;
            SeaFind::Flotsam { gold: (10 - wood) * 100, wood }
        }
        // the same chances as for a chest on land (`69330`)
        ("treasure", "sea_chest") => match rng.next() % 10 {
            9 => SeaFind::ArtifactChest { artifact: artifacts.pick_level(TREASURE, rng)? },
            roll => SeaFind::GoldChest { gold: 1000 + (roll / 3) as i32 * 500 },
        },
        // `44190`
        ("shipwreck_survivor", _) => SeaFind::Survivor { artifact: artifacts.pick_level(TREASURE, rng)? },
        ("ocean_bottle", _) => SeaFind::Bottle { text: text.unwrap_or_default().to_string() },
        _ => return None,
    })
}

/// An army of a player has come (`31af60`, `68910`, `43870`, `67360`). It takes what there is, and
/// the object is gone; only an artifact waits for a hero, as everywhere in our rules (in the game
/// creatures carry artifacts too).
pub(crate) fn take(state: &mut GameState, army: ArmyId, object: ObjectId, tables: &Tables) -> VisitEvent {
    let Some(Content::SeaFind(find)) = state.object(object).map(|o| o.content.clone()) else { return VisitEvent::Nothing };
    let Some(visitor) = state.army_mut(army) else { return VisitEvent::Nothing };
    let owner = visitor.owner;
    let mut materials = Vec::new();
    match &find {
        SeaFind::Flotsam { gold, wood } => materials.extend([(GOLD, *gold), (WOOD, *wood)]),
        SeaFind::GoldChest { gold } => materials.push((GOLD, *gold)),
        SeaFind::ArtifactChest { artifact } | SeaFind::Survivor { artifact } => {
            let finder = equipment::finder(&visitor.army).and_then(|slot| visitor.army.slots[slot].as_mut());
            let Some(Slot::Hero(hero)) = finder else { return VisitEvent::NeedsHero };
            equipment::give(hero, *artifact, &tables.artifacts);
        }
        SeaFind::Bottle { .. } => {}
    }
    for (material, amount) in materials {
        if let Some(color) = owner {
            give(state, color, material, amount);
        }
    }
    state.remove_object(object);
    VisitEvent::FromTheSea(find)
}
