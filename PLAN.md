# Plan: an open engine for Heroes of Might and Magic IV

English · [Русский](PLAN.ru.md)

24 October 2026, updated 31 October

## Goal and scope

The goal is an open engine that runs the original Heroes IV (with its expansions) natively on Mac, Windows and Linux, without Wine, with the same rules and the same look.

- **Data** comes from a purchased copy of the game: `.h4r` archives, `.h4c` maps, video, music. The engine only reads it and does not distribute it.
- **Code** is our own, in Rust. The decompiled exe serves as a specification: it tells us how the game works, but we don't copy it into the repository.
- **Accuracy**: rules, formulas and AI behavior as in the original. Improvements (widescreen, quality of life, bug fixes) are separate settings, off by default.
- **"Done"** means any single map from the installation and the expansion campaigns can be played through, against the AI and in hot-seat, and saves work. What exactly that means and how it's checked is in the "Milestones and version 1.0" section.

Out of scope at the start: compatibility with the original's saves, multiplayer, a map editor. They belong to the last stage and do not block version 1.0.

## What's already done

The foundation is in place: we read most of the graphics and data, the exe is annotated in Ghidra, and there is a working Rust map prototype. Everything lives in `~/Documents/projects/h4r` (git).

| Part | State |
| --- | --- |
| `.h4r` archives | read in full, load order and aliases as in the game |
| Tables (creatures, spells, skills, artifacts, buildings, heroes) | 13 of 13 in TSV |
| Creature and hero animations (`actor_sequence`) | 13,336 of 13,336, with shadows and anchor point |
| Map animation descriptions (`adv_actor`) | 154 of 154: speeds, step lengths |
| Interface (`layers`) | read |
| Fonts (`font`) | 21 of 21, line breaking checked against the executed exe |
| Terrain (`terrain`) | 61 of 61, tiling rule found |
| Terrain transitions | format and mask codes worked out, priority from the exe |
| `heroes4.exe` in Ghidra | ~55k functions, 5293 names transferred from the English version |
| Mechanics | combat damage formula, both random number generators bit for bit, ability and terrain type enums |
| Map start (`h4-rules`) | random objects, heroes and stack sizes by the exe's rules, pass order as in the game (`decomp/placement.md`) |
| State model and map rules | `h4-state` (`GameState`), army movement, end of turn and new day, neutral monster growth by the exe; an attack is a battle on a battlefield, the player fights by hand and the computer moves the others |
| `h4-game` prototype | vertical slice on real `.h4c` files: plays on `GameState` through `h4-rules` (movement, attack, battle, outcome, towns, mines and finds, saves, victory, hot-seat); terrain as a block mosaic like the game and from stored transitions, roads, lighting and terrain elevation from heights as in the exe, objects, armies, heroes with their own models |

Side results for playing under Wine: a fast `Mp3dec.asi` (the h4-mp3dec-fast repository), quieter spell sounds, windowed mode.

Tests exist (`cargo test --workspace --locked`, 96 tests: formats in `h4-formats`, rules in `h4-rules`, plus `h4-state` and `h4-game`): runs over game data (all animations, `adv_actor`, terrain, transitions, `layers`; skipped without the game) and negative tests on synthetic bytes: truncated and corrupted files return an error, and sprite and tile rendering doesn't crash on bad offsets. `.github/workflows/ci.yml` was added: builds all targets and runs tests without game data on macOS, Linux and Windows with Rust 1.99.1; a CI status badge was added to the README (the result of a remote run wasn't checked here). There is no logging yet (messages go through `eprintln!`).

## Architecture and stack

Decision: Rust, a workspace of several crates. The main principle is that the game rules know nothing about graphics: that way they can be tested and verified against the exe, and the graphics library can be swapped without touching the mechanics.

```mermaid
flowchart TD
    data["Data from a purchased copy<br/>.h4r, .h4c, video, music"] --> formats["h4-formats<br/>archives, sprites, terrain, maps"]
    exe["heroes4.exe in Ghidra<br/>debug map, RTTI, decompilation"] --> spec["Specification<br/>decomp/*.md, CLAUDE.md"]
    formats --> state["h4-state<br/>world, players, heroes, armies, objects"]
    state --> rules["h4-rules<br/>combat, map, towns, AI, saves<br/>no graphics, runs in tests"]
    spec -- logic --> rules
    bench["Comparison testbench (minimal)<br/>separate tool, exe x86 code in Unicorn"] -- verification --> rules
    rules --> game["h4-game<br/>rendering, input, interface, sound<br/>macroquad: Metal, DirectX, OpenGL"]
    formats --> game
    state --> game
    formats --> tools["h4-viewer and examples<br/>animation viewer, PNG dumps"]
```

Currently there are `h4-formats`, `h4-state` (the state model), `h4-rules` (damage, random number generators, random object placement, building state from a map, army movement, end of turn, battles), `h4-game` (plays on `GameState`) and `h4-viewer`; the minimal comparison testbench already exists (`tools/testbench`). macroquad is enough for a 2D game of this level; if it gets too tight, the replacement is SDL3 or wgpu, and only `h4-game` changes.

Subsystem boundaries:

| Subsystem | Responsible for | Does not do |
| --- | --- | --- |
| `h4-formats` | reading and decoding game files | game decisions |
| state model (tentatively `GameState`) | world data: map, players, heroes, armies, objects, resources, towns | rules and rendering |
| `h4-rules` | rules and state transitions: action → new state + events | draws nothing and reads no input |
| `h4-game` | rendering, input, interface, sound | doesn't decide battle outcomes and holds no critical rules: only shows state and sends actions to the rules |
| verification tools | tests, comparison with the exe, diagnostics | aren't part of the regular game build |

The state model was split out before full stage 4: combat and the vertical slice already work with armies and heroes. The first version is the `h4-state` crate: plain structs, no rules and no dependencies; `h4-game` already plays on it (`World` remains only for generating the test map). The concrete structure (plain structs or ECS) is chosen once the scope is clear, not in advance. Our own save format is a serialization of the same model with a version number; the version goes in right away, even if user-facing saves come later.

## Stage 1 — data formats

The stage is closed when every resource in the archives reads without errors and the images match the game. The work runs in parallel with the other stages: each format is worked out when it becomes needed.

| Resource | Count | Why it's needed | When |
| --- | --- | --- | --- |
| `adv_object` | 2767 | map objects: trees, mountains, buildings, treasures | stage 2 |
| roads and rivers with `road`/`river` masks | — | smooth roads and rivers | stage 2 |
| `.h4c` maps | 106 maps | real maps and campaigns | stage 3 |
| `combat_actor`, `combat_object`, `battlefield_preset_map` | 158 + 1048 + 24 | combat: creatures, obstacles, battlefield backgrounds | stage 4 |
| `castle` (read) | 19 | walls, towers and gates of a siege (not town screens, as we thought) | stage 4 |
| `strings.*`, `bitmap_raw`, fonts (all read) | 5 + 3 + 21 | interface texts, menu backgrounds, labels | stage 6 |
| sound (PCM/MP3), Bink video | 1028 sounds, videos | sound is already understood; Bink via a ready-made decoder or ffmpeg | stage 9 |

The method is the same as before: look at the bytes, find the function that reads it in the exe (by cross-references and RTTI), decompile it, write a reader in `h4-formats` and run it over all files of that type.

A format counts as worked out at one of three levels, and the registry records the level reached:

1. **Structural**: files read safely: lengths, offsets and array sizes are checked, reading doesn't go out of bounds, and anything left after parsing is explained (`terrain` and `transition` are already checked to read "exactly to the end").
2. **Semantic**: fields, coordinates, identifiers and references mean what we think they do: checked against the game's code, by data consistency (e.g. references to existing resources, coordinates inside the map) or by comparison with the original. Reading to the last byte doesn't prove this on its own.
3. **In use**: the resource is displayed correctly or applied by the logic; confirmed by comparison with the game.

The format registry is `FORMATS.md`: resource type, game versions, level, how it was checked, known limitations.

Unknown data. A reader must not crash: it returns an error with the resource name, the offset and what was expected. Skipping an unknown object and reading on is allowed only if the format gives its length (as with `.h4r` entries); for formats without lengths (`.h4c` as we currently understand it), an unknown object type is a map reading error, not a silent skip.

## Stage 2 — adventure map (rendering)

The result of the stage is a map that can't be told apart from the original in a screenshot. On a test map for now, without game rules.

1. Map objects (`adv_object`): trees, mountains, rocks, buildings, resources. They have a footprint on the map (which tiles are occupied) and an entry tile.
2. Depth sorting: objects, heroes and creatures in one list, correct overlap.
3. Roads and rivers through their mask sets.
4. Fix the questionable parts of transitions: stair-stepped shallows, mask variant selection. The source of truth is the decompiled `transition_calculator.cpp`.
5. The underground level and switching between levels.
6. Fog of war: the game has its own masks. Done (#33): `decomp/fog.md`.
7. Object animations (windmills, whirlpools), player flags on objects and heroes.
8. Hero path arrows, cursors, the minimap.
9. Relief: lighting and elevation of terrain, objects and armies from vertex heights (`decomp/heights.md`).

Done: 1, 2 (order by depth columns, our own rule), 3 (roads and rivers via masks; on real maps, those stored in the map), 5 (`H4_LEVEL` at startup, `U` switches the level in game; #32), 6 (#33), 9 (except bridges). Object animations and the owners' flags on objects exist, flags on heroes don't.

Criterion: screenshots of the same place in the original and in ours match pixel for pixel or nearly so (after stage 3, once it's the same map).

Stages 2 and 3 are interleaved rather than strictly sequential: we don't wait for the test map to be perfect before taking on real ones. The cycle is:

1. an artificial test map (exists);
2. reading a minimal real map, made in the editor, with one or two objects;
3. displaying what was read;
4. comparing with the original and fixing discrepancies;
5. extending to all installed maps.

## Stage 3 — original `.h4c` maps

The result: any of the 106 installed maps opens and is shown in full: terrain, objects, towns, heroes, monsters. This is the hardest format: a map is a sequential serialization of the whole state, and to reach the tiles you have to read everything before them exactly.

1. Header: `H4CAMPAIGN` + gzip (already known), then description, sizes, players, victory conditions.
2. Decompile `t_adventure_map::read` and all the `read` functions it calls. Versioning matters: fields were added from version to version (base game, Gathering Storm, Winds of War).
3. Tiles: terrain type + subtype, roads, rivers, transitions, height.
4. Objects: ~70 `t_adv_*` classes, each with its own `read`. We start with simple ones (decorations, resources); complex ones (towns, scripted objects) come last.
5. Map scripts (~120 `t_script_*` classes) are only read and skipped at this stage, and executed at stage 8.
6. Test: all 106 maps read to the last byte, as animations do now. This is necessary but not sufficient: we also check the meaning (map sizes match the declared ones, object coordinates are inside the map, resource references exist) and verify the display against the original.

The `.h4c` format reads sequentially to the end on all 106 maps (header, events, scripts, objects, tiles); the meaning of many fields is still unknown and gets confirmed as they are used.

Risk: one misread structure throws off everything after it. The map editor from the installation helps: you can save minimal maps and compare files before and after a single change.

## Checkpoint — vertical slice

An early end-to-end scenario that checks that subsystems fit together, long before each of them is ready: a small map, a hero and an object or town, passing the turn, the hero attacks a monster, a battle starts, and the battle's result (losses, experience, the monster gone) is written back into the map state.

The slice is complete on the artificial map and real `.h4c` files: `GameState`, movement, attack, a battle on a battlefield (#75), by hand or automatic (#239), recording losses and experience, end of turn and hot-seat; automation via `H4_ORDERS` + `H4_SCREENSHOT`. This is an integration check, not a measure of how complete the combat rules are.

## Stage 4 — combat

The result: a battle between two armies by the original rules, human against human at first. Combat is self-contained, so it can be done in parallel with the map and built as a separate "pick two armies and fight" sandbox.

1. Battlefield: the background (`battlefield_preset_map`, terrain from metatiles), the cell grid, obstacles (`combat_object`, `table.combat_obstacles`).
2. Creatures on the field: `combat_actor` (like `adv_actor`, but for combat), size on the grid (native rounded footprint 3–7 small cells in diameter), attack, reaction and death animations.
3. Turn queue by speed, wait, defend, morale.
4. Movement with pathfinding, zones of control, fliers.
5. Attack: the damage formula already exists (attack/defense, limits 0.05–20, wards, fire/cold), retaliation, shooting with distance and obstacle penalties, luck.
6. Creature abilities: 86 of them (the enum is already known), taken one at a time from `attack.cpp`, `combat_creature.cpp` and others. Which creature has which is known: no game table lists it, the exe builds the lists in a static initializer (`2545f0`, copied into the creature traits by `255d60`); `h4_rules::abilities::of_creature` holds them, read from the exe by `tools/testbench/creature_abilities.py` and checked in CI.
7. Spells: numbers and flags from `table.Spells`, special ones as separate classes (`fireball.cpp`, `mass_spell.cpp`, `chain_lightning.cpp`…). A long tail that runs in parallel with the other stages.
8. Heroes in combat: in Heroes IV they are regular combat participants with their own attacks.
9. Siege: walls, gates, towers (#74). Battles for fortified towns are sieges: walls, moat, the gate that opens and breaks, defenders at the wall (#431), shooters in the towers (#223, `decomp/siege.md`). Its rules are checked by running the exe's code (#70). Walls and towers that hide the active unit or a target are translucent (#433). Not yet: garrisons with walls (#437).
10. Battle outcome: losses, experience, resurrection, surrender and retreat.

The combat rules live in the rules crate without graphics, so they can be run by the thousands in tests and compared with the original.

For reproducibility, combat is built this way from the very start:

- battle state + the list of player actions fully determine the result for a given source of randomness; randomness is passed to the rules explicitly (a seeded generator), not taken from a global one;
- the rules write a simple event log ("stack's turn", "37 damage to stack 2", "fire shield triggered"): it shows which effect changed the state and how;
- any discrepancy found is saved as a minimal scenario (initial state, seed, actions) and becomes a test.

The original's random number generators are restored bit for bit (`decomp/random.md`, `h4-rules/src/random.rs`): the global one is seeded with `time()`, the combat one takes a number by index from (id, id, purpose, counter). This makes verification against the exe possible but doesn't guarantee it: the seed, the counters and the call order must match too, and so far that has been checked only on code, not in a live battle. The global RNG is verified on 8 seeds of 256 numbers each; the combat RNG on 16 sequences. With modulus 1, a cache quirk was found and preserved that can make small indices depend on the order of rolls; whether this modulus occurs in a real battle is still unknown.

Started 31 October: the `combat_actor` v5/v6 reader, all 158 visible resources with nothing left over; checks of ordinary references and animation decoding, a `--combat` viewer mode with frame rate and directions from the descriptions. The derived animations `full_walk`/`wait_and_base` and the meaning of some fields still need research (`decomp/combat_actor.md`). Battlefield (1 November): readers for `battlefield_preset_map` (24 resources) and `combat_object` (1048 resources), all with nothing left over. Restored from the exe and verified with vectors: battlefield map values (overlay codes 0/1/2/255 and the on-bridge battle context), cell centers, the cell occupancy check, round obstacle masks, splitting of composite obstacles with image cropping (`decomp/battlefield.md`, `decomp/combat_object.md`). The `h4-battlefield` viewer shows the background, the grid and a manually placed obstacle. Automatic obstacle placement (`t_combat_obstacle_placer`) is ported and matched the original on 48 scenarios (`decomp/obstacle_placement.md`), and so is its final pass (`t_combat_obstruction_finder`, `h4_rules::obstruction`): a search for the biggest creature finds places a small one could reach only through scenery and clears 7×7 squares along the way, removing ordinary obstacles; executed in Unicorn on 24 fields (99 cleared paths, 361 removed segments), the viewer drops those segments. Not done: the meaning of the two ones in the battlefield map header, the original's exact depth sorting (the viewer has a shared geometric segment queue); deployment of armies in a normal battle was added in #57; the on-screen look isn't verified against the original. A first playable battle exists (#59): the `h4-sandbox` binary fights two armies by hand through `BattleState` (deployment, initiative, moves, approach and strike with retaliation, shots, facing); a shooter's target shoots back (#172, `ranged_attack`, `decomp/return_fire.md`: at the same time as the first shot, once a round, after it with `ranged_first_strike`; read from the disassembly). The battle places its own scenery (#56, `BattleState::place_scenery`): the placer rolls the battle's dice (logged and replayed from snapshots; the same choice and removed segments as the exe on the 24 vector scenarios), the segments go on the battle's field, the ways to cut-off places are cleared; the sandbox fights among these obstacles, with shot penalties from the field and terrain costs (shrubs); its stacks have their creatures' real abilities (flying, teleport, ranged, long weapon, hydra strike, no retaliation and the damage abilities wherever the ported rules ask); no spells yet, and abilities whose rules aren't ported do nothing; morale comes from the army's alignments and the losses (below).

State model #53: `h4_rules::battle::BattleState` is created from two `MapArmy` and a prepared field. It stores participants/slots, copies of stats, stack wounds and shots, explicit placement, a queue with native initiative or fixture order, the RNG with its counters/cache, and a log. A JSON snapshot can be restored without the game and continued with the same rolls and events. Initial positions in a normal battle and compression of the three formations are implemented in #57 (`decomp/deployment.md`); initiative, wait and defend were added in #60 (`decomp/initiative.md`, 1619 exe fixtures); the morale itself in #61 (`battle::morale`, `decomp/morale.md`, 2928 exe fixtures): the getter `1efbd0` (sorrow, spiritual fervor, undead and mechanical, morale and despair spells, ±10), the army's morale from its alignments (`23fe40`: 1 plus 0/−1/−2/−5 per alignment present, −2 for undead in a non-death army), and the loss penalty recomputed every round from the second (`176250`: the share of strength lost ×10 minus the enemy's, never above 0); auras (#212) and what fountains gave (`decomp/bonuses.md`) are counted; applying damage to a stack was added in #68 (`decomp/apply_damage.md`, 1800 exe fixtures); the map uses it since #75 (`h4_rules::map_battle`: since #239 the player fights by hand on a battle screen in `h4-game`, the computer plays the others; drawing is shared with the sandbox in `h4-battle-view`); heroes fight as stacks of one (#71, `h4_rules::hero_stats`, `decomp/hero_stats.md`, 600 exe fixtures): hit points, damage, attack, defense, shots and abilities from the level, skills and map bonuses, without artifacts (#106) and what they give their army (#212). Details are in `docs/battle_state.md`. The shot penalty now comes from the battle itself (#175, `battle::fire_field`): `BattleState::shot_penalty` traces the line of fire over the field's cells and units; the cell bit "obstructs shots" (0x20) is set by the objects in the cell (`183720`: the fifth extra byte of a scenery resource — trees, walls, gates, towers, not rocks) and, as in the exe, never cleared; the same recompute explains the "rough" (0x01, shrubs) and "half movement" (0x02, quicksand) bits of the terrain costs. Who stops a shooter from shooting is ported too (#210, `battle::threats`, `decomp/threats.md`, 3000 executed fields): its threat list holds every creature that can act, is an enemy (or a friend with effect 6), stands within reach + 1 cells edge to edge (reach 2, 6 with `long_weapon`) and faces it (a 200° arc, all around with `hydra_strike`); `BattleState::threats_against` answers it, `shot_penalty` uses it. The end of a battle is ported too (#72, `battle::outcome`, `battle::rewards`, `decomp/battle_outcome.md`, 1275 executed fixtures for the numbers): losses and hero wounds go back to the map, a dead hero stays in the winning army, the resurrection skill and necromancy add creatures, experience is scaled by difficulty and shared by level, levels go up; the map's battle stub ends by the same rules. An army can leave a battle (#73, `h4_rules::leaving`, `decomp/leaving.md`, read in the exe but not executed): a retreat saves the heroes, a surrender everybody for gold, and they are at once at the nearest town. Prisoners in towns and choosing skills (#105) are not there yet. There is someone to play against (#124, #125): `battle::action` lists what the active unit can do and carries out the chosen `Action`, and `h4_rules::combat_ai` picks one by trying attacks on copies of the battle with other dice. This AI is a stand-in of ours, not the original's (stage 7); `H4_AI=defender` turns it on in `h4-sandbox`.

A blow does more than damage (#221, #173, `battle::after_hit`, `battle::unit_effects`, `decomp/after_hit.md`): units have effects with a duration and a strength, whose properties come from the spell table (`h4_rules::spells`). Poison (damage every round), curse, the beholder's random curses, weakness, aging, blinding, stun, freeze, the medusa's gaze, devouring, binding, lightning, fire shield and vampires work; a magic mirror sends an effect back; the stunned lose their turn. How effects change attack, defense, damage, speed, luck and resistance is checked against the exe on 532 sets; the order and the dice are read from the disassembly. Creatures' own attack and defense bonuses (#224): 192 vectors. A hypnotized unit fights for the other side (#259, `BattleUnit::controller`). Heroes and creatures cast the ordinary spells of `table.Spells` (#76, `battle::casting`, `decomp/combat_magic.md`; read from the disassembly): cost, power by skills, targets, damage, blessings and curses, mass spells, healing, the magic mirror, and the spells that work on an area (#328, `battle::area_spells`: explosions, clouds, fire ring, burning hands, chain lightning, armageddon). They also summon creatures, make phantoms, raise the dead, resurrect and banish (#329, `battle::summoning`, `decomp/summoning.md`): the newcomers stand beside the caster and act in the same round, and phoenixes are reborn. A sacrifice kills one friendly stack to bring back the dead of another (#337). Displacement and teleport move units, quicksand is drawn on the ground, and sacred ground keeps the dead from being raised (#330, `battle::moving_spells`, `decomp/moving_spells.md`). Cowardice and sanctuary forbid attacks, a martyr takes the damage of another, a guardian angel gives creatures back, divine intervention heals and lifts curses, and enchantments can be stolen (#331, `battle::guarding_spells`, `decomp/guarding_spells.md`). A berserk unit takes no orders and goes for the nearest, friend or foe; it and a hypnotized one are nobody's friends, so both sides may strike them (#269, `battle::hostility`, `battle::berserk`, `decomp/hostility.md`). The player chooses them in the game's spell book, our simple AI tries them like attacks. Shields and effects on hit points (#260) are cast this way too. Effects are shown on the field by the game's spell animations (#261, `decomp/spell_animation.md`), frozen units are blue and stoned ones grey (#267), and the battle panel has the pictures of the last four effects on a unit (#290). The game's plates in the player's color hang over the units, with an arrow for the active one, bars for a hero and rings on the ground (#255, `decomp/battle_labels.md`); G shows the game's grid and where the unit can walk in this turn (`decomp/battle_shading.md`); the mouse shows what a click would do, in how many turns and from which side, and chooses places as in the game (`decomp/battle_cursors.md`); damage, deaths and healing float over the units as numbers (`decomp/battle_messages.md`); a unit that hides the active one or a target is seen through. The minotaur's block is a 30% die on each hit, a blocked hit does no damage at all (`battle::block`); the victim's luck is rolled in melee too; `1ee540` ("30% less", the gaze bonus) turned out to be a forecast for the AI (#176). Heroes help their army (#212, `battle::influence`, `decomp/influence.md`): tactics gives speed and movement, offense and defense percents, leadership luck and morale, the best hero of the side for each number; rivers and quicksand hinder, bushes on native terrain cover; pathfinding and native terrain make moving cheaper (#203).

Battlefield pathfinding #62 (started): the search itself (`20d200`) with the exe's binary heap and its tie order, the occupied-cell phase (+500, the reach of large creatures and `long_weapon`), towers, walls for fliers, footprint cover (`20e640`) and path reconstruction (`20e7b0`) are ported to `h4_rules::battle::path` and matched the original on 500 executed maps (`decomp/combat_path.md`). The template map of a footprint size (`20e900`, `20dfd0`; `battle::path_template`, 600 fields) and the preparation for one creature (`20c7f0`: objects with the expanded footprint, gates, towers, a start in a tower, entry costs; `battle::path_prepare`, 800 cases) are ported and verified too. The combat terrain is ported too (#182, `decomp/terrain_costs.md`): the terrain bits under a footprint (`224f60`) and the creature's terrain cost list (`225320`: half or a quarter of the movement on deep ground, rough terrain 125–200, 25 cheaper at home or with a skilled hero, nothing under terrain walk), executed in Unicorn on 1200 + 1200 cases; the ground of the field comes from the map around the battle (#202, `22bae0`, `battle::ground`, `decomp/battle_ground.md`: 60 executed scenarios, all tiles and vertex heights match) and is drawn from the game's metatiles (#55), lit and raised by its heights, with units, scenery and missiles standing on it (#246, `battle::ground_heights`); the cell flag `0x40` (#201) remains. Still given by the caller: hostility and cowardice, the gate state Creatures face a direction in the state (#189, `decomp/facing.md`): the sides start facing each other, a walker ends facing its last step, a flier or teleporter the straight line it went, a striker (and a retaliator) turns toward its victim, a shooter toward its target before the damage (#192; casters turn in four directions only, #199); when units turn is read from the disassembly, the turning arithmetic (`battle::facing`: `1684a0`, `11ee50` + `11edb0`) is executed in Unicorn on 4000 vectors (#193); snapshot v5. Zones of control #63 are ported and verified: threat footprints (`48b090`: side `size + 2·reach`, a 200° arc in front, 360° with `hydra_strike`), the cells' threat lists (`172000`) and the penalty directions (`172210`: every direction except along the line to each living enemy; fliers held only by fliers; `ignore_zones_of_control`) — `battle::zone_of_control`, 300 executed fields, `zones_for` builds the closure from `BattleState`. Connected to `BattleState` by the move command `battle::move_command::move_unit`: the template and preparation inputs are built from the field and the units, the stopping point is the exe's (`16c4a0`: from the target back, the first point within the movement that isn't occupied) and the path cost of it becomes "moved this turn" (`16c300`, `t_battlefield+0x314`); the melee order with an approach is `approach_and_attack` (`16b850`: strike in place, walk and strike, or only approach when the attack position is beyond the movement; the attack position must be in the attack position list `10c870`, ported to `battle::attack_angles` and verified on 400 executed cases, `decomp/attack_angles.md`); the stop `16c4a0` and the turns to reach `171340` (`turns_to_reach`) are executed in Unicorn on 400 searched maps (`combat_path_stop.py`), the "moved" write is read from the disassembly. The movement points (virtual `+0x18` of the stats, `1ef750`) are ported to `battle::move_points` and executed whole in Unicorn on 1500 cases (#184, `decomp/move_points.md`): `Move` × 100 or 2400 for a hero, plus the army and artifact bonuses, +600 for `sea_bonus` at sea, +900 under haste, halved by aging and again by slow or bind flyer; `BattleState::movement_points` takes the base from the state, the bonuses and effects still come from the caller.

## Stage 5 — adventure map mechanics

The result: a single map can be played through in hot-seat (several people at one computer), without AI. This is the biggest stage in terms of small rules.

1. Turns, days and weeks, player order.
2. Armies: up to 7 stacks, heroes as part of an army, armies without a hero, caravans.
3. Movement points: cost by terrain and roads, the speed of the slowest stack, skills and artifacts. Pathfinding as in the game (`adventure_path_finder.cpp`).
4. Resources and income: gold and 6 rare resources, mines, object capture.
5. Map objects: ~70 types (temples, chests, dwellings, teleporters, sphinxes…). We go from common to rare, with numbers from `table.Adventure Object`.
6. Monsters on the map: attacking, fleeing, joining, weekly growth.
7. Towns: 6 factions, buildings and their requirements (`town.cpp`: `t_requires`, `t_and`, `t_or`), recruiting, the mage guild, the tavern.
8. Heroes: classes, experience and levels, skills and their weights (`table.skills`, `table.skill_weights`), artifacts, the spellbook on the map.
9. Victory and defeat conditions.

Started: 1 (player order, new day, weekly growth; no creature of the month), 4 (resources, income, mines, mills, dwellings, capture), 5 (piles, chests, campfires, artifacts; not the other types), 7 (buildings and requirements, hiring, garrisons, tavern (#103, `decomp/tavern.md`), special buildings without windows (#287), estates and mining (#304); `decomp/economy.md`), 9 (standard conditions only). The map "Beyond the lake" is played by a test from the first day to victory (#280), 3 (step cost, movement points, Dijkstra; with Pathfinding and artifacts; not the game's pathfinding order), 6 (daily growth of neutral stacks; attacking starts a battle, #75). Hero skills (#105): the offer at a new level, requirements, advanced classes and the levels of map heroes match the exe on 1200 cases (`decomp/hero_skills.md`); the choice is made in the game's own window. Artifacts (#106): what each does is read from the exe (424 effects); they work in battle and on the map, except those about magic and the sea (`decomp/artifacts.md`); they are put on and taken off in the hero window (#117, `H`). Magic (#102, #231, #295): towns draw the spells of their guilds, heroes learn them there and with their skills, spell points come back every day (`decomp/magic.md`); the game's spell book and guild book show them; nothing can be cast yet (#76, #107). Altars of knowledge, shrines, libraries and veterans' guilds teach heroes (#284, `decomp/teachers.md`); huts, schools, universities and trees of knowledge give them new skills and levels (#322, `decomp/academies.md`); creature banks grow and are plundered (`decomp/banks.md`). Fountains, stables and other places, and three buildings of towns, give luck, morale, movement and spells for a while (#317, `decomp/bonuses.md`), and so do temples and pathfinders' huts; wells and vortices give spell points back (#363, `decomp/mana.md`). What advanced classes give is not done (#294). Players without a human are played by a simple AI of ours (#126, `h4_rules::map_ai`).

## Stage 6 — interface

The result: all game screens built from the original graphics, with the Russian texts from `text.h4r`. Done alongside stages 4 and 5, since every rule needs some way of being shown.

A full screen system isn't needed for early prototypes. Only the UI foundation is developed alongside the map and combat: mouse and keyboard input, a single coordinate and scaling system, text and image output, clicks and focus, basic windows and tooltips. On Retina and non-standard resolutions we check right away that a click lands on the right element (the prototype already converts mouse coordinates to map tiles with scale taken into account).

The foundation is done (#108): the `h4-ui` crate has interface units (a whole number of real pixels each, at least 800×600 units on a screen), what is under the mouse and clicks, the keyboard focus, and text. Windows and buttons are read from the data with their places (#110, #113), and the battle has the game's panel and results window (#115, `decomp/battle_window.md`).

1. Window system: buttons are done (#110), next are scrolling, lists, right-click tooltips.
2. The original's fonts and cp1251 text output: done (#24, #109).
3. The adventure map frame: heroes and towns panel, resources, date, minimap: done (#114, #37, `decomp/map_window.md`).
4. Screens: hero, spellbook and army exchange (#119, `decomp/army_exchange.md`) town (#116, in a window of any size #439, `decomp/town_window.md`), hiring and the town's troops (#432, `decomp/hire_windows.md`) are done; next are kingdom overview, object dialogs.
5. Combat interface: panel, log, surrender/retreat, results.
6. Main menu, map selection, settings.
7. Screen resolutions: the original targets 800×600–1280×1024; we need scaling for modern and Retina displays without blur.

Window layouts, judging by the names (`layers.dialog.*`), are in the data, so element positions won't have to be fitted by eye. This is an assumption; we'll check it on the very first window.

## Stage 7 — AI

The result: the computer plays as it does in the original, with all its strengths and weaknesses. This is the one part that can't be restored from observation, only from the code.

1. **Combat AI** (`combat_ai.cpp`): the set of actions is already known from the classes (`t_combat_ai_melee_action`, `_ranged_*`, `_spell_*`, `_move_`, `_wait_`, `_defend_`). We need their scores and weights, including spell values. We start with it: it's smaller and immediately gives playable combat against the computer.
2. **Strategic AI** (`adventure_ai.cpp`): the value of objects and goals, threat assessment, hero routes, building and recruiting in towns. The biggest and most tangled piece of code.
3. AI helpers: `t_ai_army_data_cache`, battle simulation for strength estimates (`t_simulated_combat_creature`), spell weights from the AI columns in `table.Spells`.

This is where port accuracy matters most: struct-by-struct annotation in Ghidra, data structures, and checking decisions on identical situations in the original and in ours. So far the original's scores are only partly restored (the action classes are known, but not their weights).

Boundary: the AI receives the state and the list of available actions from the rules and returns the chosen action; the combat and map rules don't depend on the AI implementation. Behind this boundary there are two implementations:

- **a simple basic AI**, for early playability, before stage 7. Done: `h4_rules::combat_ai` in battles (#125) and `h4_rules::map_ai` on the map (#126); it defends its towns against rivals who can reach them (part of #327, measured with `examples/ai_games.rs`), gathers its best creatures in one army against a strong rival and takes more risks the longer a game lasts, so that games end (#456), and events of the map that give resources on certain days work, for it and for people (part of #133);
- **an AI compatible with the original**, the goal of the stage.

Both can output the list of available actions and their scores for diagnostics, so discrepancies with the original can be analyzed step by step.

## Stage 8 — campaigns, scripts, saves

The result: campaigns with story events can be played through, and the game can be saved and loaded. There are four separate deliverables inside:

1. **Our own saves** of the current single map: serialization of the state model with a format version (the version goes in earlier, see "Architecture"). Simpler and more reliable than the original's format. Done: `h4_rules::save`, a list of named saves, a quick one (`F5`/`F9`) and the last two turns saved by themselves (#288).
2. **Map script interpreter**: a tree of conditions and actions (~120 `t_script_*` classes), triggers (a day has come, a hero entered a tile, an object was captured), variables, messages.
3. **Campaigns**: map chains, carrying over heroes and artifacts, path choice. Videos between maps are in stage 9. The acceptance test is playing through all campaigns from start to finish.
4. **Importing saves from the original** is a separate optional task that doesn't block 1.0. Assumption: with map reading done, it's the same format with additions; to be checked when we get there.

## Stage 9 — sound, video, multiplayer, editor, polish

The result: the game feels finished. Some items (sound, music) are worth hooking up earlier; they're simple and bring the prototype to life. Version 1.0 commits to sound, music and video; multiplayer, the editor and mods are not included.

1. Sound and music: PCM and MP3 from `sound.*` (the format is known), music by terrain type and town, animation sounds — these are done (`crates/h4-audio`); left are the sounds of map objects, buttons and the Russian voice-over.
2. Bink video (intro, campaign videos), through an existing open decoder.
3. Multiplayer: our own protocol; compatibility with the original isn't needed.
4. Map editor: optional; the original one works under Wine for now.
5. Mod support: Equilibris and similar (the changes can be seen by comparing `h4mod.exe` with `heroes4.exe`).
6. Quality of life: widescreen, scaling, fast battles, hotkeys.

## How we verify conformance with the original

The bottleneck of the whole project isn't writing the code but proving that it behaves like the original. There are four methods for that, from cheap to expensive.

| Method | What it checks | How |
| --- | --- | --- |
| Parsing all files of a type | formats | `check_sequences` examples: reading to the last byte, 0 errors |
| Comparing screenshots | rendering | the same place in the original (under Wine) and in `h4-game` (`H4_SCREENSHOT`), per-pixel difference |
| Exe function testbench | formulas and rules | the original x86 code runs in Unicorn with given inputs; the same inputs go into `h4-rules`, and the answers are compared |
| Human playtesting | feel, AI | the same map side by side in the original and in ours |

The minimal function testbench was built by the start of stage 4 (31 October); instructions and the exact limits of what it checks are in `tools/testbench/README.md`.

To make this a repeatable process rather than one-off checks:

1. **Format regression tests in `cargo test`** (started: `h4-formats/tests/game_data.rs`). The checks from the examples were moved into tests that read data from `$H4_DATA` and are skipped if the game isn't there. The repository holds only expected values derived from the data (sizes, frame counts, coordinates, checksums of decoded images), not the resources or images from the game themselves.
2. **Checking meaning, not just length**: field ranges, coordinates within their bounds, references to existing resources and animations, consistency of related files (`adv_actor` references existing `actor_sequence`).
3. **Negative tests**: truncated, corrupted and implausible input gives an error, not a panic or an out-of-bounds read. Synthetic inputs can be built right in the test, without game data. This also covers index checks in sprite and tile rendering.
4. **Comparison with the exe** is a separate tool, `tools/testbench/compare.py`, not part of the regular build: it requires Unicorn and a supported copy of the exe. It runs the original x86 code, feeds the same inputs through `h4-rules` and saves discrepancies. Verified: the global and combat RNG, the damage coefficient, rolls, the full modifier chain and finalization with ability 0x42: 2945 queries, 0 discrepancies. The numeric attack chain is verified as well; the full battlefield command and the spell eligibility system aren't implemented yet.
5. **Discrepancy → test.** Every difference found is written up as a minimal scenario (input data, random seed, actions, expected result from the original) and added to the regular tests; after that, checking it no longer needs Wine.

## Diagnostics, builds, robustness

Minimal, without heavy infrastructure:

- read and load errors are structured (resource, offset, what was expected) and go through one logging mechanism instead of scattered `eprintln!` calls;
- diagnostics of the unknown: which resources aren't parsed, which map objects and state aren't supported, as a report rather than a crash;
- simple measurements: load, frame and AI turn times, to notice regressions;
- CI: build and tests without game data on macOS, Windows and Linux; tests with data run locally;
- before milestones: a manual launch check with game data on each of the three OSes.

## Schedule, risks, legal side

The estimate is about three years to the full game at an evenings-only pace, with the first playable result (combat) in about ten months. This is a guideline, not a deadline: we revise it after the first real `.h4c` files, after the vertical slice, and once the scope of the AI becomes clear.

### Milestones and version 1.0

| Milestone | Verifiable result |
| --- | --- |
| 1. Technical prototype | core resources are read and pass regression tests; the map renders; the first real `.h4c` is opened and verified against the original |
| 2. Playable combat | two armies, the main rules, an event log, reproducible tests with a random seed |
| 3. Single map | the full game loop on a real map: mechanics, interface, AI, our own saves |
| 4. Version 1.0 | the declared set of maps and campaigns (base game and both expansions), sound and video, stable builds for macOS, Windows and Linux |

"Any single map can be played through" for 1.0 means: each installed map loads, can be played to victory or defeat against the AI and in hot-seat, and can be saved and loaded, with no read errors and no crashes. The check is a regression run loading all maps plus a manual playthrough of a sample of maps of different sizes and expansions; for campaigns, each is played through at least once. A full manual playthrough of all 106 maps is not a commitment.

Not part of 1.0 and not blocking it: multiplayer, the map editor, mods, importing saves from the original.

| Stage | Months from start (estimate) |
| --- | --- |
| 1. Data formats | 0–36, cross-cutting |
| 2. Map: rendering | 0–3 |
| 3. Original `.h4c` maps | 2–6 → **technical prototype** |
| Vertical slice | around 7, by the middle of stage 4 |
| 4. Combat | 4–10 → **human-vs-human combat** |
| 5. Map mechanics | 8–20 |
| 6. Interface | 6–22 → **a map can be played through in hot-seat** (20) |
| 7. AI | 14–30 → **playing against the AI** |
| 8. Campaigns and saves | 20–26 |
| 9. Sound, video, multiplayer, polish | 24–36 → **version 1.0** |

**Risks:**

- **The `.h4c` format** may take longer than it seems: one error throws off everything after it. Mitigated by the map editor and minimal test maps.
- **The AI** is the least predictable piece in terms of scope. Fallback: a simple AI of our own, so the game is playable while the original is being ported.
- **Tier D names** in Ghidra are sometimes wrong (this has come up twice already). A name is a hint; the truth is the code and a check against data.
- **Burnout** is the main cause of death for projects like this. So every step gives a visible result, and the plan isn't a strict order.

**Legal side.** The reference is the VCMI, fheroes2 and OpenMW model: our own code under an open license, with players taking the data from their own copy. These projects are a reference, not proof that the approach is safe for ours: what's allowed depends on the law and the circumstances, and we have no legal assessment.

Precautions:

- the public repository doesn't get game resources, its binaries, decompiled code or anything taken from the leaked map file (`extracted/`, `bin/`, `ghidra/`, `decomp/*.c`, `third_party/`); the map file is only a local hint where to look: its names are not published (code is named by meaning, notes use RVAs and our own descriptions; see `CONTRIBUTING.md`);
- the origin of technical findings is documented (`CLAUDE.md`, `decomp/*.md`, `FORMATS.md`): how a format or formula is known;
- the license for our own code and documentation was chosen on 31 October 2026: GPL-3.0-or-later (`LICENSE`, `LICENSING.md`); the dependency check is recorded in `THIRD_PARTY.md`;
- before publication, separately decide: rules for outside contributions, distribution of ready-made builds, use of the name "Heroes of Might and Magic" and the trademarks.

## Next steps

Real maps, the state model, the vertical slice and the minimal testbench already exist. The next milestone is playable combat: work out the battlefield and place two armies, then implement movement and melee attack with retaliation. Cosmetic map improvements stay off the critical path.

**Done in addition to the game prototype (31 October):**

- [x] `combat_actor` v5/v6: 158 resources, reference and decoding checks, the `--combat` viewer; derived animations aren't implemented yet
- [x] Animations in battle (#58): walks, flights, blows, shots, flinches and deaths from the action's report, with the game's timing (`h4_battle_view::playback`, `decomp/combat_animation.md`), with missiles (#243, `decomp/missiles.md`)
- [x] Strikes at several targets (#220): breaths, hydra, three heads (`battle::area_strike`, `decomp/area_strike.md`), checked against the executed exe
- [x] Area shots (#209): cyclops, gargantuan, catapult (`battle::area_shot`, `decomp/area_shot.md`), aiming and the circle checked against the executed exe
- [x] Spells in battle: ordinary (#76), on an area (#328), summoning and resurrection (#329), teleport and quicksand (#330), sanctuary, martyr and guardian angel (#331), sacrifice (#337); the computer casts them too (#340). What is left is listed in #8
- [x] Spells on the map (#107, `decomp/map_magic.md`): healing, pathfinding, visions, mire, town gate; artifacts make spells stronger and cheaper. No summoned boats, potions or scrolls, and the computer doesn't cast there
- [x] Fog of war (#33): what each team sees and has seen, scouting and stealth, towers and cartographers, soft edges; people at one computer don't see each other's map (`h4_rules::vision`, `h4_state::fog`, `decomp/fog.md`; circles checked against the executed exe). Left: the AI sees everything (#369), eyes of the magi and scouting reports (#370), comparison with the game (#371)
- [x] Path arrows (#35): the way to the goal of the selected army, green for today and red beyond, with the game's pictures (`decomp/movement.md`, read in the exe but not executed). Left: yellow arrows for tiles that somebody hostile can reach in a day
- [x] Two clicks to send an army (#381), as in the game: the first shows the way, the second sends the army, which remembers its goal for the next days (`h4_rules::goals`, `Enter` goes on); `H4_SHOW_PATH=0` for one click (read in the exe, not executed)
- [x] Zones of armies on the map (#83): enemies stop who comes near and attack, ways go around them, no retreat to a town an enemy waits at (`h4_rules::monster_zones`, `decomp/monster_zones.md`; the shape is checked against the executed exe, the rest is read in it). An attack costs a step, the winner stays where it fought, and may be attacked there by the next enemy (#389); whoever attacks from its zone walks up and goes back (#387)
- [x] The turn of neutral armies (#78): after the last player guards attack who is near and go back, wanderers stroll and attack (`h4_rules::neutral_turn`, `decomp/neutral_turn.md`; read in the exe, only the choice of directions is checked against the executed code)
- [x] Passages (#97): gateways, one-way teleporters, tunnels to the underground and ferries carry armies; the player chooses the exit, the computer finds its ways through them (`h4_rules::passages`, `decomp/passages.md`; read in the exe, only the pairs of tunnels are checked against the executed code). No whirlpools yet (#86)
- [x] Ships (#86, first stage; `h4_rules::ships`, `decomp/ships.md`, read in the exe): shipyards of the map and of towns, boarding and landing, sailing with Seamanship, artifacts and lighthouses, ships and pirates of the map files; flotsam, sea chests, shipwreck survivors and bottles (#471, `h4_rules::sea_finds`, `decomp/sea_finds.md`). Not yet: whirlpools, zones and battles at sea (#197), summoned boats (#412), a computer that sails
- [x] Meetings (#82, part of #362): heroes with charm or diplomacy win over a part of a much weaker enemy before the battle, and a hopeless neutral army runs away if the player lets it (`h4_rules::encounter`, `decomp/monster_join.md`; read in the exe, only the size of an offer is checked against executed code). Without the window in which a full army is sorted out; the computer chooses by our own estimate.
- [x] The interface foundation and fonts (#108, #109, #24): `h4-ui`, `h4_formats::font`, `decomp/font.md`
- [x] Buttons, window layouts from the data, the battle panel and the results window (#110, #113, #115): `decomp/battle_window.md`
- [x] The frame of the adventure map (#114) with the minimap (#37): the game's three frames, fitted to windows of any size; lists of armies and towns, the purse, the date, the selected army. Left: the kingdom overview behind the gray button (`decomp/map_window.md`)
- [x] The system and game menus (#406) and saved games (#288): the game's scrolls and windows; saving under a name, loading, deleting, beginning again, leaving, information about the map; the turn is saved by itself. Lines whose feature doesn't exist yet are gray (`decomp/system_menu.md`)
- [x] The main menu and map selection (#122): the game's windows and music; new scenario, load, quit; the list of maps with sorting, descriptions and conditions, players, difficulty, guards that stay; back to the menu from a game and after its end (`decomp/main_menu.md`). Remaining: credits, campaigns (#135), the animations of the menu
- [x] The settings window (#452, #404) from both menus: volumes and mute (changed while sounds play), always quick combat, the arrows of the way, the speed of armies and battles, the battle grid; kept in a file of ours. Left gray: the resolution and full screen, coordinates, the reminder of movement left, switching off the map's animations. Remaining: the game's own window of options in a battle
- [x] The marketplace (#407): the game's own window from the frame of the map, the game menu and a town (key M), and the trading posts of the map with their better rates; rates and trades match 600 cases of the exe (`decomp/marketplace.md`). Remaining: the computer doesn't trade (#462), no hints under the mouse
- [x] The army window (#119) and its rules (#87): one or two armies and garrisons are rearranged in the game's windows by dragging or clicking; stacks are divided by a number, a part of an army goes to a free tile beside it, heroes hand artifacts over (`h4_rules::exchange`, `decomp/army_exchange.md`; read in the exe, not executed). The window in which a full army is sorted out when creatures join (#400) is there too. Left: the order of battle, artifacts left behind and carried by creatures
- [x] Battle in a wide window: the land goes on beside the field instead of black bands (#378); ours, the original has no wide screens
- [x] CI for macOS, Linux and Windows: build of all targets and tests without game data
- [x] English and Russian READMEs, status table, map screenshots and a CI badge
- [x] GPL-3.0-or-later, `LICENSING.md`, dependency check in `THIRD_PARTY.md`
- [x] Removed tracked decompiled code and Finder metadata from history; local paths moved to the ignored `CLAUDE.local.md`

**P0 — critical path**

- [ ] Take reference screenshots in the original (project owner): we have a recording of a walking hero and the starts of «Земли наших пращуров» ("Lands of Our Forefathers"); still needed: coast, grass/snow boundary
- [x] Parse `adv_object` and put trees, mountains and a couple of buildings on the test map
- [x] Set up regression tests for the formats already parsed (move checks from examples into `cargo test`, add negative ones)
- [x] The `.h4c` format: all 106 maps read sequentially (header, events and scripts, objects, tiles, heights); `h4-game` shows a real map with terrain from stored transitions, objects and armies

**P1 — after the first `.h4c` result**

- [x] Create the `h4-rules` crate and move the damage formula there with tests (plus the original's random number generators, `decomp/random.md`)
- [x] Minimal reproducible testbench for comparing with the exe: `tools/testbench/compare.py` + the Rust example `exe_reference`, original x86 code in Unicorn; build SHA-256, fixed corpus, JSON report, non-zero exit on discrepancy
- [x] Verify the global RNG, the attack/defense coefficient and damage finalization without ability 0x42: 472 queries, 0 discrepancies; fixed the precision of the intermediate coefficient calculation (x87), added a regression test
- [x] Extend the testbench to the combat RNG (16 sequences) and damage rolls (48 sequences): constructor, counters, cache, seed reset, the 10-creature threshold and roll consumption; 536 queries in total, 0 discrepancies
- [x] Save 64 exe answer vectors in regular Rust tests without game data; reproduce the RNG cache quirk found with modulus 1
- [x] Verify the full `modify_damage` chain: 1321 cases of charge, bonuses against large targets, a castle wall between the fighters (first misread as luck; the wall line `1701f0` is ported and verified on 2976 lines), attack/defense, wards and resistances; the original CRT x87 setup, fixed premature rounding of the coefficient, exe answers saved in tests; the shared testbench is at 1857 queries, 0 discrepancies
- [x] Work out and verify the arithmetic of ability 0x42 at finalization: 912 cases; the bonus from target creature HP, the threshold, exceptions, the HP limit and block; eligibility of effect 0x98 and effectiveness are explicit inputs from future spell rules
- [x] Verify the numeric attack chain: rolls → modifiers → finalization on shared fixture state; 176 sequences of three hits and the next RNG value, melee/ranged, 0x42 and the other modifiers; `attack_hit` is used by the battle
- [x] Restore the effectiveness function `1f1de0`: resistance flags, sides, abilities 0x52/0x1f, general resistance selection; 320 exe cases, 0 discrepancies, vectors in CI. Eligibility and resistance values remain inputs
- [x] Port the immunity filters `1b3540`/`1b3a10`, the 0x98 branch in `1b4770` and the ban at resistance ≥100 (`1b5750`): 7088 scenarios, 0 discrepancies, exe answers in CI. Effect flags, abilities/effects and virtual resistance are inputs; these are separate filters for now, not full eligibility
- [x] Build `Ability42Target` through `StoneGazeContext`: a shared context for filters and effectiveness, an explicit result of the other checks (unknown → `None`); 896 connected eligibility → effectiveness → final damage scenarios verified against the exe. The battle still provides no spell inputs
- [x] The real rules for effect 0x98 eligibility, immunities and resistance (#69): the battle works them out itself (`BattleState::can_be_affected`, `effectiveness`)
- [x] Full battlefield attack command: luck roll, shooting penalties, applying losses, effects and retaliation (`battle::melee_command`); not verified against the exe as a whole, see #70
- [x] Minimal state model: the `h4-state` crate (players, day, map with passability, objects, armies), built from `.h4c` by `h4_rules::new_game`, tested on all 106 maps
- [x] Army movement by the exe's rules (`h4_rules::movement`, `decomp/movement.md`): step cost, movement points, pathfinding, stopping at an enemy
- [x] Battle stub (`h4_rules::battle`): damage and dice as in the game, the rest simplified; the outcome (losses, experience, the army gone) is written to the state, with an end-to-end "walked, attacked, won" test
- [x] The stub replaced by the battle on a battlefield (#75): `h4_rules::map_battle`, scenery and footprints from the game's files, heroes fight, the player fights by hand on a battle screen (#239), our simple AI moves the others
- [x] End of turn and new day (`h4_rules::turns`, `decomp/turns.md`): player order, movement refresh, daily growth of neutral monsters
- [x] Vertical slice: `h4-game` plays on `GameState` through `h4_rules` (move → attack → battle → outcome → end of turn, hot-seat) on the test map and real maps; checks without a human via `H4_ORDERS` + `H4_SCREENSHOT`
- [x] Resolve random objects at map start: towns, monsters, dwellings, piles, generators, shrines, temples by the exe's rules (`decomp/placement.md`)
- [x] Random artifacts, potions, tomes, staffs (`h4_rules::artifacts`)
- [x] Random teachers (`t_random_altar`)
- [x] Shrine spell (`decomp/teachers.md`)
- [x] Skills of the huts, schools and universities, the price of a tree of knowledge (`decomp/academies.md`)
- [ ] Town level from buildings (the level function hasn't been found in the exe yet; real towns almost always have the fort model in the file, so this can't be checked from data)
- [x] Heroes on the map with their own model by class and gender (`h4_rules::heroes`)
- [x] Random heroes: class, gender, name and portrait (`h4_rules::standard_heroes`)
- [x] "Random" creature count (0 in the file): `t_creature::read` → `7f4500`
- [ ] Heroes in prisons, army facing
- [x] Can you attack when out of movement points: no, just as you can't step; `move_army` checks the points first, like the exe (`decomp/movement.md`)

**P2 — prototype improvements**

- [x] Road masks and transitions on real maps are taken from the map itself (`decomp/terrain_draw.md`)
- [x] Road edges on the generated map as the editor lays them (rule derived from the transitions in all 106 maps; `road_cut_code`/`road_edge_code`)
- [ ] Decompile `transition_calculator` and fix terrain mask selection on the generated map (shallows)
- [x] Metatile offsets as in the game: 4×4 block mosaic from the header's `terrain_seed` (`t_metatile_map`, rva `395400`; `h4-terrain/src/mosaic.rs`); not yet compared visually with the original
- [x] Rivers (#51): only a bridge or a place where land reaches across the river lets an army over; the rule for a tile is executed in the exe, its use is read (`decomp/movement.md`)
- [ ] Verify against the game: hero sorting against object depth columns; what the game does with empty map armies (108 of them, e.g. "Three Queens" (39,29)) and armies on objects ("Final Grounds", skeletons)
- [x] Terrain shading from heights by the exe's formula (`decomp/heights.md`, `shade_by_height`); stretching the light across a tile is our guess (linear over two triangles); compared by eye with the starts of «Земли наших пращуров»
- [x] Elevation of terrain, objects and armies from heights (`decomp/heights.md`, `h4-game/src/relief.rs`); map heights are terrain only. Compared by eye with the starts of «Земли наших пращуров». Remaining: bridges ("bridge height"), the tile flag in the object height, verifying against the game how a hero rises while walking and whether the draw order accounts for height
- [ ] Some spruces on "Beebee" (near the barrel house at the start) are drawn semi-transparent; verify against the game
- [x] Choosing who plays which color at map start: a person or the computer (#92), in the window of the chosen map; `H4_HUMANS` without the menu. Remaining: choosing the town type of a color
- [x] Music and footstep sounds in the prototype, and the sounds of battles (`crates/h4-audio`, `decomp/sound.md`)
