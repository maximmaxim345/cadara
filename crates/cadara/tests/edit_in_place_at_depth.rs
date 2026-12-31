//! Editing a part in place inside an Assembly the open one places
//! (`docs/specs/edit-in-place.md`), on the Desk lamp of the example project: it stands on a
//! Pedestal, which places the Plinth and the Collar.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::occurrence::isometry;
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use nalgebra::{Isometry3, Point3};
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Desk lamp on screen and what leads to its Plinth.
struct Lamp {
    shell: ShellHarness,
    lamp: DataId,
    pedestal: (Uuid, DataId),
    plinth: (Uuid, DataId),
}

fn named(shell: &ShellHarness, data: DataId) -> String {
    let view = shell.project_view().expect("a tab is on screen");
    let document = view.owner_of(data).and_then(|id| view.open_document(id));
    document.map_or_default(|document| document.name().into_owned())
}

fn instances(shell: &ShellHarness, assembly: DataId) -> Vec<Instance> {
    let view = shell.project_view().expect("a tab is on screen");
    let data = view.open_data_by_id::<AssemblyModule>(assembly);
    data.map_or_default(|data| data.persistent.instances().to_vec())
}

impl Lamp {
    fn new() -> Self {
        let mut shell = ShellHarness::first_launch();
        shell.resize(1440.0, 900.0);
        let project = shell.project_index("Examples");
        shell.msg(&format!("openproject:{project}"));
        shell.msg("opendoc:5");
        shell.settle();
        let lamp = shell.tab_data().expect("a tab is on screen");
        assert_eq!(named(&shell, lamp), "Desk lamp");
        let placed = |within, name: &str| {
            let mut placed = instances(&shell, within).into_iter();
            let found = placed.find(|i| named(&shell, i.source) == name);
            found.map(|i| (i.id, i.source)).expect("it is placed")
        };
        let pedestal = placed(lamp, "Pedestal");
        let plinth = placed(pedestal.1, "Plinth");
        Self {
            shell,
            lamp,
            pedestal,
            plinth,
        }
    }

    fn way(&self) -> [Uuid; 2] {
        [self.pedestal.0, self.plinth.0]
    }

    /// Edits the Plinth in the lamp.
    fn enter(&mut self) {
        self.ask_for_the_plinth();
        self.shell.settle();
        assert_eq!(self.shell.tab_data(), Some(self.plinth.1));
    }

    fn ask_for_the_plinth(&mut self) {
        let at = |within, id| {
            let placed = instances(&self.shell, within);
            placed
                .iter()
                .position(|i| i.id == id)
                .expect("it is placed")
        };
        let (pedestal, plinth) = (
            at(self.lamp, self.pedestal.0),
            at(self.pedestal.1, self.plinth.0),
        );
        let message = format!("partinplace:{pedestal}/{plinth}");
        self.shell.workspace_msg(&message);
    }

    /// Where the Plinth lies in the lamp by the placements stored.
    fn stored(&self) -> Isometry3<f64> {
        let of = |within, id| {
            let placed = instances(&self.shell, within);
            let instance = placed.iter().find(|i| i.id == id);
            isometry(&instance.expect("it is placed").placement)
        };
        of(self.lamp, self.pedestal.0) * of(self.pedestal.1, self.plinth.0)
    }

    fn draft_of_the_plinth(&self) -> bool {
        let view = self.shell.project_view().expect("a tab is on screen");
        let plinth = view.open_data_by_id::<ModelingModule>(self.plinth.1);
        plinth.is_some_and(|part| part.session_data.draft.is_some())
    }

    fn change(&mut self, assembly: DataId, change: AssemblyTransaction) {
        self.shell.change_assembly(assembly, change);
        self.shell.settle();
    }

    /// Checks that editing in place ended with the notice `says`, right after the change that
    /// ended it, as a busy machine can settle the lamp for longer than a notice stays.
    fn ended(&mut self, says: &str) {
        assert_eq!(self.shell.notice().as_deref(), Some(says));
        self.shell.settle();
        assert_eq!(self.shell.tab_data(), Some(self.lamp));
        assert_eq!(self.shell.in_place(), None);
    }
}

fn close(a: iced::Point, b: iced::Point) -> bool {
    a.distance(b) < 0.5
}

#[test]
fn a_part_of_the_pedestal_is_edited_where_it_sits_in_the_lamp() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    let corner = Point3::new(20.0, 10.0, 5.0);
    let seen = lamp.shell.on_screen((lamp.stored() * corner).into());
    lamp.enter();
    let at = lamp.shell.in_place().expect("the tab edits in place");
    assert_eq!((at.around, &*at.way), (lamp.lamp, &lamp.way()[..]));
    assert_eq!((at.host, at.instance), (lamp.pedestal.1, lamp.plinth.0));
    assert!(lamp.shell.shows_text("‹ Back to Desk lamp"));
    assert!(lamp.shell.shows_text("Plinth in Pedestal in Desk lamp"));
    let shown = lamp.shell.on_screen(corner.into());
    assert!(close(seen, shown), "{seen:?} became {shown:?}");
}

#[test]
fn back_goes_to_the_lamp_in_one_step_and_shows_what_it_showed() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    lamp.shell.workspace_msg("part:0");
    let camera = lamp.shell.camera();
    let selection = |lamp: &Lamp| {
        let mut lines = lamp.shell.dump().into_iter();
        lines.find(|line| line.starts_with("debug dump suggestions"))
    };
    let selected = selection(&lamp);
    lamp.enter();
    lamp.shell.pan_camera(40.0, 0.0);
    lamp.shell.msg("backtohost");
    lamp.shell.settle();
    assert_eq!(lamp.shell.tab_data(), Some(lamp.lamp));
    assert_eq!(lamp.shell.in_place(), None);
    assert_eq!(lamp.shell.camera(), camera);
    assert_eq!(selection(&lamp), selected);
}

#[test]
fn the_view_goes_along_when_the_pedestal_moves_in_the_lamp() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    lamp.enter();
    let corner = Point3::new(20.0, 10.0, 5.0);
    let was = lamp.stored() * corner;
    let camera = lamp.shell.camera().expect("the view has a camera");
    let placement = Placement {
        translation: [60.0, -20.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    };
    // In coordinates of the part before the move, as the camera of its view reads them.
    let before = lamp.stored().inverse();
    let id = lamp.pedestal.0;
    let change = InstanceChange::SetPlacement(placement);
    lamp.change(lamp.lamp, AssemblyTransaction::EditInstance { id, change });
    lamp.shell.settle_drawn();
    let now = lamp.stored() * corner;
    assert!((now - was).norm() > 10.0, "the Pedestal moved");
    let window = iced::Rectangle::with_size(iced::Size::new(1440.0, 900.0));
    let expected = camera.world_to_screen((before * now).into(), window);
    let shown = lamp.shell.on_screen(corner.into());
    let expected = expected.expect("it lies before the camera");
    assert!(close(expected, shown), "{expected:?} but {shown:?}");
}

#[test]
fn removing_the_plinth_or_the_pedestal_ends_editing_and_keeps_the_draft() {
    let _serial = serial();
    for whole in [false, true] {
        let mut lamp = Lamp::new();
        lamp.enter();
        lamp.shell.driver_msg("add:extrude");
        lamp.shell.settle();
        assert!(lamp.draft_of_the_plinth());
        let (assembly, id, name) = if whole {
            (lamp.lamp, lamp.pedestal.0, "Pedestal")
        } else {
            (lamp.pedestal.1, lamp.plinth.0, "Plinth")
        };
        let change = AssemblyTransaction::RemoveInstance(id);
        lamp.shell.change_assembly(assembly, change);
        lamp.ended(&format!("{name} was removed, so editing in place ended."));
        assert!(lamp.draft_of_the_plinth(), "the draft waits in the Plinth");
    }
}

#[test]
fn another_assembly_in_place_of_the_pedestal_ends_editing_whatever_it_places() {
    let _serial = serial();
    let find = |lamp: &Lamp, within, id| {
        let mut placed = instances(&lamp.shell, within).into_iter();
        placed.find(|i| i.id == id).expect("it is placed")
    };
    // The Plinth under the same id, nothing at all and the Plinth under another id.
    for places in [Some(None), None, Some(Some(Uuid::from_u128(1)))] {
        let mut lamp = Lamp::new();
        lamp.enter();
        let pedestal = find(&lamp, lamp.lamp, lamp.pedestal.0);
        let plinth = find(&lamp, lamp.pedestal.1, lamp.plinth.0);
        let mut stand = None;
        lamp.shell.change_project(|view, cb| {
            let path = "/Stand".try_into().expect("a path");
            stand = Some(view.create_document::<AssemblyModule>(cb, path).primary);
        });
        let source = stand.expect("just made");
        if let Some(other) = places {
            let id = other.unwrap_or(plinth.id);
            let placed = Instance { id, ..plinth };
            lamp.change(source, AssemblyTransaction::AddInstance(placed));
        }
        assert!(
            lamp.shell.in_place().is_some(),
            "nothing it hangs on changed"
        );
        let table = lamp.lamp;
        lamp.shell.change_project(|view, cb| {
            let table = view.open_data_by_id::<AssemblyModule>(table);
            let table = table.expect("the lamp is there");
            table.apply_persistent(AssemblyTransaction::RemoveInstance(pedestal.id), cb);
            let other = Instance { source, ..pedestal };
            table.apply_persistent(AssemblyTransaction::AddInstance(other), cb);
        });
        lamp.ended("Pedestal was replaced, so editing in place ended.");
    }
}

#[test]
fn deleting_the_pedestal_s_document_ends_editing_and_names_it() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    lamp.enter();
    let pedestal = lamp.pedestal.1;
    lamp.shell.change_project(|view, cb| {
        let document = view.owner_of(pedestal).expect("a document holds it");
        let document = view.open_document(document).expect("it is there");
        document.delete(cb);
    });
    lamp.ended("Pedestal was deleted, so editing in place ended.");
}

#[test]
fn a_click_beside_the_plinth_names_the_part_and_not_the_pedestal_around_both() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    lamp.enter();
    lamp.shell.settle_drawn();
    // Around the axis of the Plinth, where the Collar stands on it. Each part is named once.
    let mut names = std::collections::BTreeSet::new();
    let across = [-16.0, -8.0, 0.0, 8.0, 16.0];
    let up = (0..12_u8).map(|step| 6.0 + 3.0 * f64::from(step));
    let around = up.flat_map(|z| across.into_iter().map(move |x| (x, z)));
    for [x, y, z] in around.flat_map(|(x, z)| across.map(|y| [x, y, z])) {
        let at = lamp.shell.on_screen([x, y, z]);
        lamp.shell.click_view(at);
        let notice = lamp.shell.notice().unwrap_or_default();
        if let Some((name, _)) = notice.split_once(" is only shown.") {
            names.insert(name.to_owned());
        }
    }
    assert!(names.contains("Collar"), "{names:?}");
    assert!(!names.contains("Pedestal"), "{names:?}");
}

#[test]
fn an_open_step_asks_for_the_lamp_alone_while_no_placement_has_values_of_its_own() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    lamp.shell.hold_first_builds();
    lamp.ask_for_the_plinth();
    lamp.shell.land_builds();
    for message in ["add:extrude", "value:30"] {
        lamp.shell.driver_msg(message);
        lamp.shell.draw();
        // The Plinth with its own values would be a second one the window waits for.
        assert_eq!(lamp.shell.builds_held(), 1, "{message}");
    }
}

#[test]
fn a_click_on_the_riser_names_it_and_not_the_part_of_it_that_was_hit() {
    let _serial = serial();
    let mut lamp = Lamp::new();
    lamp.enter();
    lamp.shell.settle_drawn();
    let on_the_riser = Point3::new(-20.0, 0.0, 75.0);
    let at = lamp.stored().inverse() * on_the_riser;
    let at = lamp.shell.on_screen(at.into());
    lamp.shell.click_view(at);
    let notice = lamp.shell.notice().expect("it says what was clicked");
    assert!(notice.starts_with("Riser is only shown."), "{notice}");
}
