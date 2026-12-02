mod app;
mod enrichment;
mod platform;
mod reminders;
mod scheduler;
mod store;
mod text;
mod ui;

#[cfg(test)]
mod integration_tests;

fn main() {
    if let Err(error) = app::run() {
        eprintln!("Ivrit could not start: {error:#}");
        std::process::exit(1);
    }
}
