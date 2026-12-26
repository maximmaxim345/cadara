//! What the tests of drawings share. The project is the baseline `drawing`: the Part `Plate` of
//! 80 x 50 x 8 mm with four holes, the Assembly `Two plates` and a drawing of each. The one of the
//! plate shows it from the front, the top and the Iso corner.

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::explosion::{Along, ExplodeStep, Explosion};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use drawing_module::{Drawing, DrawingModule, DrawingTransaction};
use iced::Point;
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// Keeps the tests of this file from running at the same time in one process.
pub fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell with the document `name` of the baseline on screen, built and drawn.
pub fn showing(name: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.add_project(
        "Drawing",
        include_bytes!("../data/baselines/drawing.cadara"),
    );
    shell.resize(1400.0, 900.0);
    shell.msg("openproject:0");
    open(&mut shell, name);
    shell
}

pub fn open(shell: &mut ShellHarness, name: &str) {
    pick(shell, name);
    shell.settle();
}

pub fn pick(shell: &mut ShellHarness, name: &str) {
    shell.click_text(name);
    if shell.tab_kind().is_none() {
        shell.double_click_text(name);
    }
    // Lets go of the row, which the window does when the button comes up.
    shell.key("Escape");
}

pub fn drawing(shell: &ShellHarness) -> Drawing {
    let view = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    let drawing = view.open_data_by_id::<DrawingModule>(data);
    drawing.expect("the tab shows a drawing").persistent.clone()
}

/// Applies `change` to the drawing on screen as another person's.
pub fn change_drawing(shell: &mut ShellHarness, change: DrawingTransaction) {
    let data = shell.tab_data().expect("a tab is on screen");
    shell.change_project(|view, cb| {
        let drawing = view.open_data_by_id::<DrawingModule>(data);
        let drawing = drawing.expect("the tab shows a drawing");
        drawing.apply_persistent(change, cb);
    });
    shell.settle();
}

/// The number after `key` in the dump line `line`.
pub fn number(line: &str, key: &str) -> f64 {
    let at = line.find(key).unwrap_or_else(|| panic!("{key} in {line}")) + key.len();
    let digits: String = (line[at..].chars())
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    digits.parse().expect("a number")
}

/// The dump line of the view `name`.
pub fn line(shell: &ShellHarness, name: &str) -> String {
    let dump = shell.dump();
    let start = format!("view {name} ");
    (dump.iter())
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("the sheet shows {name}: {dump:#?}"))
        .clone()
}

/// Where the middle of the view `name` shows.
pub fn on_screen(shell: &ShellHarness, name: &str) -> Point {
    let line = line(shell, name);
    let place = &line[line.find("screen=").expect("a place on screen")..];
    let (x, y) = place.split_once(", ").expect("two numbers");
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let point = Point::new(number(x, "(") as f32, number(&format!("({y}"), "(") as f32);
    point
}

/// Where the dump places the middle of the view `name`.
pub fn at(shell: &ShellHarness, name: &str) -> [f64; 2] {
    pair(&line(shell, name), "at=(")
}

pub fn pair(line: &str, key: &str) -> [f64; 2] {
    let rest = &line[line.find(key).expect("the pair is there")..];
    [number(rest, key), number(rest, ", ")]
}

/// Where the place `on` of the sheet, in millimeters, shows.
pub fn sheet_point(shell: &ShellHarness, on: [f64; 2]) -> Point {
    let (front, shown) = (at(shell, "Front"), on_screen(shell, "Front"));
    let zoom = number(&shell.dump()[0], "zoom=");
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let off = [0, 1].map(|axis| ((on[axis] - front[axis]) * zoom) as f32);
    Point::new(shown.x + off[0], shown.y - off[1])
}

pub fn source_of(shell: &ShellHarness, name: &str) -> DataId {
    let view = shell.project_view().expect("a tab is on screen");
    let mut documents = view.documents();
    let named = documents.find(|document| document.name() == name);
    named.expect("the project holds it").primary()
}

/// A file of its own, gone with this.
pub struct Written(pub std::path::PathBuf);

impl Written {
    pub fn new(extension: &str) -> Self {
        let name = format!("cadara-{}.{extension}", uuid::Uuid::new_v4());
        Self(std::env::temp_dir().join(name))
    }

    /// Exports into it.
    pub fn export(&self, shell: &mut ShellHarness) {
        let extension = self.0.extension().expect("it has one").to_string_lossy();
        shell.workspace_msg(&format!("export:{extension}:{}", self.0.display()));
    }

    pub fn read(&self) -> String {
        std::fs::read_to_string(&self.0).expect("the file was written")
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub const LID_OFF: Uuid = Uuid::from_u128(1);

/// Lifts the second of the two plates by `height`, which leaves the first at z 0 to 8.
pub fn lifted(shell: &ShellHarness, assembly: DataId, height: f64) -> Vec<ExplodeStep> {
    let view = shell.project_view().expect("a tab is on screen");
    let data = view.open_data_by_id::<AssemblyModule>(assembly);
    let part = data.expect("it is the Assembly").persistent.instances()[1].id;
    vec![ExplodeStep {
        id: Uuid::from_u128(2),
        instances: [part].into(),
        along: Along::of_assembly([0.0, 0.0, 1.0]),
        distance: height,
        evenly: false,
    }]
}

/// The shell with a new drawing of the two plates at 1:2, which have the exploded view `Lid off`
/// lifting the second by 40 mm, and the Assembly.
pub fn with_exploded_view() -> (ShellHarness, DataId) {
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    let steps = lifted(&shell, assembly, 40.0);
    shell.change_assembly(
        assembly,
        AssemblyTransaction::AddExplosion(Explosion {
            id: LID_OFF,
            name: "Lid off".into(),
            steps,
            trails: true,
        }),
    );
    shell.settle();
    shell.msg("newdrawing");
    shell.settle();
    (shell, assembly)
}

/// Picks the exploded view `which` for the first view in its dialog.
pub fn explode(shell: &mut ShellHarness, which: &str) {
    shell.workspace_msg("editview:0");
    shell.workspace_msg(&format!("viewexploded:{which}"));
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
}
