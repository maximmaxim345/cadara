// A program for the console would open one beside its window. The debug driver's output needs it.
#![cfg_attr(all(windows, not(debug_driver)), windows_subsystem = "windows")]

fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use model_io::step_reader::{serve_if_asked, Reader};
        // The app starts itself again for each STEP file it reads, which must start nothing else.
        serve_if_asked();
        Reader::this_program().install();
    }
    cadara_lib::run_cadara()
}
