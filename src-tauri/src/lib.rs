pub mod analysis;
pub mod catalog;
pub mod commands;
pub mod edit_recipe;
pub mod error;
pub mod export;
pub mod ingest;
pub mod models;
pub mod preview;
pub mod runtime;
pub mod test_fixtures;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    runtime::run();
}
