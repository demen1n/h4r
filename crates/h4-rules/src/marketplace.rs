//! Exchanging one material for another (`decomp/marketplace.md`).
//!
//! In this game the market is not a building: every player trades with it from the first day,
//! with or without towns, as much as they like, and always at the same rates. A trading post on
//! the map only has better ones. Nothing here needs a window: whoever decides, a person or the
//! computer, asks for the [`rate`] of a pair and then tries to [`trade`].

use std::fmt;

use h4_state::{Color, GameState, Resources, Standing};

/// What one of each material is worth, in gold (VA `0x98c3a0`).
const VALUES: Resources = [1, 125, 125, 250, 250, 250, 250];

/// Where the trade takes place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Market {
    /// Open to everybody, anywhere.
    Kingdom,
    /// An object of the map. Only an army that comes to it may trade here; whoever lets the
    /// army in sees to that.
    TradingPost,
}

impl Market {
    /// The market wants so many times the worth of what it gives (the last argument of `2c3920`).
    fn factor(self) -> i32 {
        match self {
            Market::Kingdom => 3,
            Market::TradingPost => 2,
        }
    }
}

/// In one step `give` of one material are paid for `get` of the other. There are no parts of a
/// step, so nothing is ever rounded in a trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    pub give: i32,
    pub get: i32,
}

/// What is exchanged: materials as indices into [`Resources`], and how many steps of the rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deal {
    pub sell: usize,
    pub buy: usize,
    pub steps: i32,
}

/// Why nothing was exchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeError {
    NoSuchMaterial,
    /// A material for itself.
    SameMaterial,
    /// No steps, or less than none.
    NothingChosen,
    /// The player hasn't got so much to sell, or has no room for so much of the other.
    TooMuch,
    /// It is somebody else's turn, the player is out, or the game is over.
    NotNow,
}

impl fmt::Display for TradeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            TradeError::NoSuchMaterial => "there is no such material",
            TradeError::SameMaterial => "a material can't be exchanged for itself",
            TradeError::NothingChosen => "nothing is chosen to exchange",
            TradeError::TooMuch => "there is not enough to exchange",
            TradeError::NotNow => "only the player whose turn it is can trade",
        })
    }
}

impl std::error::Error for TradeError {}

/// How much of `sell` a market takes for how much of `buy` (`2c6060`).
pub fn rate(market: Market, sell: usize, buy: usize) -> Result<Rate, TradeError> {
    let worth = |material: usize| VALUES.get(material).copied().ok_or(TradeError::NoSuchMaterial);
    let (sold, bought) = (worth(sell)?, worth(buy)? * market.factor());
    if sell == buy {
        return Err(TradeError::SameMaterial);
    }
    // gold is the small change: one of the material for as much whole gold as it brings
    if buy == GOLD {
        return Ok(Rate { give: 1, get: sold / bought });
    }
    // the smallest whole numbers: `give` of what is sold is worth exactly what is paid for `get`
    let common = greatest_common_divisor(sold, bought);
    Ok(Rate { give: bought / common, get: sold / common })
}

const GOLD: usize = 0;

fn greatest_common_divisor(a: i32, b: i32) -> i32 {
    if b == 0 { a } else { greatest_common_divisor(b, a % b) }
}

/// How many steps somebody with this purse can take at most (the limit of the scroll bar).
pub fn most(purse: &Resources, market: Market, sell: usize, buy: usize) -> Result<i32, TradeError> {
    let Rate { give, get } = rate(market, sell, buy)?;
    // `rate` knows both materials, so the purse has them
    let payable = purse[sell].max(0) / give;
    // Ours: the exe would add past the largest number and leave the player with nothing.
    let room = (i32::MAX - purse[buy].max(0)) / get;
    Ok(payable.min(room))
}

/// Exchange materials of the player whose turn it is. If that can't be done, nothing changes.
pub fn trade(state: &mut GameState, color: Color, market: Market, deal: Deal) -> Result<Rate, TradeError> {
    let Deal { sell, buy, steps } = deal;
    let rate = rate(market, sell, buy)?;
    let over = matches!(state.standing, Standing::Won { .. } | Standing::NobodyLeft);
    let player = state.players.get_mut(state.current_player);
    let player = player.filter(|p| p.color == color && p.alive && !over).ok_or(TradeError::NotNow)?;
    if steps < 1 {
        return Err(TradeError::NothingChosen);
    }
    if steps > most(&player.resources, market, sell, buy)? {
        return Err(TradeError::TooMuch);
    }
    // neither can overflow: `most` has compared both with what the player has
    player.resources[sell] -= rate.give * steps;
    player.resources[buy] += rate.get * steps;
    Ok(rate)
}
