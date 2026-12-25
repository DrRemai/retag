// Without this, Windows opens a console next to the window
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> gtk::glib::ExitCode {
    retag::ui::run()
}
