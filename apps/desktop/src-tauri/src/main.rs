// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(desktop)]
    if std::env::args().nth(1).as_deref() == Some(timebox_lib::CONNECTOR) {
        if let Err(e) = timebox_lib::connector() {
            eprintln!("TimeBox: {e}");
            std::process::exit(1);
        }
        return;
    }
    timebox_lib::run()
}
