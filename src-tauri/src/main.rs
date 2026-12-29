// Prevents an extra console window on Windows in release. Harmless on macOS.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `headlamp ext …` is the extension CLI (validate/test/install); no GUI.
    let args: Vec<String> = std::env::args().collect();
    if matches!(args.get(1).map(String::as_str), Some("--version" | "-V")) {
        headlamp_lib::print_version();
        return;
    }
    if args.get(1).map(String::as_str) == Some("ext") {
        std::process::exit(headlamp_lib::extensions::harness::cli(&args[2..]));
    }
    // `headlamp script …` checks and runs Script Commands; no GUI.
    if args.get(1).map(String::as_str) == Some("script") {
        std::process::exit(headlamp_lib::scripts::cli::cli(&args[2..]));
    }
    // `headlamp login-item …` shows or changes "Start at login"; no GUI.
    if args.get(1).map(String::as_str) == Some("login-item") {
        std::process::exit(headlamp_lib::login_item_cli(&args[2..]));
    }
    headlamp_lib::run();
}
