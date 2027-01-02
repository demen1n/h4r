//! Trading materials: against the original exe (`tools/testbench/marketplace.py`), and that no
//! trade ever makes anything out of nothing.

use h4_rules::marketplace::{most, rate, trade, Deal, Market, Rate, TradeError};
use h4_state::map::AdventureMap;
use h4_state::{GameState, Player, Resources, Standing};

const MARKETS: [Market; 2] = [Market::Kingdom, Market::TradingPost];
const MATERIALS: usize = 7;

fn player(color: u8, resources: Resources) -> Player {
    Player { color, team: color, human: true, resources, gold_fraction: 0, alive: true }
}

fn game(purse: Resources) -> GameState {
    GameState::new(AdventureMap::new(4, 1), vec![player(0, purse), player(1, [9; 7])])
}

fn pairs() -> impl Iterator<Item = (usize, usize)> {
    (0..MATERIALS).flat_map(|sell| (0..MATERIALS).map(move |buy| (sell, buy))).filter(|(sell, buy)| sell != buy)
}

#[test]
fn trades_match_the_exe() {
    let mut cases = 0;
    for line in include_str!("marketplace_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, output) = line.split_once(" -> ").unwrap();
        let numbers = |s: &str| s.split_whitespace().map(|n| n.parse().unwrap()).collect::<Vec<i32>>();
        let (input, output) = (numbers(input), numbers(output));
        let market = if input[0] == 3 { Market::Kingdom } else { Market::TradingPost };
        let (sell, buy) = (input[1] as usize, input[2] as usize);
        let purse: Resources = input[3..].try_into().unwrap();
        assert_eq!(rate(market, sell, buy), Ok(Rate { give: output[0], get: output[1] }), "{line}");
        assert_eq!(most(&purse, market, sell, buy), Ok(output[2]), "{line}");
        let mut state = game(purse);
        let done = trade(&mut state, 0, market, Deal { sell, buy, steps: output[3] });
        assert_eq!(done.is_ok(), output[3] > 0, "{line}");
        assert_eq!(state.players[0].resources[..], output[4..], "{line}");
        cases += 1;
    }
    assert_eq!(cases, 600);
}

#[test]
fn there_and_back_again_always_loses() {
    for (there, back) in MARKETS.into_iter().flat_map(|a| MARKETS.map(|b| (a, b))) {
        for (a, b) in pairs() {
            let (out, home) = (rate(there, a, b).unwrap(), rate(back, b, a).unwrap());
            assert!(out.give > 0 && out.get > 0);
            // `a` that come back for all `a` given, without any rounding
            assert!(out.get * home.get < out.give * home.give, "{a} {b}");
            // and no way through a third material is better than the worth of the thing itself
            for c in (0..MATERIALS).filter(|&c| c != a && c != b) {
                let (second, third) = (rate(back, b, c).unwrap(), rate(there, c, a).unwrap());
                assert!(out.get * second.get * third.get < out.give * second.give * third.give, "{a} {b} {c}");
            }
        }
    }
}

#[test]
fn what_is_refused_changes_nothing() {
    let purse = [1000, 5, 0, 9, 0, 0, i32::MAX];
    let mut state = game(purse);
    let before = state.clone();
    let mut refused = |color, sell, buy, steps| {
        let error = trade(&mut state, color, Market::Kingdom, Deal { sell, buy, steps }).unwrap_err();
        assert_eq!(state, before);
        error
    };
    assert_eq!(refused(0, 1, 1, 1), TradeError::SameMaterial);
    assert_eq!(refused(0, 7, 0, 1), TradeError::NoSuchMaterial);
    assert_eq!(refused(0, 0, usize::MAX, 1), TradeError::NoSuchMaterial);
    assert_eq!(refused(0, 0, 1, 0), TradeError::NothingChosen);
    assert_eq!(refused(0, 0, 1, -1), TradeError::NothingChosen);
    assert_eq!(refused(0, 0, 1, i32::MIN), TradeError::NothingChosen);
    // 375 gold for one wood: 1000 are enough for two
    assert_eq!(refused(0, 0, 1, 3), TradeError::TooMuch);
    // a number of steps whose price doesn't fit into an i32
    assert_eq!(refused(0, 0, 1, i32::MAX), TradeError::TooMuch);
    assert_eq!(refused(0, 2, 1, 1), TradeError::TooMuch);
    // there is no room for more gems
    assert_eq!(refused(0, 0, 6, 1), TradeError::TooMuch);
    // the other player has to wait, and nobody has this color
    assert_eq!(refused(1, 1, 2, 1), TradeError::NotNow);
    assert_eq!(refused(5, 1, 2, 1), TradeError::NotNow);
}

#[test]
fn a_full_purse_doesn_t_overflow() {
    for market in MARKETS {
        for (sell, buy) in pairs() {
            let mut state = game([i32::MAX - 1; 7]);
            let steps = most(&state.players[0].resources, market, sell, buy).unwrap();
            assert!(steps <= 1);
            let done = trade(&mut state, 0, market, Deal { sell, buy, steps });
            assert_eq!(done.is_ok(), steps == 1);
            assert!(state.players[0].resources.iter().all(|&amount| amount > 0));
        }
    }
}

#[test]
fn nobody_trades_when_the_game_is_over_or_lost() {
    let deal = Deal { sell: 0, buy: 1, steps: 1 };
    for standing in [Standing::Won { team: 0 }, Standing::NobodyLeft] {
        let mut state = game([1000; 7]);
        state.standing = standing;
        assert_eq!(trade(&mut state, 0, Market::Kingdom, deal), Err(TradeError::NotNow));
    }
    let mut state = game([1000; 7]);
    state.players[0].alive = false;
    assert_eq!(trade(&mut state, 0, Market::Kingdom, deal), Err(TradeError::NotNow));
    // no town is needed: this player has none
    state.players[0].alive = true;
    assert_eq!(trade(&mut state, 0, Market::Kingdom, deal), Ok(Rate { give: 375, get: 1 }));
    assert_eq!(state.players[0].resources[..2], [625, 1001]);
}
