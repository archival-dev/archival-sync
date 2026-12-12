#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

mod copy;
mod format;
mod lanes;

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod badges;
#[cfg(target_os = "linux")]
mod host;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "linux")]
mod views;
#[cfg(target_os = "linux")]
mod window;

#[cfg(target_os = "linux")]
fn main() -> gtk::glib::ExitCode {
    app::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
