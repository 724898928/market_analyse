pub mod db;
pub mod history;
pub mod record;
pub mod watchlist;

pub use db::open_db;
pub use history::{PredictionHistory, history};
pub use record::record_predictions;
pub use watchlist::{
    PinState, WatchList, add_watch, get_pin_limit, list_watch, record_analysis,
    remove_watch, remove_watches, set_pin, set_pin_limit,
};

#[cfg(test)]
mod tests;
