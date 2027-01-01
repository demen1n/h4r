//! Regression tests over the real game data (skipped when the game isn't installed).
//!
//! Reading a file to its last byte proves only that the structure is right. Where we can,
//! these tests also check that the values make sense: sizes in range, references pointing at
//! resources that exist, counts matching what we found earlier. The expected counts are for
//! the Russian Buka 3.0 install described in CLAUDE.md; another release may differ.

mod common;

use common::{assert_no_failures, names_with_prefix, resources};
use h4_formats::adv_actor::AdvActorModel;
use h4_formats::archive::{data_dir, Archive, LOAD_ORDER};
use h4_formats::animation::Animation;
use h4_formats::bitmap_raw::BitmapRaw;
use h4_formats::castle::CastleLayout;
use h4_formats::combat_object::CombatObject;
use h4_formats::font::Font;
use h4_formats::sound::{Sound, SoundFormat};
use h4_formats::sprite::{read_bitmap_group, ActorSequence, Layer};
use h4_formats::strings::StringTable;
use h4_formats::terrain::{column_height, Metatile, METATILE_SIZE, TILE_HEIGHT, TILE_WIDTH};
use h4_formats::transition::{Transitions, MAP_MASK_SETS, MASK_CODES};

const ACTOR_SEQUENCES: usize = 13_336;
// All archives together; the base game alone has fewer.
const ADV_ACTORS: usize = 154;
const TERRAINS: usize = 61;
const TRANSITION_SETS: usize = 15;
const MASKS_PER_SET: usize = 93;
const STRING_TABLES: usize = 5;
const FONTS: usize = 21;
/// Main menu backgrounds: three screen sizes in each of `heroes4`, `storm` and `x2`.
/// `animation.*` in the load order, aliases included.
const ANIMATIONS: usize = 325;
const BITMAP_RAWS: usize = 9;
/// Six alignments with a fort, a citadel and a castle each, and the garrison of the map.
const CASTLES: usize = 19;
/// Sounds in all archives together (`updates.h4r` here has 178 quieted spell sounds added,
/// see CLAUDE.local.md; an untouched install has fewer).
const SOUNDS_AT_LEAST: usize = 1000;
/// Sounds whose unknown header u16 is not 1.
const SOUND_UNKNOWN_EXCEPTIONS: &[&str] =
    &["sound.castle.chaos.die.h4d", "sound.Voice_Over.H4x1_campaign_3_prologue.h4d"];

// Oddities of the game's own data, not of our readers. Listed by name so that anything new
// still fails the tests.

/// Sequences whose shadows don't come one per frame: the Armageddon missile has 6 frames and
/// a single shadow.
const SHADOW_COUNT_EXCEPTIONS: &[&str] =
    &["actor_sequence.armageddon_missile.Missile.h4d", "actor_sequence.missile.armageddon.Missile.h4d"];

/// adv_actor models that name animations which aren't in any archive. The placeholder
/// "Random Hero" has a `fidget` action pointing at `stand` sequences it doesn't have.
const MISSING_SEQUENCE_EXCEPTIONS: &[&str] = &["adv_actor.hero.Random Hero.h4d"];

/// Aliases whose target doesn't exist: `layers.sample_cursor` points at
/// `layers.cursor.sample_cursor`, which no archive contains.
const BROKEN_ALIASES: &[&str] = &["layers.sample_cursor.h4d"];

/// A layer's rectangle must not be inside out, and its offset must be within reason.
fn check_layer(name: &str, layer: &Layer, failures: &mut Vec<String>) {
    let r = layer.rect;
    if !layer.is_empty() && (r.width() <= 0 || r.height() <= 0) {
        failures.push(format!("{name}: layer {:?} has an empty or inverted rect {r:?}", layer.name));
    }
}

#[test]
fn actor_sequences() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "actor_sequence.");
    assert_eq!(names.len(), ACTOR_SEQUENCES, "number of actor_sequence resources");

    let mut failures = Vec::new();
    for name in names {
        let seq = match res.read(name).and_then(|d| ActorSequence::read(&d)) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        if seq.frames.is_empty() {
            failures.push(format!("{name}: no frames"));
        }
        // Shadows, when present, come one per frame (`shadow NNN` next to `frame NNN`).
        let shadows_ok = seq.shadows.is_empty() || seq.shadows.len() == seq.frames.len();
        if !shadows_ok && !SHADOW_COUNT_EXCEPTIONS.contains(&name) {
            failures.push(format!("{name}: {} frames but {} shadows", seq.frames.len(), seq.shadows.len()));
        }
        for layer in seq.frames.iter().chain(&seq.shadows) {
            check_layer(name, layer, &mut failures);
        }
        let (x, y) = seq.offset;
        if x.abs() > 4096 || y.abs() > 4096 {
            failures.push(format!("{name}: implausible offset {:?}", seq.offset));
        }
    }
    assert_no_failures("actor sequences", &failures);
}

#[test]
fn adv_actors_reference_existing_sequences() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "adv_actor.");
    let mut parsed = 0;
    let mut failures = Vec::new();
    for name in &names {
        let model = match res.read(name).and_then(|d| AdvActorModel::read(&d)) {
            Ok(m) => m,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        parsed += 1;
        if model.actions.is_empty() {
            failures.push(format!("{name}: no actions"));
        }
        for action in &model.actions {
            if action.frames_per_second == 0 {
                failures.push(format!("{name}: action {:?} has 0 frames per second", action.name));
            }
            for seq in action.sequences.iter().filter(|s| !s.is_empty()) {
                let full = format!("actor_sequence.{seq}.h4d");
                if res.entry(&full).is_none() && !MISSING_SEQUENCE_EXCEPTIONS.contains(name) {
                    failures.push(format!("{name}: action {:?} refers to missing {full}", action.name));
                }
            }
        }
    }
    assert_no_failures("adv_actor models", &failures);
    assert_eq!(parsed, ADV_ACTORS, "number of adv_actor resources");
}

#[test]
fn terrain_metatiles() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "terrain.");
    assert_eq!(names.len(), TERRAINS, "number of terrain resources");

    let mut failures = Vec::new();
    for name in names {
        // `Metatile::read` itself insists on consuming the file exactly.
        let metatile = match res.read(name).and_then(|d| Metatile::read(&d)) {
            Ok(m) => m,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        assert_eq!(metatile.tiles.len(), METATILE_SIZE * METATILE_SIZE);
        // Every pixel a tile draws must lie inside its diamond: the runs of each column have to
        // add up to that column's height. Draw on a canvas twice as tall to catch overruns.
        let mut drawn_pixels = 0;
        for (i, tile) in metatile.tiles.iter().enumerate() {
            let mut canvas = vec![0u8; 4 * TILE_WIDTH * 2 * TILE_HEIGHT];
            metatile.draw_tile(tile, &mut canvas, TILE_WIDTH, 0, 0);
            for (p, px) in canvas.as_chunks::<4>().0.iter().enumerate() {
                if px[3] == 0 {
                    continue;
                }
                drawn_pixels += 1;
                let (x, y) = (p % TILE_WIDTH, p / TILE_WIDTH);
                let h = column_height(x);
                let top = (TILE_HEIGHT - h) / 2;
                if y < top || y >= top + h {
                    failures.push(format!("{name}: tile {i} draws outside its diamond at ({x}, {y})"));
                    break;
                }
            }
        }
        if drawn_pixels == 0 {
            failures.push(format!("{name}: every tile is transparent"));
        }
    }
    assert_no_failures("terrain metatiles", &failures);
}

#[test]
fn transition_masks() {
    let Some(res) = resources() else { return };
    let data = res.read("transition.Transitions.h4d").expect("read transitions");
    // `Transitions::read` itself insists on consuming the file exactly.
    let t = Transitions::read(&data).expect("parse transitions");
    assert_eq!(t.sets.len(), TRANSITION_SETS);

    let mut failures = Vec::new();
    for (set, codes) in &t.order {
        if codes[..] != MASK_CODES {
            failures.push(format!("{set:?}: the masks are in another order"));
        }
    }
    for (set, masks) in &t.sets {
        let known = ["land ", "road ", "water ", "river ", "water_to_land ", "land_to_water "];
        if !known.iter().any(|k| set.starts_with(k)) {
            failures.push(format!("unexpected set name {set:?}"));
        }
        // The map is keyed by code, so this also says that no code appears twice.
        if masks.len() != MASKS_PER_SET {
            failures.push(format!("{set:?}: {} distinct masks", masks.len()));
        }
        for (code, mask) in masks {
            // One digit 0..=4 per corner (see `transition::corner_code`), so 0..=4444.
            let digits_ok = (0..4).all(|i| code / 10i32.pow(i) % 10 <= 4);
            if !(0..=4444).contains(code) || !digits_ok {
                failures.push(format!("{set:?}: mask code {code} is not four corner digits"));
            }
            let covered = (0..TILE_WIDTH).flat_map(|x| (0..TILE_HEIGHT).map(move |y| (x, y)));
            if covered.filter(|&(x, y)| mask.alpha(x, y) > 0).count() == 0 {
                failures.push(format!("{set:?}: mask {code} covers nothing"));
            }
        }
    }
    // Maps refer to masks by one of 20 set numbers and a position in the set.
    for (n, set) in MAP_MASK_SETS.iter().enumerate() {
        if t.order.get(*set).map(Vec::len) != Some(MASKS_PER_SET) {
            failures.push(format!("map mask set {n} names {set:?}, which has no {MASKS_PER_SET} masks"));
        }
    }
    assert_no_failures("transition masks", &failures);
}

#[test]
fn bitmap_groups() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "layers.");
    assert!(!names.is_empty(), "no layers.* resources");
    let mut failures = Vec::new();
    for name in names.into_iter().filter(|n| !BROKEN_ALIASES.contains(n)) {
        match res.read(name).and_then(|d| read_bitmap_group(&d)) {
            Ok(layers) => {
                for layer in &layers {
                    check_layer(name, layer, &mut failures);
                }
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    assert_no_failures("bitmap groups", &failures);
}

#[test]
fn broken_aliases_are_still_broken() {
    let Some(res) = resources() else { return };
    // If one of these starts working (a different install, or a bug in alias handling),
    // the exception list above is out of date.
    for name in BROKEN_ALIASES {
        assert!(res.entry(name).is_some(), "{name} is no longer in the archives");
        assert!(res.read(name).is_err(), "{name} now resolves; remove it from BROKEN_ALIASES");
    }
}

#[test]
fn string_tables() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "strings.");
    assert_eq!(names.len(), STRING_TABLES, "number of strings.* resources");

    let mut failures = Vec::new();
    for name in names {
        let table = match res.read(name).and_then(|d| StringTable::read(&d, name)) {
            Ok(t) => t,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        // `read` already checked that the index lists exactly the rows with a key and a text.
        // Here: every key is found, and gives the text listed first for it in the index
        // (keys compared ignoring Latin case, as `get` does).
        for (key, _) in table.entries() {
            let first = table.entries().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, text)| text);
            if table.get(key) != first {
                failures.push(format!("{name}: key {key:?} not found"));
            }
        }
        if table.entries().count() == 0 {
            failures.push(format!("{name}: no entries"));
        }
    }
    assert_no_failures("string tables", &failures);
}

#[test]
fn fonts() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "font.");
    assert_eq!(names.len(), FONTS);
    let mut failures = Vec::new();
    for name in &names {
        match res.read(name).and_then(|d| Font::read(&d)) {
            Ok(f) => {
                // every font goes up to the last character of cp1251, the Russian "я"
                let last = f.first as usize + f.glyphs.len() - 1;
                let even = f.glyphs.iter().all(|g| g.height == f.line_height);
                if last != 0xff || !even || f.baseline >= f.line_height {
                    failures.push(format!("{name}: last character {last:#x}, equal heights: {even}"));
                }
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    assert_no_failures("fonts", &failures);
}

#[test]
fn animations() {
    let Some(res) = resources() else { return };
    let names: Vec<_> = res.names().filter(|n| n.to_lowercase().starts_with("animation.")).collect();
    let mut failures = Vec::new();
    for name in &names {
        // Reading fails if anything is left at the end of the file.
        match res.read(name).and_then(|d| Animation::read(&d)) {
            Ok(a) if a.milliseconds == 0 => failures.push(format!("{name}: no time for a picture")),
            Ok(_) => {}
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    assert_eq!(names.len(), ANIMATIONS);
    assert_no_failures("animations", &failures);
}

#[test]
fn castles() {
    let Some(res) = resources() else { return };
    let names = names_with_prefix(&res, "castle.");
    assert_eq!(names.len(), CASTLES, "number of castle resources");
    let mut failures = Vec::new();
    for name in names {
        let castle = match res.read(name).and_then(|d| CastleLayout::read(&d)) {
            Ok(castle) => castle,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        for part in &castle.parts {
            // Every part names a model that exists and can be read, and stands on the field of
            // 102x102 cells (one wall of the chaos citadel begins a cell outside of it).
            let model = format!("combat_object.{}.h4d", part.model);
            if let Err(e) = res.read(&model).and_then(|d| CombatObject::read(&d)) {
                failures.push(format!("{name}: {model}: {e}"));
            }
            let (x, y) = part.position;
            if !(-16..102 * 16).contains(&x) || !(-16..102 * 16).contains(&y) {
                failures.push(format!("{name}: {} is at {x},{y}", part.model));
            }
        }
        // Each of them has a gate that can be broken.
        if !castle.parts.iter().any(|p| p.model.ends_with("gate.intact")) {
            failures.push(format!("{name}: no gate"));
        }
    }
    assert_no_failures("castles", &failures);
}

#[test]
fn bitmap_raws() {
    // Check `resources()` first: it skips the test (with a message) when there is no game.
    if resources().is_none() {
        return;
    }
    // Every archive's copy, not only the visible ones: each expansion has its own menu.
    let dir = data_dir(None);
    let mut failures = Vec::new();
    let mut count = 0;
    for archive_name in LOAD_ORDER {
        let path = dir.join(archive_name);
        if !path.exists() {
            continue;
        }
        let archive = Archive::open(&path).unwrap();
        let entries = archive.entries.iter().filter(|e| e.alias.is_none());
        for entry in entries.filter(|e| e.name.to_lowercase().starts_with("bitmap_raw.")) {
            count += 1;
            let name = format!("{archive_name}: {}", entry.name);
            match archive.read(entry).and_then(|d| BitmapRaw::read(&d, &name)) {
                Ok(b) => {
                    // The name ends with the screen width: menu.main.0800 is 800x600.
                    let size = match entry.name.to_lowercase().trim_end_matches(".h4d").rsplit('.').next() {
                        Some("0800") => (800, 600),
                        Some("1024") => (1024, 768),
                        Some("1280") => (1280, 1024),
                        _ => (0, 0),
                    };
                    if (b.width, b.height) != size || b.unknown != 1 {
                        failures.push(format!("{name}: {}x{}, first u32 {}", b.width, b.height, b.unknown));
                    }
                }
                Err(e) => failures.push(format!("{name}: {e}")),
            }
        }
    }
    assert_eq!(count, BITMAP_RAWS, "number of bitmap_raw resources in all archives");
    assert_no_failures("bitmap_raw pictures", &failures);
}

#[test]
fn sounds() {
    if resources().is_none() {
        return;
    }
    // Every archive's copy: later archives hold originals that earlier ones replace.
    let dir = data_dir(None);
    let mut failures = Vec::new();
    let mut count = 0;
    for archive_name in LOAD_ORDER {
        let path = dir.join(archive_name);
        if !path.exists() {
            continue;
        }
        let archive = Archive::open(&path).unwrap();
        let entries = archive.entries.iter().filter(|e| e.alias.is_none());
        for entry in entries.filter(|e| e.name.to_lowercase().starts_with("sound.")) {
            count += 1;
            let name = format!("{archive_name}: {}", entry.name);
            match archive.read(entry).and_then(|d| Sound::read(&d, &name)) {
                Ok(sound) => {
                    if sound.unknown != 1 && !SOUND_UNKNOWN_EXCEPTIONS.contains(&entry.name.as_str()) {
                        failures.push(format!("{name}: unknown u16 is {}", sound.unknown));
                    }
                    // MP3 data starts with a frame (0xFF and three more set bits) or an ID3 tag.
                    let frame = matches!(sound.data[..], [0xff, second, ..] if second & 0xe0 == 0xe0);
                    let mp3_start = frame || sound.data.starts_with(b"ID3");
                    if sound.format == SoundFormat::Mp3 && !mp3_start {
                        failures.push(format!("{name}: MP3 data doesn't start with a frame"));
                    }
                }
                Err(e) => failures.push(format!("{name}: {e}")),
            }
        }
    }
    assert!(count >= SOUNDS_AT_LEAST, "only {count} sound resources");
    assert_no_failures("sounds", &failures);
}
