mod app;
mod chat;
mod behaviour;
mod network;

use color_eyre::Result;
use app::App;

/// Runs the application and returns the exit code
#[tokio::main]
async fn main() -> Result<()> {
    color_eyre::install()?;
    let terminal = ratatui::init();
    let result = App::new().run(terminal).await;
    ratatui::restore();
    result
}
