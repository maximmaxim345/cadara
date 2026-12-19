//! Extrude and Joint dialog sessions driven like a user, recording every log entry and draft
//! state they write and the status the dialog shows, compared with the records in
//! `tests/data/tool-sessions/`. With `CADARA_RECORD_TOOL_SESSIONS` set, a run writes the records.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::Point2D;
use modeling_module::ModelingModule;
use std::collections::HashMap;
use std::fmt::Write as _;

/// A session's record: the actions and what each wrote, ids numbered in order of appearance.
struct Record {
    text: String,
    ids: HashMap<String, usize>,
    log: usize,
    session: String,
    lines: Vec<String>,
}

impl Record {
    fn start(h: &mut WorkspaceHarness) -> Self {
        let mut record = Self {
            text: String::new(),
            ids: HashMap::new(),
            log: h.project().log_len(),
            session: String::new(),
            lines: Vec::new(),
        };
        record.session = record.session_of(h);
        record.lines = shown_lines(h);
        h.take_notices();
        record
    }

    fn msg(&mut self, h: &mut WorkspaceHarness, name: &str) {
        h.msg(name);
        self.note(h, &format!("msg {name}"));
    }

    fn click(&mut self, h: &mut WorkspaceHarness, at: [f64; 3]) {
        h.click_world(at);
        self.note(h, &format!("click {at:?}"));
    }

    fn note(&mut self, h: &mut WorkspaceHarness, action: &str) {
        writeln!(self.text, "> {action}").unwrap();
        let bytes = h
            .project()
            .to_bytes(&modules::registry())
            .expect("the project serializes");
        let json = project::format::decode(&bytes).expect("the project decodes");
        let body: serde_json::Value = serde_json::from_slice(&json).expect("the log is JSON");
        let log = body["log"].as_array().expect("the body holds a log");
        for entry in &log[self.log..] {
            let mut entry = entry.clone();
            entry
                .as_object_mut()
                .expect("an entry is an object")
                .remove("wall_clock");
            rounded(&mut entry);
            let line = self.numbered(&entry.to_string());
            writeln!(self.text, "log {line}").unwrap();
        }
        self.log = log.len();
        let session = self.session_of(h);
        if session != self.session {
            let line = self.numbered(&session);
            writeln!(self.text, "session {line}").unwrap();
            self.session = session;
        }
        let lines = shown_lines(h);
        if lines != self.lines {
            for line in &lines {
                let line = self.numbered(line);
                writeln!(self.text, "shows {line}").unwrap();
            }
            self.lines = lines;
        }
        for notice in h.take_notices().into_iter().chain(h.notice()) {
            writeln!(self.text, "notice {notice}").unwrap();
        }
    }

    fn session_of(&self, h: &WorkspaceHarness) -> String {
        let view = h.view();
        let mut session = match view.open_data_by_id::<ModelingModule>(h.data()) {
            Some(data) => serde_json::to_value(data.session_data),
            None => serde_json::to_value(
                view.open_data_by_id::<AssemblyModule>(h.data())
                    .expect("the harness opens a part or an assembly")
                    .session_data,
            ),
        }
        .expect("session data serializes");
        rounded(&mut session);
        session.to_string()
    }

    /// `text` with every id replaced by its number in the record.
    fn numbered(&mut self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some((at, id)) = next_id(rest) {
            out.push_str(&rest[..at]);
            let count = self.ids.len();
            let n = *self.ids.entry(id.to_string()).or_insert(count);
            write!(out, "#{n}").unwrap();
            rest = &rest[at + id.len()..];
        }
        out.push_str(rest);
        out
    }

    /// Compares the record with `tests/data/tool-sessions/<name>.txt`, or writes it there.
    fn check(self, name: &str) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/tool-sessions")
            .join(format!("{name}.txt"));
        if std::env::var_os("CADARA_RECORD_TOOL_SESSIONS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &self.text).unwrap();
            return;
        }
        // A Windows checkout can give the record CRLF line ends.
        let recorded = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} cannot be read: {e}", path.display()))
            .replace("\r\n", "\n");
        if recorded != self.text {
            let first = recorded
                .lines()
                .zip(self.text.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| recorded.lines().count().min(self.text.lines().count()));
            panic!(
                "{name} differs from its record from line {}:\nrecorded: {:?}\nnow:      {:?}",
                first + 1,
                recorded.lines().nth(first),
                self.text.lines().nth(first),
            );
        }
    }
}

/// Rounds every fraction in `value` to 1e-6, as kernel results agree that far across platforms.
fn rounded(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Number(n) if n.is_f64() => {
            let v = n.as_f64().expect("checked above");
            let v = (v * 1e6).round() / 1e6 + 0.0;
            *n = serde_json::Number::from_f64(v).expect("a rounded number is finite");
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(rounded),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(rounded),
        _ => {}
    }
}

/// Where the first id in `text` starts, and the id.
fn next_id(text: &str) -> Option<(usize, &str)> {
    let bytes = text.as_bytes();
    let shape = [8, 4, 4, 4, 12];
    (0..bytes.len().saturating_sub(35)).find_map(|start| {
        let candidate = &text.get(start..start + 36)?;
        let mut parts = candidate.split('-');
        let fits = shape.iter().all(|len| {
            parts
                .next()
                .is_some_and(|p| p.len() == *len && p.bytes().all(|b| b.is_ascii_hexdigit()))
        });
        fits.then_some((start, *candidate))
    })
}

/// The dump lines of what the open dialog shows: its fields, status lines and joint.
fn shown_lines(h: &WorkspaceHarness) -> Vec<String> {
    h.dump()
        .into_iter()
        .filter(|l| {
            ["fields:", "status:", "accept:", "joint:", "assembly:"]
                .iter()
                .any(|p| l.starts_with(&format!("debug dump {p}")))
        })
        .collect()
}

/// A part with a finished 40 x 25 mm rectangle sketch on the XY plane.
fn sketched_part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part
}

#[test]
fn extrude_accepted_with_its_defaults() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "accept");
    r.check("extrude-defaults");
}

#[test]
fn extrude_with_a_typed_depth_mode_and_flip() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "value:12.5");
    r.msg(&mut part, "extent:symmetric");
    r.msg(&mut part, "extent:blind");
    r.msg(&mut part, "emode:newbody");
    r.msg(&mut part, "flip");
    r.msg(&mut part, "accept");
    r.check("extrude-depth");
}

#[test]
fn extrude_to_a_face() {
    let mut part = sketched_part();
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(20.0, 12.5);
    part.click_sketch(25.0, 12.5);
    part.msg("finish");
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "extent:toface");
    r.msg(&mut part, "accept");
    r.click(&mut part, [35.0, 20.0, 20.0]);
    r.msg(&mut part, "accept");
    r.check("extrude-to-face");
}

#[test]
fn extrude_to_a_datum_plane() {
    let mut part = sketched_part();
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg("value:offset=15");
    part.msg("accept");
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "extent:toface");
    r.msg(&mut part, "row:1");
    r.msg(&mut part, "accept");
    r.check("extrude-to-datum");
}

#[test]
fn extrude_refuses_a_value_it_cannot_take() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "value:abc");
    r.msg(&mut part, "accept");
    r.msg(&mut part, "value:0");
    r.msg(&mut part, "accept");
    r.msg(&mut part, "value:5");
    r.msg(&mut part, "accept");
    r.check("extrude-refused");
}

#[test]
fn extrude_cancelled_then_reopened_by_undo() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "value:7");
    r.msg(&mut part, "cancel");
    r.msg(&mut part, "undo");
    r.msg(&mut part, "cancel");
    r.check("extrude-cancel");
}

#[test]
fn extrude_undo_and_redo_inside_its_draft() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "value:7");
    r.msg(&mut part, "emode:subtract");
    r.msg(&mut part, "undo");
    r.msg(&mut part, "undo");
    r.msg(&mut part, "redo");
    r.msg(&mut part, "accept");
    r.check("extrude-draft-undo");
}

#[test]
fn extrude_accepted_then_undone_and_edited() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "value:12");
    r.msg(&mut part, "accept");
    r.msg(&mut part, "undo");
    r.msg(&mut part, "redo");
    r.msg(&mut part, "edit:1");
    r.msg(&mut part, "value:8");
    r.msg(&mut part, "accept");
    r.check("extrude-accept-undo");
}

/// The window point after `grab=` in the `dump` line starting with `start`.
fn grab_point(h: &WorkspaceHarness, start: &str) -> iced::Point {
    let line = h
        .dump()
        .into_iter()
        .find(|l| l.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {:#?}", h.dump()));
    let rest = &line[line.find("grab=Some(").expect("the handle shows")..];
    let numbers: Vec<f32> = rest
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|word| !word.is_empty())
        .take(2)
        .map(|word| word.parse().expect("a number"))
        .collect();
    iced::Point::new(numbers[0], numbers[1])
}

/// Drags from `from` by `by` window pixels in steps a frame apart, like a hand.
fn drag(h: &mut WorkspaceHarness, from: iced::Point, by: iced::Vector) {
    h.move_to(from);
    h.press();
    for step in 1..=6u8 {
        h.wait(30);
        let t = f32::from(step) / 6.0;
        h.move_to(from + by * t);
    }
    h.wait(30);
    h.release();
}

#[test]
fn extrude_dragged_from_the_selection_then_typed() {
    let mut part = sketched_part();
    let mut r = Record::start(&mut part);
    part.click_region([20.0, 12.5, 0.0], Point2D::new(20.0, 12.5));
    r.note(&mut part, "click the region at 20, 12.5");
    let grab = grab_point(&part, "debug dump value handle: Selection(Extrude)");
    drag(&mut part, grab, iced::Vector::new(0.0, -60.0));
    r.note(&mut part, "drag the selection handle up");
    r.msg(&mut part, "value:30");
    r.msg(&mut part, "undo");
    r.msg(&mut part, "redo");
    r.msg(&mut part, "accept");
    r.check("extrude-selection-drag");
}

#[test]
fn extrude_to_a_face_chosen_again_after_reopening_then_undone() {
    let mut part = sketched_part();
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(20.0, 12.5);
    part.click_sketch(25.0, 12.5);
    part.msg("finish");
    let mut r = Record::start(&mut part);
    r.msg(&mut part, "add:extrude");
    r.msg(&mut part, "extent:toface");
    r.click(&mut part, [35.0, 20.0, 20.0]);
    part.reopen();
    r.note(&mut part, "reopen");
    r.msg(&mut part, "extent:toface");
    r.msg(&mut part, "undo");
    r.msg(&mut part, "accept");
    r.check("extrude-to-face-again");
}

#[test]
fn extrude_in_an_inline_part_reads_the_assembly_parameters() {
    let mut a = WorkspaceHarness::assembly();
    a.msg("addparam:gap=7");
    a.msg("newpart");
    let part = {
        let view = a.view();
        let assembly = view
            .open_data_by_id::<AssemblyModule>(a.data())
            .expect("the assembly is open");
        assembly.persistent.instances()[0].source
    };
    a.open_tab(part);
    a.msg("add:sketch");
    a.msg("plane:xy");
    a.msg("tool:rect");
    a.click_sketch(0.0, 0.0);
    a.click_sketch(40.0, 25.0);
    a.msg("finish");
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:extrude");
    r.msg(&mut a, "value:gap*2");
    r.msg(&mut a, "accept");
    r.check("extrude-outer-parameter");
}

/// The assembly of the recovery fixture: a grounded box at x 10 to 50 and a free one at x 60
/// to 100, both 25 mm deep and 10 mm high.
fn two_boxes() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

/// The two instances of [`two_boxes`], the grounded one first.
fn instances(h: &WorkspaceHarness) -> Vec<uuid::Uuid> {
    let view = h.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(h.data())
        .expect("the assembly is open");
    data.persistent.instances().iter().map(|i| i.id).collect()
}

const TOP_OF_FREE: [f64; 3] = [80.0, 12.5, 10.0];
const SIDE_OF_FREE: [f64; 3] = [80.0, 0.0, 5.0];
const TOP_OF_GROUNDED: [f64; 3] = [30.0, 12.5, 10.0];
const SIDE_OF_GROUNDED: [f64; 3] = [30.0, 0.0, 5.0];
/// On the top face half a millimeter from the middle of its front edge, so the click snaps to the
/// edge with the top face under it, never the side face on the far side of the edge.
const EDGE_OF_GROUNDED: [f64; 3] = [30.0, 0.5, 10.0];

#[test]
fn joint_accepted_with_its_defaults() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "accept");
    r.check("joint-defaults");
}

#[test]
fn joint_seeded_from_two_selected_parts() {
    let mut a = two_boxes();
    let parts = instances(&a);
    a.select_parts(&parts);
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.msg(&mut a, "accept");
    r.check("joint-selected");
}

#[test]
fn joint_with_its_motion_axis_values_and_limits() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "jtype:revolute");
    r.msg(&mut a, "value:angle=30");
    r.msg(&mut a, "jaxis:x");
    r.msg(&mut a, "jaxis:z");
    r.msg(&mut a, "flip");
    r.msg(&mut a, "jlimit:maximum_angle");
    r.msg(&mut a, "value:maximum_angle=45");
    r.msg(&mut a, "jtype:slider");
    r.msg(&mut a, "value:offset=4");
    r.msg(&mut a, "accept");
    r.check("joint-values");
}

#[test]
fn joint_refuses_both_snaps_on_one_part_and_an_open_snap() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.msg(&mut a, "accept");
    r.click(&mut a, TOP_OF_FREE);
    r.msg(&mut a, "parthide:0");
    r.click(&mut a, SIDE_OF_FREE);
    r.msg(&mut a, "accept");
    r.msg(&mut a, "parthide:0");
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "jtype:slider");
    r.msg(&mut a, "value:offset=abc");
    r.msg(&mut a, "accept");
    r.msg(&mut a, "value:offset=2");
    r.msg(&mut a, "accept");
    r.check("joint-refused");
}

#[test]
fn joint_cancelled_then_reopened_by_undo() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "cancel");
    r.msg(&mut a, "undo");
    r.msg(&mut a, "cancel");
    r.check("joint-cancel");
}

#[test]
fn joint_undo_and_redo_inside_its_draft() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "jtype:revolute");
    r.msg(&mut a, "undo");
    r.msg(&mut a, "undo");
    r.msg(&mut a, "redo");
    r.msg(&mut a, "accept");
    r.check("joint-draft-undo");
}

#[test]
fn joint_accepted_then_undone_and_edited() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "accept");
    r.msg(&mut a, "undo");
    r.msg(&mut a, "redo");
    r.msg(&mut a, "editjoint:0");
    r.msg(&mut a, "jtype:slider");
    r.msg(&mut a, "value:offset=3");
    r.msg(&mut a, "accept");
    r.check("joint-accept-undo");
}

#[test]
fn joint_offset_typed_in_steps_undoes_as_one() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, TOP_OF_GROUNDED);
    r.msg(&mut a, "jtype:slider");
    r.msg(&mut a, "value:offset=3");
    r.msg(&mut a, "value:offset=35");
    r.msg(&mut a, "undo");
    r.msg(&mut a, "redo");
    r.msg(&mut a, "accept");
    r.check("joint-offset-typing");
}

#[test]
fn joint_axis_follows_the_second_snap_until_chosen() {
    let mut a = two_boxes();
    let mut r = Record::start(&mut a);
    r.msg(&mut a, "add:joint");
    r.click(&mut a, TOP_OF_FREE);
    r.click(&mut a, EDGE_OF_GROUNDED);
    r.msg(&mut a, "field:second");
    r.click(&mut a, SIDE_OF_GROUNDED);
    r.msg(&mut a, "jaxis:x");
    r.msg(&mut a, "field:second");
    r.click(&mut a, EDGE_OF_GROUNDED);
    r.msg(&mut a, "undo");
    r.msg(&mut a, "accept");
    r.check("joint-axis-follows");
}
