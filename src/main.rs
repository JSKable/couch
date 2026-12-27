#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod apps;
mod art;
mod browser;
mod core;
mod data;
mod icons;
mod input;
mod launch;
mod osk;
mod own;
mod store;
mod ui;

const HELP: &str = "Couch, a game launcher for the TV

couch                      Open the launcher
couch --windowed           Open it in a window
couch --demo               Use made-up games; no accounts, nothing is saved
couch --browser [ADDRESS]  Open only the browser
      --app NAME           ...as a web app, without address and bookmarks
      --controls HOW       ...with pointer (default), keys or pad
      --tv                 ...asking the site for its TV version
couch --version            Show the version";

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,gilrs=error")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => println!("{HELP}"),
        Some("--version") => println!("couch {}", env!("CARGO_PKG_VERSION")),
        Some("--browser" | "--sign-in") => match browser::Opts::from_args(&args) {
            Some(o) => browser::run(o),
            None => eprintln!("{HELP}"),
        },
        _ => ui::run(has("--demo"), has("--windowed")),
    }
}
