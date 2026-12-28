// Evita la ventana de consola adicional en Windows en compilaciones release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    par2_rvc_lib::run()
}
