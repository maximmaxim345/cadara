//! A program reads STEP files by starting itself again, the way the app does and with nothing
//! named by the test: from a folder with a space and letters of other languages in its name, and
//! still after somebody moved it while it runs.
//!
//! It has a `main` of its own, since the app looks for the hidden argument before anything else.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    model_io::step_reader::serve_if_asked();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let is = |name: &str| args.iter().any(|arg| arg == name);
    if is(native::AS_THE_APP) {
        native::run_as_the_app();
    } else if !is("--list") {
        native::a_program_reads_through_itself_also_once_moved();
    } else if !is("--ignored") {
        println!("a_program_reads_through_itself_also_once_moved: test");
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use model_io::step_reader::Reader;
    use modeling_module::operation::import::read_ahead;
    use occara::step::ReadWatch;
    use project::Attachment;
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub const AS_THE_APP: &str = "as-the-app";

    /// Reads a file for each line it gets and says how that went.
    pub fn run_as_the_app() {
        Reader::this_program().install();
        for _ in std::io::stdin().lines() {
            let file = include_str!("../../occara/tests/data/plate.step");
            let read = read_ahead(&Attachment::new(file.into()), &ReadWatch::new()).unwrap();
            println!("{:?}", read.map(|outline| outline.parts().count()));
        }
    }

    pub fn a_program_reads_through_itself_also_once_moved() {
        let folder =
            std::env::temp_dir().join(format!("cadara-own-program-{}", std::process::id()));
        let (downloads, applications) = (folder.join("Größe 図面"), folder.join("Applications"));
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&applications).unwrap();
        let name = Path::new("the app.exe");
        let program = downloads.join(name);
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();

        let mut app = Command::new(&program)
            .arg(AS_THE_APP)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut asks = app.stdin.take().unwrap();
        let mut answers = BufReader::new(app.stdout.take().unwrap());
        let mut read = || {
            asks.write_all(b"read\n").unwrap();
            let mut answer = String::new();
            answers.read_line(&mut answer).unwrap();
            assert_eq!(answer.trim(), "Ok(1)");
        };
        read();
        // Windows doesn't say where a running program was moved.
        if cfg!(unix) {
            std::fs::rename(&program, applications.join(name)).unwrap();
            read();
        }
        drop(asks);
        assert!(app.wait().unwrap().success());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
