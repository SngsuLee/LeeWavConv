#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod converter;
mod models;
mod ui;

use native_windows_gui as nwg;
use nwg::NativeUi;

fn main() {
    nwg::init().expect("Failed to init Native Windows GUI");

    // Enable visual styles (modern Windows look)
    let _com = nwg::Font::set_global_family("Segoe UI").ok();

    let app = ui::App::build_ui(Default::default()).expect("Failed to build UI");
    app.init_list_view();
    app.init_win32();

    nwg::dispatch_thread_events();
}
