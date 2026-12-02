pub mod db;
pub mod history;
pub mod record;
pub mod watchlist;

pub use db::open_db;
pub use history::{PredictionHistory, history};
pub use record::record_predictions;
pub use watchlist::{
    WatchItem, add_watch, list_watch, record_analysis, remove_watch, remove_watches,
};

#[cfg(test)]
mod tests;
