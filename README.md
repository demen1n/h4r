# h4r

**A native engine reimplementation for Heroes of Might and Magic IV, written in Rust.**

English · [Русский](README.ru.md)

[![CI](https://github.com/demen1n/h4r/actions/workflows/ci.yml/badge.svg)](https://github.com/demen1n/h4r/actions/workflows/ci.yml)

h4r aims to run the original Heroes IV and its expansions on macOS, Linux, and Windows without Wine. The approach is similar to OpenMW: the engine reads the data from a copy of the original game that you own. Game assets are not included or distributed with this project.

The goal is to preserve the original rules and appearance. Convenience features and intentional changes to the original behavior belong behind separate options.

**This is an early development prototype.** You can play a simple map from the first day to victory, against a simple computer opponent or with two people at one computer, but only part of the magic works, and much else is missing.

![The adventure map in h4r: the game's frame with the minimap and resources, a town, fog of war, and an army's path shown with arrows](docs/screenshots/adventure-map.jpg)

![A battle on the map: a black dragon has attacked the elves, griffins fight vampires, the battle panel is on the right](docs/screenshots/battle.jpg)

| Town | Hero |
| --- | --- |
| ![The view of a Stronghold town](docs/screenshots/town.jpg) | ![The hero window: numbers, skills, worn artifacts and the backpack, the army](docs/screenshots/hero.jpg) |

The screenshots show original game data rendered by h4r. The data is read from a local installation and is not part of this repository. The armies and the hero's artifacts were set up for the screenshots.

### Status

| Area | State |
| --- | --- |
| Archives, sprites, animations, terrain | ✅ Read and decoded |
| Original maps (`.h4c`) | ✅ All 106 in the reference installation are read; scripts are not executed |
| Adventure map rendering | 🟡 Terrain, roads, elevation, objects, armies, path arrows, and fog of war; not yet compared pixel-for-pixel with the original |
| Movement and turns | 🟡 Movement costs, paths, new days, neutral growth, neutral armies that attack in their own turn, run away or are won over by charm and diplomacy, and overnight healing of heroes; armies exchange troops, divide and merge; ships are bought, boarded and sailed, no battles on deck yet, and the computer doesn't sail |
| Combat | 🟡 Battles of the adventure map are played by hand against a simple AI; there is also a separate sandbox. Ordinary spells, those on an area, summoning, raising the dead, resurrection, teleport and quicksand, sacrifice, sanctuary, martyr and guardian angel work; fortified towns are besieged: walls, a moat, a gate to break, towers to shoot from; no smoke yet |
| Heroes | 🟡 Fight in battles, gain experience and levels, learn skills and change class, wear artifacts, learn spells and cast many of them in battle and on the map (healing, pathfinding, visions, mire, town gate) |
| Towns | 🟡 The original's town view with its buildings; building, population, hiring, garrisons, capture, income; mage guilds teach heroes; taverns have new ones; most special buildings work; no caravans |
| Adventure objects | 🟡 Mines, mills, dwellings, resources, chests, gems, wagons, artifacts, creature banks, altars, shrines, libraries, schools, universities, trees of knowledge, temples, mana wells, fountains and other places that give a bonus, watchtowers, gateways, teleporters, tunnels, ferries and trading posts; some others cannot be visited yet |
| Saves | 🟡 One quick save in our own format |
| Victory and defeat | 🟡 The standard conditions; not those of map scripts |
| Sound and music | 🟡 Battles, steps on the map, melodies of windows, music by terrain and town; no ambient sounds of map objects, button clicks or voice-overs |
| Original AI, campaigns | 🔴 Not yet |

Current focus: playing a whole standalone map as in the original: the rules of the adventure map, its windows, and verifying recovered rules against the original executable.

**Help is welcome.** Code review, reverse engineering, testing, documentation, and knowledge of Heroes IV all help move the project forward. See [Contributing](#contributing).

## Why

This started with a simple wish: I wanted to play Heroes IV on my Apple Silicon Mac. Under Wine and Rosetta 2, the game would freeze for one or two seconds whenever a new music track started, for example when a hero crossed onto another terrain type or visited a building.

The bottleneck turned out to be the old MP3 decoder in Miles Sound System. Its x87 floating-point code was extremely slow in this setup, and Miles decoded the start of each track synchronously, blocking the game.

With help from an AI coding agent, I wrote a drop-in replacement for `Mp3dec.asi`, the decoder plugin loaded as a Windows library. The replacement uses minimp3 with SSE2 instead of the original x87 decoder. In a test through the real Miles library on an M1 Pro, decoding a seven-second jingle dropped from 1,896 ms to 9 ms. Replacing the plugin removed those music-change stalls and made the game comfortable to play.

That work lives in a separate repository: **[h4-mp3dec-fast](https://github.com/demen1n/h4-mp3dec-fast)**, with the replacement plugin, measurements, and installation instructions. It fixes the original game under Wine; h4r takes the next step toward a native engine.

The long-term goal is a maintainable, open-source engine that keeps the game playable across platforms while using the player's existing game installation.

## Development with AI

I started this project with little programming experience and am learning Rust as I go. Much of the initial foundation was built with substantial help from AI coding agents: investigating the original engine, understanding file formats, writing the Rust implementation, tests, and documentation. An engine of this size would have been far beyond what I could investigate and implement quickly on my own. AI assistance made it possible to get started and reach a working prototype.

The project still needs experienced eyes. Independent review of the code and research, comparisons with the original game, and corrections to mistaken assumptions are especially welcome. Research notes record the evidence behind recovered behavior and the parts that still need verification.

## Current state

- Reads original `.h4r` archives, including resource aliases and archive priority.
- Decodes sprites, animations, adventure objects, terrain, and transition masks.
- Reads all 106 standalone `.h4c` maps in the development installation, including their objects, events, scripts, terrain, and heights. Reading scripts does not mean executing them.
- Displays real adventure maps with animated armies, roads, terrain transitions, and elevation.
- Implements army movement, turn changes, new days, neutral stack growth, and random object placement; fog of war, zones around hostile armies, and the turn of the neutral ones.
- Heroes learn skills and spells, wear artifacts, and cast spells in battle and on the map; in the army window troops and artifacts change hands.
- Plays a standalone map from the first day to victory, against the computer or with two people at one computer: towns, mines, dwellings and finds, daily income, saving and loading. An automatic test plays such a game through.
- Fights battles on a real battlefield, by hand on the adventure map and in the [battle sandbox](#battle-sandbox): obstacles, deployment, initiative and morale, movement and zones of control, melee with retaliation, shooting, and heroes in the ranks.
- Ends battles by the original rules: losses, dead and wounded heroes, experience and levels, necromancy, and the resurrection skill.
- Has a simple computer opponent, on the map and in battles. It is our own stand-in, not the original's AI.
- Reads combat animation definitions and provides a viewer using their direction mappings and frame rates.
- Includes more than 750 tests covering formats, malformed input, rules, and integration with locally installed game data. Many rules are checked against answers recorded by running the original executable's own code.

**An attack on the adventure map opens a battle.** You give orders to your units, heroes included, and the computer moves the monsters; it can also finish the battle for you (`A`). Beside the field is the original's panel (the spell book, wait, defend, shoot or strike, auto-combat, retreat, surrender; the options are off for now), and its results window closes the battle. Units walk, strike, shoot, flinch and fall with the original animations (a click or `Space` skips them) and missiles fly. You can leave a battle if you have a town to go to: a retreat (`R`) saves only the heroes, a surrender (`S`) everybody, for gold; the computer does it too. The ground is made from the map around the battle as in the original. Heroes and creatures cast spells: choose one in the book (`C`), then its target or the place where it should burst; dark ones can't be cast now. A teleport needs two clicks, the unit and its new place; quicksand is drawn with the mouse after a click. A town with a fort, a citadel or a castle has to be besieged: the walls can't be broken, so strike the gate (click it) or fly over; the defenders open it for themselves. Nobody stands in the towers yet. Some rare creature abilities do nothing; area blows and shots, poison, life drain, stoning, freezing and other effects of a hit work.

There is no original AI, no campaigns or map scripts in the prototype yet. Multiplayer and a map editor are outside the initial release scope.

Reconstructed behavior is documented with its evidence and remaining uncertainties. Passing tests and successfully reading files do not by themselves prove exact compatibility with the original game.

## Platforms and game data

Development currently takes place on **macOS with Apple Silicon**. macOS, Linux, and Windows are the target platforms; CI builds the project and runs its tests on all three, but the graphical programs have so far been run only on macOS.

The reference installation is the **Russian Buka 3.0 release with The Gathering Storm and Winds of War**. Other editions, localizations, and mods have not been comprehensively tested.

You need:

- Your own legally acquired copy of Heroes of Might and Magic IV, with its files installed or extracted locally.
- Rust and Cargo. The current development toolchain is Rust **1.99.1**; a minimum supported version has not been established.
- A native build toolchain and a desktop graphics environment for the graphical programs. On Linux also the ALSA headers for sound (`libasound2-dev` and `pkg-config` on Debian and Ubuntu).

The engine runs natively. Wine is not required by the engine; some research and comparison tools use the original Windows executable separately.

Keep the installation's directory structure, especially if you want to run the map tests:

```text
Heroes IV/
├── data/
│   ├── heroes4.h4r
│   └── ...
└── maps/
    ├── Some Map.h4c
    └── ...
```

Point h4r at the **`data` directory**, not the installation root. Data lookup uses a command-line path first, then `H4_DATA`. There is also a developer-specific fallback to a Sikarugir installation on macOS; set your own path explicitly.

## Build and run

Run these commands from the repository root.

### The game

```sh
cargo run --release -p h4-game -- "/path/to/Heroes IV/data"
```

This opens the main menu: choose "New game", "Scenarios", then a map from the game's `maps` folder (beside `data`), who plays each color, and the difficulty. By default one person plays the first color that people may play, and the computer plays the others. Campaigns, the tutorial and network games are gray: they don't exist yet.

"Options" here and in the system menu opens the settings: volumes, quick combat, the arrows of the way, the speed of armies and battles, the battle grid. They are kept in `settings.txt` beside the folder with the saved games (on macOS `~/Library/Application Support/h4r`). The variables below win over the file and never get into it.

To begin on a map at once, without the menu, set `H4_MAP`; `H4_MAP=test` is a small generated map for trying things out.

macOS / Linux:

```sh
H4_MAP="/path/to/Heroes IV/maps/Some Map.h4c" \
  cargo run --release -p h4-game -- "/path/to/Heroes IV/data"
```

Windows PowerShell:

```powershell
$env:H4_MAP = "C:\Games\Heroes IV\maps\Some Map.h4c"
cargo run --release -p h4-game -- "C:\Games\Heroes IV\data"
```

With `H4_MAP`, `H4_HUMANS` lets several people play in turn. A player who begins with neither an army nor a town gets a test army.

| Control | Action |
| --- | --- |
| Left click | Show the selected army's way with arrows: green for today, red beyond. A second click on the same tile sends it there, to attack an enemy or enter a building too. On another army of yours, select it, or open both in the army window if it stands beside |
| The frame | A click or a drag on the minimap shows that place. A click on an army or a town in the lists shows it, a second one opens the army or the town. Members of the army below can be dragged to another ring. The buttons: the other level, spells, go on, end the turn; gray ones don't work yet |
| Right drag; arrows / WASD | Pan the map |
| Mouse wheel; `-` / `=` | Zoom; over a list the wheel scrolls it |
| `F1` | Show the keys |
| `Tab` | Select the next army |
| `U` | Switch surface / underground (after movement finishes) |
| `Space` | Center on the selected army |
| `Enter` | The selected army goes on to where it was told to go |
| `E` | End the turn |
| `H` | The selected army: all about one member, a hero's numbers, skills and artifacts (click a thing to put it on or take it off, drag it to another hero), and below the rings to rearrange it. `S` or the book button: its spells; a click on a bright one of the last bookmark casts it on the map, and if it needs a target, click the army or the hero then (`Esc` takes it back); in a town, `S` or a click on the built mage guild: what it teaches; `V` or a click on the tavern: hire a hero; a click on a mana vortex: double a hero's spell points |
| `T` | The next town; `B` opens its troops, then its buildings |
| `F5` / `F9` | Save / load the quick save |
| The two upper buttons of the frame | The menus: save under a name, load, begin again, another map, the main menu, quit; what the map is about. The beginning of each turn is saved by itself (the last two are kept) |

In a town, click a building to use it: the hall builds (click one with a green bar there), the fort hires from all the dwellings (click a creature there, or the button with arrows for as many as possible), a dwelling or its icon only its own creatures (the bar sets how many), the guild shows its spells. A right click tells what a building is for. Troops move between the garrison and the army at the door by dragging; a double click on a ring opens the window of the troops. `O` lets the garrison march out as an army, `Esc` goes back to the town and then to the map.

Wherever two rows of rings are (two armies side by side, an army and a garrison, or one army and the free tile beside it), drag a member to another place: it takes an empty one, joins its own kind or changes places. Without dragging: a click chooses a member, a second one takes it up, the next one puts it down. With `Shift`, or after `X` or the button with two arrows, the stack is divided by a number. `↑` / `↓` send everybody to the other row, `Space` swaps the rows, `Delete` dismisses, `Esc` goes back. Going over to another army costs a step. Visit your own mine to leave a garrison in it. If creatures change sides and your army is full, the same rows open: whoever is left above goes into a new army, or is lost if there is no place for one.

In a battle:

| Control | Action |
| --- | --- |
| Left click | Move the active unit, or attack an enemy from the side the mouse points at (shooters shoot, with `Shift` they strike) |
| Panel buttons | Defend, wait, shoot or strike, auto-combat; the hint appears over the field |
| `W` / `D` | Wait / defend |
| `C` | The spell book; close it or take the chosen spell back (also `Esc`) |
| `R` / `S` | Retreat / surrender, if there is a town to go to |
| `A` | Let the computer play for you, or take command back |
| `G` | Toggle the grid |
| `L` | Long or short battle log |
| `Enter` | Close the results |

Optional environment variables:

| Variable | Purpose |
| --- | --- |
| `RUST_LOG` | Log filter; default `info`, e.g. `h4_game=debug,h4_rules=warn` or `off` |
| `H4_DATA` | Path to the game's `data` directory |
| `H4_MAP` | Path to a standalone `.h4c` map, or `test` for the generated one. This and the other variables that say what to play or do (`H4_LOAD`, `H4_LEVEL`, `H4_SEED`, `H4_HUMANS`, `H4_START`, `H4_FOOTPRINTS`, `H4_OVERVIEW`, `H4_SCREENSHOT`, `H4_ORDERS`, `H4_RESULTS`) leave the main menu out; without `H4_MAP` or `H4_LOAD` they open the test map |
| `H4_MENU=1` | Show the main menu in any case: to check it with `H4_ORDERS` and `H4_SCREENSHOT`, or to fix the seed of its games with `H4_SEED` |
| `H4_LOAD=1` | Go on with the quick save, or with the file given instead of `1` |
| `H4_SAVES` | Folder for saved games instead of the usual one of the system |
| `H4_SETTINGS=file` | Another file for the settings. Runs with `H4_ORDERS` or `H4_SCREENSHOT` neither read nor write settings without it |
| `H4_LEVEL=1` | Open the underground level, if present |
| `H4_SEED=1` | Set the random seed; the default is `1`, and a new one every time for games begun from the main menu |
| `H4_HUMANS=0,1` | Colors played by people, in turn at this computer; `all` for every color they may play. By default the first one |
| `H4_START=col,row` | Place a test army near the given tile |
| `H4_FOOTPRINTS=1` | Outline object footprints |
| `H4_WINDOW=1024x768` | Size of the window, in points; the default is `1280x800` |
| `H4_OVERVIEW=1` | Start with an overview of the map |
| `H4_SCREENSHOT=out.png` | Capture a rendered frame and exit; requires a graphics environment |
| `H4_ORDERS="10,30;end;tab;level"` | Execute scripted movement and turn commands; useful with screenshots. `10,30` sends the army there at once, `click 10 30` is one click of the mouse, `send` is `Enter`, `army N` and `townlist N` click in the lists (from 0), `look 10 30` on the minimap. `mouse X Y` clicks at a point of the window. Also `town`, `build N`, `hire DWELLING [COUNT]`, `fort`, `dwelling N`, `most`, `troops`, `give SLOT`, `take SLOT`, `exit N` (of a passage), `charm`, `diplomacy` or `close` (creatures want to change sides), `run`, `fight` or `quick` (an enemy wants to run), `out`, `page`, `gold`, `learn`, `hero SLOT`, `skill N`, `inspect`; with armies `move FROM TO [COUNT]`, `pick SLOT`, `split`, `divide FROM TO`, `amount N`, `agree`, `all up`, `all down`, `swap`, `dismiss SLOT`, `hand N TO`, `handworn PLACE TO` (slots from 0, the lower row from 7); `spells`, `cast SPELL` (its English keyword; then `hero SLOT` or `click COL ROW` if it needs a target), `bookmark N`, `turn PAGE`, `tavern`, `class N`, `gender`, `recruit`, `vortex`, `close`, `save`, `load`. In a battle: `x,y` (a cell), `w`, `d`, `auto`, `book`, `cast SPELL` (a click then aims it). In the main menu: `newgame` and `item main_menu_scenario.misc`, `loadgame`, `quitgame`; `map N` or `map NAME`, `sort COLUMN`, `next`, `back`; `human COLOR`, `difficulty N` (0 to 4), `guards`, `begin`. Settings: `options` in the main menu, `system;item options` in a game, then `set NAME VALUE` with the names of `settings.txt` (`set music_volume 40`, `set quick_combat on`), `confirm` or `close`. `mainmenu` leads there when the game is over |
| `H4_SOUND_VOLUME=0..100` | Volume of sound effects in percent; the default is `100` |
| `H4_MUSIC_VOLUME=0..100` | Volume of music in percent; the default is `100` |
| `H4_MUTE=1` | No sound at all; `H4_SCREENSHOT` silences the program too |
| `H4_SHOW_PATH=0` | One click sends an army, and its way is not shown (an option of the original) |
| `H4_GUARDS_STAY=1` | Neutral armies that guard a place never leave it to attack, as with "monsters stay in place" in the original |
| `H4_FOG=0` | No fog of war: the whole map is shown |
| `H4_AUTO_BATTLE=1` | The computer plays all battles and only the result is shown; nobody asks whether a weak enemy may run |
| `H4_WALK_SPEED=150` | How fast your armies walk on screen, in percent; the default is `150`, as in the original. The computer's then walk four times as fast |

Applications and resource-check examples use `log` + `env_logger`. Diagnostics go to stderr with a level and module target; normal CLI reports remain on stdout. Set `RUST_LOG=debug` for all diagnostics or select modules (Rust targets use underscores, e.g. `h4_rules=warn`). `RUST_LOG=off` silences logs; CLI usage and returned errors are still displayed.

### Battlefield resource viewer

```sh
cargo run --release -p h4-viewer --bin h4-battlefield -- "/path/to/Heroes IV/data"
```

Left/right selects a backdrop, up/down selects scenery, and clicking places its anchor (yellow cross). `G` toggles the grid and snapping, `Space` pauses animation, `S` toggles shadows, and `Esc` exits. `H4_GRID=1` enables the grid on startup. `B` toggles battle-on-bridge context (`H4_BRIDGE=1` enables it on startup): code 0 blocks outside the deck on a bridge, and inherits the underlying field on land. Context is selected independently of the resource name. Rendering preserves layer coordinates and the stored animation offset. `H4_SCREENSHOT=out.png` captures a frame and exits. Grid colors show the preset overlay: red blocks, green clears blocking, orange inherits the underlying field, gray is unrecognized. Pink outlines mark the selected obstacle’s resolved segment footprints, including rectangular compound models. Image-dependent segmentation and cropping at native scale are checked against the executable. `H4_SCENERY` selects an object by its full resource name. The first entry, "no preset", is an ordinary battle field. `O` places obstacles automatically with the original rules (`H4_OBSTACLES=1` on startup), `R` changes the battle seed (`H4_SEED`), `T` changes the ground under the backdrop. The pass that clears ways to closed-off areas runs too, and the removed segments disappear. Obstacles are drawn far to near; the game's depth sorting is not ported. The underlying ground is chosen by hand (the game derives it from the adventure map), and there is no battle here: that is the sandbox below.

### Battle sandbox

```sh
H4_AI=defender H4_ARMIES="orc:30,troll:4 vs skeleton:40,ghost:8" cargo run --release -p h4-viewer --bin h4-sandbox -- "/path/to/Heroes IV/data"
```

Two armies (creature keyword:count, up to 7 stacks each) fight on an ordinary battlefield. `H4_AI=defender` lets the computer play that side (also `attacker` or `both`); without it both sides are played by hand. The computer player is a simple one of ours, not the original's AI. The obstacles (placed with the battle's own dice, with the ways to closed-off areas cleared), deployment, initiative and turns, movement points, the path search, terrain costs (shrubs are rough ground), zones of control, the attack position and approach, damage, retaliation, shots with the range and obstacle penalty, shooting back and facing come from the rules ported from the original (`h4_rules::battle`). Click a cell to move the active stack, an enemy to attack it: from the side of it the mouse points at, which is shown beforehand; stacks with shots shoot, `Shift`+click makes them strike; `W` waits, `D` defends, `G` toggles the grid, `Space` skips the animation, `Esc` exits. A hero is its class and level, with extra skills if wanted: `hero.archer:5`, `hero.mage.female:3+combat=2` (0 basic to 4 grandmaster), and spells: `+chaos=1+magic arrow` (there is no spell book here: a person casts with `H4_ORDERS`, e.g. `cast summon wolf` or `cast resurrection at 50,40`). `H4_SEED` sets the battle seed (and so the obstacles), `H4_GROUND=snow` the ground (grass, rough, swamp, volcanic, snow, sand, dirt, subterranean; `grass+snow` or `sand+river+dirt` for a place where they meet), `H4_OBSTACLES=0` leaves the field empty; `H4_ORDERS="50,40;w;d"` runs orders (cells, with `,melee` for `Shift`, `w`, `d`) and `H4_SCREENSHOT=out.png` saves a frame after them. Stacks have their creatures' abilities as the original lists them (fliers fly, devils teleport, shooters are the `ranged` ones). `H4_CASTLE=life.castle` puts the defender in a castle (`life`, `order`, `death`, `chaos`, `nature` or `might`; `fort`, `citadel` or `castle`). Not there yet: bridges, the rules of some rare abilities, artifacts of heroes, the original AI; units and scenery are drawn in our own depth order.

### Animation viewer

```sh
cargo run --release -p h4-viewer --bin h4-viewer -- "/path/to/Heroes IV/data"
cargo run --release -p h4-viewer --bin h4-viewer -- "/path/to/Heroes IV/data" --combat
```

Use left/right to switch actors, up/down to switch actions, `Q`/`E` to rotate, and `Space` to pause. `,`/`.` step through frames, `[`/`]` adjust speed, `-`/`=` zoom, and `S` toggles shadows.

The combat mode follows references in `combat_actor` rather than inferring directions from filenames. Composite actions `full_walk` and `wait_and_base` are not assembled yet. Known missing resources are reported instead of silently replaced.

Export a combat animation as a PNG frame strip without opening a window:

```sh
cargo run --release -p h4-viewer --bin h4-dump -- \
  Griffin melee e griffin.png "/path/to/Heroes IV/data" --combat
```

## Tests

The [GitHub Actions workflow](.github/workflows/ci.yml) builds all workspace targets
and runs tests on macOS, Linux, and Windows with Rust 1.99.1 and `--locked`.
CI explicitly points `H4_DATA` at a nonexistent directory and shows skip messages
in the test log. It does not launch graphics windows or verify original game data.

```sh
cargo test --workspace
```

Tests that need original game files look for `H4_DATA` or the developer fallback and return early when the data directory is absent. Use `-- --nocapture` to see their skip messages. A successful run without game data does not validate resource compatibility.

With game data available, the tests also check archives, animations, map loading, and initial game states. Some assertions record exact counts and known anomalies from the reference installation, so a different edition or a modified installation may produce failures that need investigation.

Inspect combat definitions without a graphics window:

```sh
cargo run -p h4-formats --example check_combat_actors -- "/path/to/Heroes IV/data"
```

## Project layout

| Crate | Responsibility |
| --- | --- |
| `h4-formats` | Read and decode original game files |
| `h4-state` | Game state as plain data, without graphics or rules |
| `h4-rules` | Game rules and state transitions, without graphics |
| `h4-terrain` | Ground pictures from the game's metatiles, shared by the map and the battlefield |
| `h4-ui` | Interface foundation: coordinates, clicks, focus, text in the game's fonts |
| `h4-audio` | Sounds and music: decoding, mixing, the audio device |
| `h4-battle-view` | Battlefield drawing and clicks, shared by the game and the viewers |
| `h4-game` | Adventure map prototype with the battle screen, rendering, and input |
| `h4-viewer` | Animation and battlefield viewers, the battle sandbox, and PNG export |

Rules are kept separate from rendering so they can be tested and compared with the original executable independently.

Further documentation is currently mostly in Russian:

- [Development plan](PLAN.md) — milestones, scope, and next steps.
- [Format registry](FORMATS.md) — what is understood, how it was checked, and known limitations.
- [Research notes](decomp/) — descriptions of recovered formats and algorithms.
- [Battle state](docs/battle_state.md) — how a battle is represented and driven.
- [Development context](CLAUDE.md) — local setup and detailed implementation notes.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, validation, PR guidance, and what must stay local.

If you care about Heroes IV and want to help keep it playable, you are welcome here. You do not need to be a Rust developer to contribute.

- **Code and review:** improve the implementation, investigate bugs, or review existing readers and rules.
- **Reverse engineering:** document a format or mechanic, or verify an existing interpretation.
- **Testing:** try the prototype on another platform, edition, or localization and report reproducible problems.
- **Game knowledge:** describe how a mechanic behaves in the original, with steps to reproduce it.
- **Documentation and translation:** make the setup instructions and research easier to follow in English or Russian.

Open an issue with a finding or an idea, or send a small pull request. English and Russian are both welcome. Please discuss substantial changes first so we can agree on the scope and how to check the result.

Do not submit original game assets, executables, or decompiler output. Tests should use synthetic data or read game files from a local installation.

## License

h4r's original source code and documentation are licensed under the **GNU General Public License, version 3 or (at your option) any later version** (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full text and [LICENSING.md](LICENSING.md) for scope and provenance notes.

Dependencies retain their own licenses; see the [dependency inventory](THIRD_PARTY.md). The original game's code, assets, and trademarks are not licensed by this project.
