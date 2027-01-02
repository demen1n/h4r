# Original-exe comparison bench

Runs the original rus-3.0 x86 machine code in Unicorn and compares its answers
with the public `h4-rules` functions, through the `exe_reference` example.
No translated C, game resources, or executable bytes are included here.

```sh
python3 -m venv .venv
.venv/bin/pip install -r tools/testbench/requirements.txt
.venv/bin/python tools/testbench/compare.py --exe bin/heroes4.exe
```

Requires Python 3.9+, Cargo, and a legally obtained, supported `heroes4.exe`.
The executable is identified by SHA-256 before any address is used. Other builds
are rejected. No Windows loader, imports, game initialization or Wine is needed.
On a restricted macOS sandbox Unicorn may abort during CPU/cache detection;
run the command with the sandbox's normal execution approval.
The harness executes the original CRT precision initializer (RVA `4f2ee8`) before
calling game functions: x87 uses 53-bit precision, as selected at exe startup
(`4ed10b` -> `4f2ee8` -> `4f8e99`). The FPU starts with reset control word `0x037f`; the CRT changes it to
`0x023f` (53-bit precision, nearest rounding, masked exceptions), which is checked
and recorded in the report. Skipping this initialization produces misleading differences.

The deterministic corpus has 11,249 requests:

- 8 seeds × 256 consecutive global RNG outputs (RVA `36a70`), including unsigned
  overflow and the high bit; 2,048 individual numbers.
- 320 attack/defense coefficient cases (RVA `250a60`), including defense reduction,
  defense penalties/bonuses, zero defense, `0/0`, both clamps and fractional inputs.
  Float results are compared bit for bit after the original x87 return is stored
  to `f32`.
- 144 finalization cases (RVA `1ee540`): remaining HP, damage already dealt,
  zero HP, overkill and block rounding. Ability `0x42` is explicitly absent.
- 16 combat RNG sequences (RVA `203280`): four seeds × four ID moduli,
  repeated and colliding keys, swapped IDs, purpose 29/30 boundary, unsigned IDs,
  small indexes after cached ones, reset to the same and a different seed.
- 48 damage dice sequences (RVA `1ee240`): two seeds, counts 0/1/5/9/10/11/19/1000,
  three damage ranges (including fixed damage), three consecutive hits and the
  next RNG number to verify consumption.

- 1,321 full modifier cases (RVA `1edf30`): charging at movement thresholds,
  melee/ranged giant slaying, effect `0x8c`, every castle-wall multiplier and mode
  (the fourth argument, first misread as luck),
  all schools and ward sources, fire/cold/area attacks, defense reduction,
  clamps and zero damage, 625 integer-boundary cases and 128 deterministic
  mixed-effect cases.

- 912 ability-0x42 finalization cases (RVA `1ee540`): threshold, effectiveness
  truncation, target creature HP, all excluded abilities and combinations,
  non-creature targets, effect eligibility, HP caps, already dealt damage, block.
- 176 connected numerical attack sequences: three original `1ee240` calls
  (executing real `1edf30`), each followed by `1ee540` on the same fixture
  objects/RNG, plus the next RNG output. Includes melee/ranged and combined effects.

- 320 effectiveness cases (RVA `1f1de0`): flags, side equality, abilities
  0x52/0x1f and signed resistance edge values.
- 7,088 immunity scenarios: each executes general immunities (`1b3540`),
  target-kind immunities (`1b3a10`), the effect-0x98 branch of `1b4770`,
  and the full-resistance eligibility gate (`1b5750`). Four outputs per scenario.

- 896 connected stone-gaze scenarios: native eligibility wrapper/pipeline
  (`1b6140`/`1b30a0`), effectiveness (`1f1de0`) and final damage (`1ee540`).
  Unported target-state/artifact/side/refresh checks remain fixture boundaries.

Virtual accessors are tiny fixture stubs returning supplied values. The actual
RNG, arithmetic, branches, limits and rounding execute from the original image.
Calls have a 30-second execution timeout and a stack-balance check. Modified accessor
code invalidates Unicorn's translation cache. No original function is replaced
with a Python implementation of the rule under test.

Combat RNG construction (`2031b0`), reseeding (`203430`), std::map insertion,
key comparison, vector growth and checkpoints execute from the original image.
The harness substitutes a bounded arena for `new`, ignores `delete` until the
scenario ends, and treats CRT mutex lock/unlock as no-ops in this single-threaded
fixture. It does not substitute a Python counter map or RNG cache.

For the dice-only fixture, dynamic_cast returns the supplied creature target and
`modify_damage` returns its input base damage unchanged. This deliberately
observes the original dice sum before modifiers; it does not verify the modifier
chain. Creature low/high damage and IDs are fixture values.

The report defaults to `target/testbench-report.json`, records the executable
hash, Unicorn version and x87 control word, and contains every mismatch with its input and both
answers. It also stores the original answers for combat/dice/modifier/finalization/attack cases in
`vectors`. Differences cause exit status 1; unsupported images or execution errors
also fail the command. `--report PATH` selects another destination.

Verified on 31 October 2026: 11,249 requests, zero differences. The first run exposed
two one-ULP differences in the Rust damage coefficient: the original keeps the
denominator in x87 precision. The fix has a normal Rust regression test.

The expanded run exposed a cache quirk: with ID modulus 1, a request below index
128 after a cached request returns the number after the former last checkpoint,
then clears the checkpoint vector. Rust now preserves it. This makes some rolls
order-dependent; whether live battles can use modulus 1 remains unknown.
All 64 original combat/dice vectors are stored in
`crates/h4-rules/tests/exe_vectors.tsv`; two ordinary Rust tests verify them without
Unicorn or game data, including reseeding and RNG consumption.

The modifier fixture executes `1edf30`, its nested `250a60` coefficient, wall
multiplier lookup (`17b8f0`) and the CRT float-to-integer conversion (`4ed234`) from the exe.
Only virtual input accessors (stats, abilities, effects) are fixture stubs. In this
mode the dice fixture's modifier interception is disabled.
The coefficient must stay at 53-bit precision until scaled damage is truncated;
rounding it to `f32` first caused 159 differences in this corpus (e.g. damage 6,
attack 5, defense 6: 4 instead of the original 5). `damage_modifier` still returns
`f32` for callers needing a stored coefficient; damage scaling uses the precise
internal calculation. A minimal unit test and all 1,321 original answers in
`tests/modifier_vectors.tsv` prevent regression.

Use `--only modify` (or `global`, `combat`, `dice`, `ratio`, `final`, `ability42`, `attack`) for a focused
run; it applies the same CRT initialization. A focused report contains only those
cases and replaces the selected report file.

Ability 0x42 is now implemented and verified via `finalize_attack_damage`.
Its bonus uses **target creature HP**, not attacker HP: after eligibility and
excluded-target checks, scale effect power by effectiveness, require power ×
attacker count >= 500, add the HP-based bonus, then cap and block.
The numerical pipeline is `attack_hit`; the battle stand-in now uses it.
New original answers are in `tests/attack_vectors.tsv` (912 finalization + 176
attack sequences), including a separate event-order unit test.

These fixtures supply dynamic-cast success and the result of the effect-0x98
eligibility check (`1b6140`). The full spell-targeting subsystem is not replaced
by guessed Rust rules: `Ability42Target` explicitly takes resolved eligibility
and effectiveness. The native `1f1de0` resistance helper executes with a supplied
resisted flag and virtual resistance; resistance-bypass abilities 0x52/0x1f are
not part of this fixture. No arithmetic under test is stubbed.

Connected attacks compose two original functions on shared fixture state; they
do not run the full battlefield attack dispatcher or apply deaths/retaliation.
Target HP and already-dealt inputs stay fixed over each three-hit sequence so
that RNG progression and the numerical chain can be compared independently.
Scope still to add: spell-targeting/immunity rules, real creature/battlefield
objects, ranged penalties, and full attack side effects.
This is a function-level bench, not a replay or proof that full battles match.
The ordinary cross-platform CI does not require Unicorn or an original exe.

Effectiveness helper: `--only effectiveness` compares 320 cases of RVA `1f1de0`
(flags, sides, abilities 0x52/0x1f, specific versus generic resistance, i32 edges).
Eligibility and resistance accessors remain explicit fixture inputs. Expected
answers are retained in `h4-rules/tests/effectiveness_vectors.tsv` for CI.

Use `--only immunity` for the four independent eligibility filters. The fixture
supplies effect-0x98 record flags, ability/effect lists, side accessors and target
resistance. The original functions calculate each filter outcome; the hostility check
and flag checks execute natively. Localized diagnostic strings are marked
initialized and diagnostic output is disabled; a minimal SEH chain supports the
original no-output diagnostic helper. This does not test the full `1b30a0`
pipeline, artifact/side/refresh filters, record loading or resistance derivation.
All 7,088 original output rows live in `h4-rules/tests/immunity_vectors.tsv`.

Use `--only stone_gaze` for the `StoneGazeContext` bridge. Unlike the arithmetic
fixtures, this executes native `1b6140` and `1b30a0` with the four real filters.
Only unported checks are supplied: initial target state is allowed, artifact
lookup rejects nothing, refresh is allowed, and the side filter returns the
explicit remaining-eligibility input. Actual flags/ability/effect/side/resistance
accessors are still fixture data. The bench compares eligibility, effectiveness
and finalized damage, without damage dice/modifiers or the full attack command.
All 896 original answers are in `h4-rules/tests/stone_gaze_vectors.tsv`.
Unknown remaining eligibility has a separate Rust test and yields `None`, keeping
the no-bonus behavior of the stand-in battle until spell data is available.

Preset cell overlays have a separate focused fixture:

```sh
.venv/bin/python -I tools/testbench/preset_cells.py --exe bin/heroes4.exe \
  --vectors /tmp/preset_cell_vectors.tsv
```

It executes the full native context constructor (`40e5e0`) with an adventure
position, followed by full preset application (`162aa0`). Context getters,
reference counting, geometry checks, row traversal and the terrain setter
execute from the unmodified image. Only the supported platform allocator is
substituted by the usual bounded arena. The fixture supplies a synthetic
single-cell row, two army pointers set to null, and no town or garrison.
The constructor copies the position's bridge flag into context +0x20;
the initializer reads that actual context rather than a supplied switch input.
All 256 codes, both bridge modes, two initial terrain bytes and three initial
flag bytes produce 3,072 vectors. Stack and reference balances are checked.
Compare the output with `crates/h4-rules/tests/preset_cell_vectors.tsv`.
The normal Rust integration test checks these stored native answers in CI.
This verifies context-to-cell application, not the generation of the initial
field or a real 102-row preset. See `decomp/battlefield.md` for the bridge flag's
provenance and remaining limits.

Stationary obstacles and cell centers:

```sh
.venv/bin/python -I tools/testbench/obstacle_cells.py --exe bin/heroes4.exe \
  --footprints /tmp/footprint_vectors.tsv \
  --blocking /tmp/obstacle_blocking_vectors.tsv \
  --centers /tmp/battlefield_center_vectors.tsv
```

The fixture runs the real footprint constructor (`1fc340`, 18 sizes), root
copy constructor (`239200`), stationary-object virtual accessors (`477620`,
`477660`) and cell blocking query (`183a10`, 432 cases). It uses original
vtable pointers, explicit segment/compound inputs and linked-list fixtures;
none of these accessors are stubs. Dynamic compound changes, image-dependent
segmentation and automatic placement are outside this fixture.

It also executes the native projection (`164b40`) for all 4,838 stored cell
centers with a full-size 1180x1024 identity viewport. This caught an 8-pixel
vertical error: projecting integer map coordinates gives a cell vertex;
the actual center has subcell coordinates `(16*x+8,16*y+8)`.
All three output files are retained under `crates/h4-rules/tests/` and checked
by `battlefield_grid.rs` without the exe in CI.


### Compound obstacle images

```sh
.venv/bin/python tools/testbench/obstacle_segments.py --exe bin/heroes4.exe \
  --output crates/h4-formats/tests/fixtures/obstacle_segments.txt
cargo test -p h4-formats --test obstacle_segments --locked
```

Runs the full native RVA 238690 at scale 1.0 on 200 synthetic one/two-layer
fixtures, including real bitmap conversion and scanline cropping. Records segment
order, size, cell position, animation offset, layer rectangles and normalized
index/alpha coverage hashes. Only the existing allocator/platform hooks are used;
segmentation and image operations execute in the original code. Synthetic images
and returned values can be checked into the repository. No game resources are
stored in the vectors. See `decomp/combat_object.md` for remaining boundaries.

### Obstacle placement

```sh
.venv/bin/python tools/testbench/obstacle_placer.py --exe bin/heroes4.exe \
  --vectors crates/h4-rules/tests/obstacle_placer_vectors.tsv \
  --carving-vectors crates/h4-rules/tests/obstruction_vectors.tsv
cargo test -p h4-rules --test obstacle_placer_vectors --test obstruction_vectors --locked
# the same against the installed headers and weights table (not stored):
.venv/bin/python tools/testbench/obstacle_placer.py --exe bin/heroes4.exe --inputs installed
```

Runs the original weights-table parser (2089a0) and the whole placer (208ec0,
20a270: start areas, paths, breadth-first walk, weights, choice, bookkeeping) on
fields built by the original geometry, cell and edge code (34db60, 183560,
162cb0), with the original combat RNG. Replaced: the header-table and table
caches (given data), model loading (size and type), image scale, profiler,
`atexit`, critical sections, the footprint cache 1fc590 (footprints from the real
1fc340) and the direction offsets (305860). The final obstruction pass
(t_combat_obstruction_finder 20b480..20bcf0, clear_rect 209040, 1651e0/183a10,
20e900/20dfd0, the heap and cover marking) runs natively on real cell lists:
object creation (1772e0) is replaced by fixture objects, one per square segment
of side gcd(w, h) of a blocking model, linked into the field's list +0x44c and
the cells of their round footprints; removal (164080) unlinks and records them.
The bench records the corner of every cleared 7x7 square, the path ends and
the removed segments (36 synthetic scenarios: 133 paths, 567 segments). The last 12
are sieges: the placer gets the row after the wall and the gate (the real 177bc0 reads
its corner); the walls themselves aren't on the field.
Inputs come from
`crates/h4-rules/examples/support/obstacle_case.rs` (synthetic) or the game.
About three minutes for 36 scenarios. See `decomp/obstacle_placement.md`.

Open-field army deployment (#57): `deployment.py --exe bin/heroes4.exe --out PATH`
records 156 fixtures from initializer `224270`, coordinate block `22dbb6..22dc07`
native compaction dispatch `22dfbc..22e0cb` and pull helper `22e3b0`. Collision masks execute `1fc340`; occupancy, model sizes,
height and move bookkeeping are fixture inputs. The full creature constructor,
AI rearrangement and bridge contexts are outside this fixture; sieges are in
`castle_deployment.py`.
See `decomp/deployment.md` and `cargo test -p h4-rules --test deployment`.

Combat morale (#61): `morale.py --exe bin/heroes4.exe --out
crates/h4-rules/tests/morale_vectors.tsv` executes the army's morale (23fe40 with the
alignment relation 11ecd0, over real t_creature / t_hero vftables), the morale getters
(1efbd0, 1efb90), a stack's strength (1f5350 with 0, -1) and the loss penalty update
(176250): 708 + 920 + 800 + 500 fixtures. Traits records, abilities, effects, hit points
and per-unit strength in 176250 are fixture inputs. See `decomp/morale.md` and
`cargo test -p h4-rules --test morale_vectors`.

Native initiative, wait and defense (#60):
`initiative.py --exe bin/heroes4.exe --out PATH` records 1,619 fixtures from native
selection/comparison, morale classification/RNG and stance arithmetic. Includes
12 connected three-round action traces executing native round reset, selection,
wait/defend flags, stance expiry and last-side updates. Virtual stats, abilities
and effects are fixture inputs; UI and the full action pipeline are excluded.
See `decomp/initiative.md` and `cargo test -p h4-rules --test initiative`.

Applying damage to a stack (#68):
`apply_damage.py --exe bin/heroes4.exe --out PATH` records 1,800 fixtures: native
turning pending damage into losses (RVA `1eee40`) and killing N creatures (RVA `1f3860`)
executed whole, and the pending-damage cap block of the damage intake (`1f2a91..1f2ab8`). Number, wounds, pending
damage, hit points, the permanent flag/counter and total hits are fixture inputs.
Effects are absent; text formatting, the floating damage text (arguments recorded),
label refresh and clearing the stack's influence are stubbed. Poison, spell shields, luck, the
martyr redirect and the death sequence are excluded.
See `decomp/apply_damage.md` and `cargo test -p h4-rules --test apply_damage_vectors`.

## Melee attack order and retaliation flag

```sh
.venv/bin/python tools/testbench/melee_attack.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/melee_attack_vectors.tsv
```

6,936 cases (see `decomp/melee_attack.md`): number of attacks `1f1d10`
(melee/ranged, effects 0x7a/0x82, four abilities, shot caps); marking a stack as retaliated
`1f6b20` with the native time stamp getter `177db0`; flag clearing `1f6b60`;
the retaliation block of the round reset (`1ed09b..1ed0c3`); and
the start of a melee attack `16ede0` whole over can-retaliate, first strike and
immunity on both sides, strikes twice, unlimited retaliation, a stunned or dead
target, both `+0x38` slots, moved 3/4 and the return flag. The continuation
handlers it binds are built by native code and then invoked through their own
vtables, so the bench observes the bound arguments of the after-strike step
(`16ea60`) and the delayed retaliation (`16f130`). Stubs are boundaries only: the animated
strike `16e520` (recorded), the queue push `175a70` (recorded), the priority
`1f2cc0` (verified separately by `initiative.py`), `dynamic_cast`, the
handler that settles queued hits and fixture accessors.

## Retaliation checks

```sh
.venv/bin/python tools/testbench/retaliation.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/retaliation_vectors.tsv
```

4,490 cases of the retaliation check of `t_combat_creature` (`1f23c0`), executed
whole with the native "can shoot" check (`170780`), footprint centers, x87 distance and `__ftol`:
the retaliated flag against `n`, effects 0xba/0x9a and their strength fields,
ranged retaliation (ability, effect 0x2f, shots, threat count), melee reach with
`long_weapon` on either side over sizes 1-3 and exact positions, and the
`no_retaliation` / effect 0x24 / `panic` / `death_protection` branch. Stubs are
the ability/effect/size accessors, the effect eligibility answer `1b6120` and the
threat map lookup `10d200`.


## Line of fire of a shot

```sh
.venv/bin/python tools/testbench/line_of_fire.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/line_of_fire_vectors.tsv
```

3,000 random battlefields for the trace `t_battlefield` `16fe00`, executed whole
with the step arithmetic, row bounds (`d2290`, `d2270`), cell indexing, the
obstacle type (`477790`), the shooter's center (`28c60`) and the creatures' virtual
accessors. Fixture boundaries: the obstacle and stack of a cell (`1838d0`,
`183870`) and whether the gate is open (`1c0570`). Output: the stack the shot
hits and the verdict 0 / 1 / 2. See `decomp/shooting.md`.

## Threat list of a shooter

```sh
.venv/bin/python tools/testbench/threats.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/threat_vectors.tsv
```

3,000 random fields for `1f64c0` whole: the per-creature test `1f6130`, "can act"
(`155ea0`), the footprint center (`f100`), the x87 distance, the angles (`11ee50`,
`11ed80`) and the `std::list` code run as the original code. Fixture boundaries are the
creatures' virtual accessors (side, alive, shots, abilities, effects, size). Compared by
`tests/threat_vectors.rs`; see `decomp/threats.md`.

## Shot penalty chain

```sh
.venv/bin/python tools/testbench/shot_penalty.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/shot_penalty_vectors.tsv
```

3,000 battlefields for the whole `t_battlefield` method `170800`: the checks, the
line-of-fire trace (`16fe00`), the edge distance (`1f17d0`, `f100`) and the penalty
table (`2509f0`) run as the original code. Reuses the world of `line_of_fire.py`
and adds the threat lookup (`10d200`, a supplied count). Answers 0, 1, 2, 4 and 8.

## Battlefield path search

```sh
.venv/bin/python tools/testbench/combat_path.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/combat_path_vectors.tsv
```

500 random path maps (up to 16 rows of up to 16 cells, footprints 1-7) for the
search slot of the combat path finder (`20d200`), executed whole with its binary
heap (vector insert `20be10`, sift-up, pop `20c170`, erase `4144f0`), the cover
marking (`20e640`, with a footprint from the real constructor `1fc340`), the start
seeding (`20e3f0`) and the path reconstruction (`20e7b0`). Fixture boundaries: the
map preparation `20c7f0` (the supplied cells stand for its result), the zone-of-control
directions `172210`, the creature's accessors and the static direction table (its
initializer `305880` builds string maps at startup; the bench writes the eight
offsets `3054b0` stores). Output: every cell record that changed, and the found
path for a few targets. See `decomp/combat_path.md`.

## Path map template and preparation

```sh
.venv/bin/python tools/testbench/combat_path_template.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/combat_path_template_vectors.tsv
.venv/bin/python tools/testbench/combat_path_prepare.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/combat_path_prepare_vectors.tsv
```

`combat_path_template.py`: 600 random battlefields for the template map of a footprint
size: the battlefield's blockage map (`20e900`) and the template (`20dfd0`) run whole
with the fit check (`1650d0`), the blockage query (`20eb20`), the marking (`20ebf0`), the
object type (`477790`) and the point shift (`10d000`). Boundary: the footprint cache
`1fc590` (footprints from the real `1fc340`). The blockage values keep only their low
four bits: the exe fills the rest from a register holding the battlefield's address.

`combat_path_prepare.py`: 800 cases of the preparation for one creature (`20c7f0`)
executed whole: the template copy (`20cfb0`), the object list and its filters, the
expanded-footprint marking (`20e0f0` with the real `1fc460`/`1fc810`, built up front
because emulation can't restart inside a hook), the start (`20e3f0`, or `20c6d0`/`20c400`
for a creature in a tower), the terrain map copy (`20cef0`) and the entry cost loop.
Boundaries: the battlefield caches (`10e4f0`, `10e780`), the creature's terrain cost list
(`225320`) and the terrain refreshes (`225260`, `2252d0`), `dynamic_cast`, the creature in a
cell (`170d90`), the tower of a creature (`1f60a0`), hostility (`cd80`), cowardice
(`1f52f0`) and the gate queries (`177b90`, `177990`, `1778c0`, `177bf0`, `1779c0`). Bits of
the seeds that come from uninitialized locals are dropped. The file also holds the
direction function `51ede0` for every offset in -20..20.

```sh
.venv/bin/python tools/testbench/attack_angles.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/attack_angle_vectors.tsv
```

`attack_angles.py`: 400 cases of the attack position list (`10c870`) executed whole: the
walk over the corners around the target, the distance (`sqrt + 0.5`, `__ftol`) and angle
(`11ed40`) of each, the vector insert (`2b2800`), the MSVC sort (`118190`/`118620`, compare
`10d020`), the pruning by turns to reach and by near angles (`11ed80`, erase `1104d0`).
Boundaries: the path finder's search (a no-op, its map is supplied searched), the
battlefield's row table, and the virtual accessors of the attacker (size, movement,
`long_weapon`, effect 0x90) and of the target (its part list, slot `+0x3c`, effect 0x89).
Single-part targets outside towers only.

```sh
.venv/bin/python tools/testbench/combat_path_stop.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/combat_path_stop_vectors.tsv
```

`combat_path_stop.py`: on top of the path search bench (the real `20d200` on its random
maps), 400 maps with the stop of a moving creature (`16c4a0`) and the turns to reach a cell
(`171340`) for targets picked after the search, through the real path rebuild with the
vector of points (`20e7b0`). Extra boundary: the creature's path finder (`1f7680`). `16c4a0`
is asked only about reached cells other than the start (otherwise the exe reads a point
through a null pointer).

```sh
.venv/bin/python tools/testbench/zone_of_control.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/zone_of_control_vectors.tsv
```

`zone_of_control.py`: 300 random fields of up to 8 creatures. Every creature's threat is
added with the real `172000` (its threat footprint from the real cache `48b350`: map lookup
and insert, the builder `48b090` with `11ed40`/`11edb0`/`11ed80`, and the cell list insert
`1835f0`); the threat lists of all cells are recorded, then `172210` answers the
zone-of-control directions for movers at corners near enemies. Boundaries: the creature's
combat footprint (`f0f0`, built by the real `1fc340` after every arena reset), atexit for
the cache's static, and the creatures' virtual accessors.

```sh
.venv/bin/python tools/testbench/facing.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/facing_vectors.tsv
```

`facing.py`: the turning arithmetic of combat units (`decomp/facing.md`). 2000 cases of
`1684a0` (a striker turning toward its victim: both footprint centers in 1/65536 of a cell,
then `11ede0`) on random corners and sizes 1–8, a quarter of them near neighbours; 2000
cases of `11ee50` followed by `11edb0` (the flight's straight line) on random points in
1/16 of a cell, a fifth of them exact diagonals and straight lines. Boundary: the footprint
size (virtual `+8`).

```sh
.venv/bin/python tools/testbench/recolor.py --exe bin/heroes4.exe \
  --out crates/h4-formats/tests/fixtures/recolor.tsv
```

`recolor.py`: the colours of frozen and stoned units (`decomp/spell_animation.md`). 2000
colours through `348460`, `3480e0`, `3480a0`, `348160` and `3482f0`, without a boundary.
Colours left without saturation are skipped: the exe packs them for the screen format.

```sh
.venv/bin/python tools/testbench/move_points.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/move_points_vectors.tsv
```

`move_points.py`: 1500 cases of a combat creature's movement points (`1ef750`) executed
whole, with the base from the real vftables of the army member: a creature (`23d5b0` →
`255370`, the traits' `Move` × 100) or a hero (`32a1f0`). Every combination of the sea
flag, `sea_bonus`, the effects (aging, bind flyer, haste, nature haste, order slow, slow)
and the command mode on a few bases and bonuses, then random cases. Boundaries: the traits
table holds only the fixture's `Move` (its "loaded" flag is set instead of reading
`table.creatures`), abilities and effects are byte lookups, the army and artifact bonuses,
the at-sea byte and the mode are plain fields.

```sh
.venv/bin/python tools/testbench/terrain_costs.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/terrain_costs_vectors.tsv
```

`terrain_costs.py`: 1200 terrain cost lists of a combat creature (`225320` whole: the real
vector insert and arena `new`, the real static tables and MSVC `std::sort`) over terrain
walk, the hero skill level, movement thresholds and the cheaper-terrain answers; then 1200
terrain bit queries under a footprint (`224f60` whole on a 102×102 field with random
terrain bytes and flags, the footprint from the real `1fc340`). Boundaries: `484a10` (the
terrain index mapping for types 9–18, never read for 1–8) answers 0, the creature's
virtual accessors and `t_battlefield_cell::get_creature`.

```sh
.venv/bin/python tools/testbench/battle_ground.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/battle_ground_vectors.tsv
```

`battle_ground.py`: 60 grounds of an ordinary battlefield with the heights of their vertices (`22bae0` from its start to the
drawing) on small maps with patches of ground, rivers, bridges and sieges. The native parts
include the terrain map's constructor (`185300`), the row layout, the vertex heights and the
combat RNG. Boundaries: the adventure map is a fixture, preset loading, the metatile layout
and the global random numbers are skipped, the direction offsets are supplied.

```sh
.venv/bin/python tools/testbench/wall_line.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/wall_line_vectors.tsv
```

`wall_line.py`: the castle wall check of a melee strike (`1701f0`, the fourth argument of
the damage roll) executed whole on 300 random 102×102 fields with castle wall lines,
gates and other obstacles, 2976 lines between random points (1/16 of a cell), with the
obstacle type read by the real `477790`. Boundaries: `t_battlefield_cell::get_obstacle`,
`t_castle_gate::is_open` and whether the field has a gate object.

```sh
.venv/bin/python tools/testbench/hero_stats.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/hero_stats_vectors.tsv
```

`hero_stats.py`: 600 heroes asked for their battle numbers through their real vftables: hit
points, damage, speed, shots, spell points, attack, defense and defense reduction (melee and
ranged, compared as float bits) and all 86 abilities. Boundaries: the sums over artifacts and
"an artifact gives this ability" are the fixture's numbers, no spell is on the hero.

```sh
.venv/bin/python tools/testbench/creature_getters.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/creature_getters_vectors.tsv
```

`creature_getters.py`: a creature's attack (`23d1b0`) and defense bonus (`23d2e0`) for 192
combinations of attack, melee or ranged, and the four abilities they look at, compared as
float bits. Boundaries: the creature's table record and "has this ability".

```sh
.venv/bin/python tools/testbench/creature_abilities.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/creature_abilities.tsv
```

`creature_abilities.py`: each creature's abilities, read (not executed) from the static
initializer `2545f0`: 74 constructor calls (`254d00`/`254dd0`/`254fa0`/`255180`, one to four
abilities) whose arguments are immediate pushes; the script rejects any other instruction,
a wrong argument count, a repeated or out-of-range creature and ability numbers ≥ 0x56.
`255d60` later copies these lists into the creature traits (bit set at `+0xcc`).

```sh
.venv/bin/python tools/testbench/battle_rewards.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/battle_rewards_vectors.tsv
```

`battle_rewards.py`: what a won battle brings, 1275 cases: experience thresholds of levels
1–75 (`32b470`), 400 splits of experience among an army's heroes (`240e40`), 600 uses of
necromancy (`3fbae0`) and 200 of the resurrection skill (`3fb9e0`). Boundaries: artifact
bonuses to skills are 0, the town and grail bonuses, creature experience, the choice of the
best hero and the final "add creatures to an army" are the fixture's; no player is given, so
the player's level limit isn't covered.

```sh
.venv/bin/python tools/testbench/defense_stance.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/defense_stance_vectors.tsv
```

`defense_stance.py`: the defense getter of a combat creature (`1f1a80`) executed whole, 400
cases compared as float bits: defense against melee and shots, the defensive stance and
effect 0x1f. The getter's other modifiers are absent from the fixture.

```sh
.venv/bin/python tools/testbench/area_strike.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/area_strike_vectors.tsv
```

`area_strike.py`: who a spreading melee blow hits (`decomp/area_strike.md`). 400 random blows of
breath, arc breath, hydra and three-headed creatures through the original list builders `16cc40`,
`16cf50` and `16d4c0`; the damage and the order of the whole strike are not executed.

```sh
.venv/bin/python tools/testbench/area_shot.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/area_shot_vectors.tsv
```

`area_shot.py`: where a shot that hits an area may fall and whom it hits
(`decomp/area_shot.md`). 600 random fields through `1710d0` and `176790`, with the line of
fire and the cells' own lists; no obstacles or castle, the damage is not executed.

```sh
.venv/bin/python tools/testbench/unit_effects.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/unit_effects_vectors.tsv
```

`unit_effects.py`: what effects do to a battle unit's numbers (`decomp/after_hit.md`). The
getters of attack, defense, damage, speed, luck and resistance executed whole on 532 sets of
effects, half of them with the help of heroes, rivers, bushes and the sea
(`decomp/influence.md`); the unit's own numbers and the lists of effects and abilities are
the fixture's.

```sh
.venv/bin/python tools/testbench/artifact_effects.py --exe bin/heroes4.exe \
  --spells extracted/tables/Spells.tsv --out crates/h4-rules/tests/artifact_effects.tsv
```

`artifact_effects.py`: what every artifact does (`decomp/artifacts.md`). The static
initializer that builds the lists runs whole; the kind of each effect is asked from its own
virtual method. Only the spell records are the fixture's.

```sh
.venv/bin/python tools/testbench/sea_finds.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/sea_finds_vectors.tsv
```

`sea_finds.py`: what is in flotsam (`31ad60`) and in a sea chest (`69330`), both executed whole for
200 states of the generator each; only the choice of the artifact is left out
(`decomp/sea_finds.md`).

```sh
.venv/bin/python tools/testbench/text_wrap.py --exe bin/heroes4.exe \
  --out crates/h4-formats/tests/fixtures/text_wrap.tsv
```

`text_wrap.py`: the width of a line (`31bb60`) and breaking a text into lines (`31be80`),
executed whole with the exe's own `std::string` and `std::vector` code: 7 made-up fonts,
322 lines and 966 texts. No game fonts or texts are used.

Town buildings and what they need (#99): `town_buildings.py --exe bin/heroes4.exe` runs the
function that makes the requirement objects (`493670`) and prints them for all 160 pairs of a town
and a building; the answer is `crates/h4-rules/tests/town_buildings.tsv`.

```sh
.venv/bin/python tools/testbench/hero_skills.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/hero_skills_vectors.tsv
```

`hero_skills.py`: the skills offered to a hero (`32a9a0`), levels gained without a player
(`32bc30`), the class that fits the skills (`337b80`) and the lowest level that explains them
(`338250`); 1200 cases with made-up skill weights (`decomp/hero_skills.md`).

```sh
.venv/bin/python tools/testbench/map_bonuses.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/map_bonuses_vectors.tsv
.venv/bin/python tools/testbench/hero_income.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/hero_income_vectors.tsv
```

`map_bonuses.py`: luck, morale, movement and spells that members of an army have for a while
(`decomp/bonuses.md`). 600 random sequences of the exe's own operations on two stacks: a bonus
until the battle, movement for some days, a new day, the end of a battle, merging the stacks.
`hero_income.py`: what estates and mining bring on a day (`32d680`), 1200 cases
(`decomp/economy.md`).

```sh
.venv/bin/python tools/testbench/marketplace.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/marketplace_vectors.tsv
```

`marketplace.py`: the rates of the marketplace and of trading posts, and the purse after a trade
(`2c6060`, `2c6390`, `2c6450`): 600 trades, every pair of materials (`decomp/marketplace.md`).

```sh
.venv/bin/python tools/testbench/map_vision.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/vision_vectors.tsv
```

`map_vision.py`: which tiles armies and buildings see, and how well they notice hidden armies
there (`fabb0`, `decomp/fog.md`): 300 sets of one to three lookers on a small map. Who has which
radius and the footprint's size are supplied values.

```sh
.venv/bin/python tools/testbench/monster_zones.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/monster_zones_vectors.tsv
```

`monster_zones.py`: the zones of one to three armies on the adventure map (`97b90`,
`decomp/monster_zones.md`), 300 small maps with trees, water, doors and other armies. The place
and the scouting of an army are supplied values, the fog is off.

```sh
.venv/bin/python tools/testbench/river_tiles.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/river_tiles_vectors.tsv
```

`river_tiles.py`: which tiles are water for armies (`5340`, `decomp/movement.md`), 1194 cases: all
terrains, and land drawn over water and rivers through one to three masks. The codes of the masks
are supplied values, in the order of the game's file.

```sh
.venv/bin/python tools/testbench/neutral_turn.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/neutral_turn_vectors.tsv
```

`neutral_turn.py`: the directions of wandering neutral armies (three stretches of `810e0`,
`decomp/neutral_turn.md`): every tile in sight, and 600 choices of the next direction. The search
over the map around them isn't executed.

```sh
.venv/bin/python tools/testbench/join_offer.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/join_offer_vectors.tsv
```

`join_offer.py`: how many creatures charm and diplomacy win over (five stretches of `121760`,
`decomp/monster_join.md`), 1200 offers of three stacks. The powers of the skills and the numbers
of the stacks are supplied values; who listens at all and the price aren't executed.

```sh
.venv/bin/python tools/testbench/tunnel_pairs.py --exe bin/heroes4.exe \
  --out crates/h4-rules/tests/tunnel_pairs_vectors.tsv
```

`tunnel_pairs.py`: which tunnels between the surface and the underground belong together
(`6e790`, `decomp/passages.md`), 300 maps of 1 to 14 of them, many at equal distances. The list of
the map's tunnels and their places are supplied values.

## Sieges

```sh
for bench in castle_field castle_gate castle_towers castle_strikes castle_shelter castle_deployment; do
  .venv/bin/python -I tools/testbench/$bench.py --exe bin/heroes4.exe \
    --out crates/h4-rules/tests/${bench}_vectors.tsv
done
cargo test -p h4-rules --lib siege::vectors --locked
```

The rules of a siege (`decomp/siege.md` has a table of what confirms each). `siege_field.py` is
the common part: a battlefield with the original geometry, cells, lists and round footprints, and
fixture objects on it. The text of each bench lists what is supplied or replaced.

- `castle_field.py`: 60 made-up castles put on the field by `1615a0` up to the obstacles (heights,
  moat, rows, every cell); the level of a castle (`15af0`) and the name of its layout (`1605b0`).
- `castle_gate.py`: 200 gates struck blow after blow, 300 damages, 14 widths, 500 scenes of opening
  and closing, 300 lines of a blow through the gate.
- `castle_towers.py`: 400 scenes of getting into a tower, the cells taken, leaving it; the
  abilities it gives.
- `castle_strikes.py`: places for a blow (`10c870`) from and at towers and at the gate, 400 cases.
- `castle_shelter.py`: 400 area shots at units behind the wall or outside.
- `castle_deployment.py`: where both armies start, 200 battles (`22d4b0`, `22da90`); about four
  minutes.

`castle_field.py` and `castle_deployment.py` take `--inputs FILE` with other castles, for example
the game's own; such answers aren't stored.
