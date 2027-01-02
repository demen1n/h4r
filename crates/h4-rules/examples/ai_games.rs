//! How the computer plays the map: whole games of the computer against itself, one line for
//! each and the averages. For judging a change of `h4_rules::map_ai`: play the same seeds
//! before and after it. One game says nothing, whoever wins it: a single other die somewhere
//! makes another game of it.
//!
//! usage: cargo run --release -p h4-rules --example ai_games -- [games] [first seed] [map]

#[path = "support/computer_game.rs"]
mod computer_game;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use computer_game::{Counts, Files};
use h4_state::Standing;

/// Nobody has won by this day: the game counts as one without an end.
const LAST_DAY: u32 = 200;

/// Seed, last day, who has won, gold left to the richer side, what happened.
type Played = (u32, u32, Standing, i32, Counts);

fn main() {
    let mut args = std::env::args().skip(1);
    let games: u32 = args.next().map_or(12, |n| n.parse().expect("a number of games"));
    let first: u32 = args.next().map_or(1, |n| n.parse().expect("the first seed"));
    let name = args.next().unwrap_or("Beyond the lake".into());
    let Some((files, map)) = Files::with_map(&name) else { return };

    // every core takes the next seed nobody has played yet
    let next = AtomicU32::new(first);
    let played: Mutex<Vec<Played>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= first + games {
                    break;
                }
                let mut game = files.new_game(&map, seed);
                game.play_to(LAST_DAY);
                // of the richer side: much of it means that the computer can't spend it
                let gold = game.state.players.iter().map(|p| p.resources[0]).max().unwrap_or(0);
                let end = (seed, game.state.day, game.state.standing, gold, game.counts);
                played.lock().expect("no other game panicked").push(end);
            });
        }
    });
    let mut played = played.into_inner().expect("no game panicked");
    played.sort_by_key(|&(seed, ..)| seed);

    println!("seed  day winner  battles duels sieges  towns mines  built hired heroes    gold  ms/turn worst");
    let average = |turns: &[Duration]| turns.iter().sum::<Duration>().as_secs_f64() * 1000. / turns.len().max(1) as f64;
    let worst = |turns: &[Duration]| turns.iter().max().map_or(0., |t| t.as_secs_f64() * 1000.);
    for (seed, day, standing, gold, c) in &played {
        let winner = match standing {
            Standing::Won { team } => format!("team {team}"),
            _ => "nobody".into(),
        };
        println!(
            "{seed:4} {day:4} {winner}  {:7} {:5} {:6}  {:5} {:5}  {:5} {:5} {:6} {gold:7}  {:7.1} {:5.0}",
            c.battles, c.duels, c.sieges, c.towns_taken, c.mines_taken, c.built, c.hired, c.heroes,
            average(&c.thinking), worst(&c.thinking),
        );
    }
    let mean = |of: fn(&Counts) -> u32| played.iter().map(|(.., c)| of(c)).sum::<u32>() as f64 / played.len().max(1) as f64;
    let mut gold: Vec<i32> = played.iter().map(|&(_, _, _, gold, _)| gold).collect();
    gold.sort();
    let mut days: Vec<u32> = played.iter().map(|&(_, day, ..)| day).collect();
    days.sort();
    let thinking: Vec<Duration> = played.iter().flat_map(|(.., c)| &c.thinking).copied().collect();
    let won = |t: u8| played.iter().filter(|(_, _, s, ..)| *s == Standing::Won { team: t }).count();
    let unfinished = played.iter().filter(|(_, _, s, ..)| !matches!(s, Standing::Won { .. })).count();
    println!(
        "{} games: median day {}, {unfinished} without an end; team 0 won {}, team 1 won {}; gold left to the richer side: median {}, at most {}",
        played.len(), days.get(days.len() / 2).unwrap_or(&0), won(0), won(1),
        gold.get(gold.len() / 2).unwrap_or(&0), gold.last().unwrap_or(&0),
    );
    println!(
        "a game: {:.1} battles, {:.1} duels, {:.1} towns and {:.1} mines taken from a rival, {:.1} built, {:.0} hired; {:.1} ms a turn, {:.0} at worst",
        mean(|c| c.battles), mean(|c| c.duels), mean(|c| c.towns_taken), mean(|c| c.mines_taken), mean(|c| c.built), mean(|c| c.hired),
        average(&thinking), worst(&thinking),
    );
}
