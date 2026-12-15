mod daemon;
mod protocol;
mod store;
mod ui;

use crate::protocol::{Request, Response};

fn main() {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("daemon") | Some("--daemon") => {
            if let Err(e) = daemon::run_daemon() {
                eprintln!("winclip daemon error: {e}");
                std::process::exit(1);
            }
        }
        Some("clear") | Some("--clear") => match daemon::send_request(&Request::ClearUnpinned) {
            Ok(Response::Ok) => println!("Cleared unpinned clipboard history."),
            Ok(Response::Error(e)) => {
                eprintln!("Error: {e}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
            _ => {}
        },
        Some("-h") | Some("--help") | Some("help") => {
            print_help();
        }
        None | Some("show") | Some("--show") => {
            if let Err(e) = ui::run_popup() {
                eprintln!("winclip UI error: {e}");
                std::process::exit(1);
            }
        }
        Some(other) => {
            eprintln!("Unknown command: {other}");
            print_help();
            std::process::exit(1);
        }
    }
}

fn print_help() {
    println!(
        "winclip — Lightweight Windows-style (Win+V) clipboard manager for Linux\n\n\
         USAGE:\n\
           winclip           Open the clipboard history popup (bind this to Super+V)\n\
           winclip daemon    Run the background clipboard watcher service\n\
           winclip clear     Clear all unpinned clipboard items\n\
           winclip --help    Show this help message"
    );
}
