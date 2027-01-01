// A program for the console would open one beside its window. The debug driver's output needs it.
#![cfg_attr(all(windows, not(debug_driver)), windows_subsystem = "windows")]

fn main() {
    cadara_lib::run_cadara()
}
