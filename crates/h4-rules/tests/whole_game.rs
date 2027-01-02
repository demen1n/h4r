//! A whole game on the installed map "Beyond the lake" without a window: the computer
//! ([`h4_rules::map_ai`]) plays for everybody until somebody has won. Skipped without the game.
//!
//! It checks that everything from the first day to the victory works together, and that a
//! game saved and loaded on the way goes on in the same way. It doesn't check that the game
//! is like the original's.

#[path = "../examples/support/computer_game.rs"]
mod computer_game;

use computer_game::{Counts, Files};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_state::{GameState, Standing};

#[test]
fn beyond_the_lake_from_the_first_day_to_the_victory() {
    let Some((files, map)) = Files::with_map("Beyond the lake") else { return };
    // battles take long in debug builds
    //
    // Not every game of the computer against itself has an end: in about one of eight (seed 1 is
    // one) both sides sit behind their walls, equally strong. These seeds are some that have one;
    // `examples/ai_games.rs` counts the others.
    let seeds = if cfg!(debug_assertions) { 2..=2 } else { 2..=4 };
    for seed in seeds {
        let mut game = files.new_game(&map, seed);
        // before anybody has won: the computer can lose its last army early
        game.play_to(3);
        let json = SavedGame::new("map".into(), game.state.clone(), &game.rng).to_json().unwrap();
        let saved = SavedGame::from_json(&json).unwrap();
        assert_eq!(saved.state, game.state);

        game.play_to(200);
        let Standing::Won { team } = game.state.standing else {
            panic!("seed {seed}: nobody has won by day {}: {:?}", game.state.day, game.state.standing);
        };
        let Counts { battles, built, hired, visits, heroes, journeys, ambushes, assaults, persuaded, sieges, .. } = game.counts;
        println!("seed {seed}: team {team} wins on day {}: {battles} battles, {built} built, {hired} hired, {visits} visits, {heroes} heroes, {journeys} journeys, {ambushes} attacked on the way, {assaults} by neutral armies in their turn, creatures won over {persuaded} times, {sieges} sieges", game.state.day);
        assert!(battles > 0 && hired > 0 && visits > 0);

        // the loaded game comes to the very same end
        let rng = saved.rng();
        let mut again = files.go_on(saved.state, rng);
        again.play_to(200);
        assert!(again.state == game.state, "seed {seed}: the loaded game went another way");
    }
}

/// Files that aren't ours or are damaged are refused with a reason.
#[test]
fn bad_saves_are_refused() {
    let state = GameState::new(h4_state::map::AdventureMap::new(4, 1), Vec::new());
    let json = SavedGame::new("map".into(), state, &GlobalRandom::new(1)).to_json().unwrap();
    assert!(SavedGame::from_json(&json).is_ok());
    let refuse = |json: &str, reason: &str| {
        let error = SavedGame::from_json(json).unwrap_err();
        assert!(error.contains(reason), "{error}");
    };
    refuse("{}", "not a saved game");
    refuse(&json.replacen("h4r saved game", "something", 1), "not a saved game");
    refuse(&json.replacen(&format!("\"version\":{}", h4_state::VERSION), "\"version\":1", 1), "another version");
    refuse(&json[..json.len() - 5], "not a saved game");
    refuse(&json.replacen("\"size\":4", "\"size\":5", 1), "damaged");
    refuse(&json.replacen("\"day\":1", "\"day\":0", 1), "damaged");
}
