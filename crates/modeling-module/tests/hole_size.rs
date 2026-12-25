//! The screw sizes of the Hole dialog: what picking one fills and what makes a hole custom again.

use modeling_module::expression::{Expression, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::hole_size::{
    HoleFit, HoleShape, HoleSize, HoleStandard, ISO_METRIC,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::session_data::{SessionChange, SessionData};
use modeling_module::tool::StepTool;
use module::DataSection;
use uuid::Uuid;

const FITS: [HoleFit; 4] = [
    HoleFit::TapDrill,
    HoleFit::Close,
    HoleFit::Normal,
    HoleFit::Loose,
];

fn sized(hole: &Hole, designation: &str, fit: HoleFit) -> Hole {
    let mut hole = hole.clone();
    hole.pick_size(Some(HoleSize::metric(designation, fit)));
    hole
}

fn counterbore() -> Hole {
    let hole = Hole::default();
    Hole {
        kind: hole.counterbore(),
        ..hole
    }
}

fn countersink() -> Hole {
    let hole = Hole::default();
    Hole {
        kind: hole.countersink(),
        ..hole
    }
}

/// An open Hole dialog.
struct Dialog {
    persistent: PersistentData,
    session: SessionData,
}

impl Dialog {
    fn open(hole: Hole) -> Self {
        let draft = StepTool::new_draft(
            Uuid::from_u128(1),
            "Hole 1".into(),
            ModelingOperation::Hole(hole),
            None,
            None,
        );
        let mut session = SessionData::default();
        session.apply(SessionChange::OpenDraft(draft));
        Self {
            persistent: PersistentData::default(),
            session,
        }
    }

    /// Opens the dialog of a hole saved as `hole`.
    fn open_saved(hole: Hole) -> Self {
        let mut persistent = PersistentData::default();
        persistent.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(1),
            before: None,
            name: "Hole 1".into(),
            operation: ModelingOperation::Hole(hole),
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
        let mut session = SessionData::default();
        let committed = persistent.steps()[0].clone();
        session.apply(SessionChange::OpenDraft(StepTool::edit_draft(committed)));
        Self {
            persistent,
            session,
        }
    }

    fn tool(&self) -> StepTool<'_> {
        StepTool::new(&self.persistent, &self.session)
    }

    fn edit(&mut self, edits: Vec<ModelingTransaction>) {
        self.session.apply(SessionChange::CheckpointDraft);
        for edit in edits {
            self.session.apply(SessionChange::EditDraft(edit));
        }
    }

    fn pick(&mut self, designation: &str, fit: HoleFit) {
        self.edit(
            self.tool()
                .size_edits(Some(HoleSize::metric(designation, fit))),
        );
    }

    fn pick_from(&mut self, standard: HoleStandard, designation: &str) {
        let size = HoleSize::new(standard, designation, HoleFit::Normal);
        self.edit(self.tool().size_edits(Some(size)));
    }

    /// Presses the type buttons of `shapes` one after another.
    fn switch(&mut self, shapes: &[HoleShape]) {
        for shape in shapes {
            let hole = self.tool().reshaped(*shape).expect("another shape");
            self.edit(self.tool().reshape_edits(hole));
        }
    }

    fn depth(&self) -> f64 {
        match self.hole().extent {
            ExtrudeExtent::Blind { depth } => depth,
            _ => panic!("the hole has no depth"),
        }
    }

    fn type_value(&mut self, number: Number, value: f64) {
        let operation = self
            .tool()
            .with_number(number, value)
            .expect("the dialog is open");
        self.edit(self.tool().edits(&operation));
    }

    fn type_expression(&mut self, number: Number, text: &str) {
        self.edit(vec![ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(1),
            input: Input::Number(number),
            expression: Some(Expression::new(text, Units::default())),
            settled: None,
        }]);
    }

    fn expressions(&self) -> Vec<Input> {
        let draft = self.tool().draft().expect("the dialog is open");
        draft.item.expressions.iter().map(|(i, _)| *i).collect()
    }

    fn hole(&self) -> &Hole {
        match &self
            .tool()
            .draft()
            .expect("the dialog is open")
            .item
            .operation
        {
            ModelingOperation::Hole(hole) => hole,
            other => panic!("expected a hole, got {other:?}"),
        }
    }
}

/// Copied apart from the table of the app: tap drill, close, normal and loose
/// fit, counterbore diameter and depth, countersink diameter.
type Row = (&'static str, [f64; 4], Option<(f64, f64)>, Option<f64>);
#[rustfmt::skip]
const STANDARD: [Row; 22] = [
    ("M1.6", [1.25, 1.7, 1.8, 2.0], None, None),
    ("M2", [1.6, 2.2, 2.4, 2.6], None, None),
    ("M2.5", [2.05, 2.7, 2.9, 3.1], None, None),
    ("M3", [2.5, 3.2, 3.4, 3.6], Some((6.5, 3.4)), Some(6.94)),
    ("M3.5", [2.9, 3.7, 3.9, 4.2], None, None),
    ("M4", [3.3, 4.3, 4.5, 4.8], Some((8.0, 4.4)), Some(9.18)),
    ("M5", [4.2, 5.3, 5.5, 5.8], Some((10.0, 5.4)), Some(11.47)),
    ("M6", [5.0, 6.4, 6.6, 7.0], Some((11.0, 6.4)), Some(13.71)),
    ("M7", [6.0, 7.4, 7.6, 8.0], None, None),
    ("M8", [6.8, 8.4, 9.0, 10.0], Some((15.0, 8.6)), Some(18.25)),
    ("M10", [8.5, 10.5, 11.0, 12.0], Some((18.0, 10.6)), Some(22.73)),
    ("M12", [10.2, 13.0, 13.5, 14.5], Some((20.0, 12.6)), Some(27.21)),
    ("M14", [12.0, 15.0, 15.5, 16.5], Some((24.0, 14.6)), Some(31.19)),
    ("M16", [14.0, 17.0, 17.5, 18.5], Some((26.0, 16.6)), Some(33.99)),
    ("M18", [15.5, 19.0, 20.0, 21.0], None, None),
    ("M20", [17.5, 21.0, 22.0, 24.0], Some((33.0, 20.6)), Some(40.71)),
    ("M22", [19.5, 23.0, 24.0, 26.0], None, None),
    ("M24", [21.0, 25.0, 26.0, 28.0], Some((40.0, 24.8)), None),
    ("M27", [24.0, 28.0, 30.0, 32.0], None, None),
    ("M30", [26.5, 31.0, 33.0, 35.0], None, None),
    ("M33", [29.5, 34.0, 36.0, 38.0], None, None),
    ("M36", [32.0, 37.0, 39.0, 42.0], None, None),
];

const THROUGH_BOTH_POCKETS: [[HoleShape; 3]; 2] = [
    [HoleShape::Hexagon, HoleShape::DShaft, HoleShape::Round],
    [HoleShape::DShaft, HoleShape::Hexagon, HoleShape::Round],
];

#[test]
fn every_round_hole_comes_back_from_both_pockets() {
    let mut holes = Vec::new();
    for standard in [
        HoleStandard::IsoMetric,
        HoleStandard::HeatSetInsert,
        HoleStandard::WoodScrew,
    ] {
        for name in standard.designations() {
            let mut dialog = Dialog::open(Hole::default());
            dialog.pick_from(standard, name);
            holes.push(dialog.hole().clone());
            if standard == HoleStandard::IsoMetric {
                dialog.edit(dialog.tool().thread_edits(true));
                assert!(dialog.hole().thread.is_some());
                holes.push(dialog.hole().clone());
            }
        }
    }
    holes.extend([0.8, 2.4, 7.3, 60.0].map(Hole::new));
    for hole in holes {
        for shapes in THROUGH_BOTH_POCKETS {
            let mut dialog = Dialog::open(hole.clone());
            dialog.switch(&shapes);
            assert_eq!(dialog.hole(), &hole, "through {shapes:?}");
            dialog.switch(&shapes);
            assert_eq!(dialog.hole(), &hole, "twice through {shapes:?}");
        }
    }
}

#[test]
fn a_pocket_switched_to_after_the_other_one_fits_the_screw() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.pick("M2", HoleFit::Normal);
    dialog.switch(&[HoleShape::DShaft, HoleShape::Hexagon]);
    let nut = HoleSize::new(HoleStandard::HexNut, "M2", HoleFit::Normal);
    assert_eq!(dialog.hole().size, Some(nut));
}

#[test]
fn a_size_picked_in_a_pocket_replaces_the_one_from_before() {
    for (standard, picked, screw) in [
        (HoleStandard::HexNut, "M8", Some("M8")),
        (HoleStandard::DShaft, "6 x 4.5 mm", None),
    ] {
        let mut dialog = Dialog::open(Hole::default());
        dialog.pick("M2", HoleFit::Normal);
        dialog.switch(&[HoleShape::Hexagon, HoleShape::DShaft]);
        dialog.pick_from(standard, picked);
        dialog.switch(&[HoleShape::Round]);
        let size = screw.map(|name| HoleSize::metric(name, HoleFit::Normal));
        assert_eq!(dialog.hole().size, size, "after {picked}");
    }
}

#[test]
fn a_switch_brings_the_parameters_behind_the_numbers_back() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.type_expression(Number::Diameter, "bore");
    dialog.type_expression(Number::HoleDepth, "plate");
    let typed = dialog.expressions();
    assert_eq!(typed.len(), 2);
    dialog.switch(&[HoleShape::DShaft, HoleShape::Hexagon]);
    assert!(dialog.expressions().is_empty());
    dialog.switch(&[HoleShape::Round]);
    let mut back = dialog.expressions();
    back.sort_by_key(|input| typed.iter().position(|typed| typed == input));
    assert_eq!(back, typed);
}

#[test]
fn a_typed_depth_comes_back_once_no_size_fills_it() {
    let insert = (HoleStandard::HeatSetInsert, "M3 x 5.7");
    let nut = (HoleStandard::HexNut, "M5");
    for looked_at in [vec![insert], vec![nut], vec![insert, nut]] {
        for size in ["M5", "M6"] {
            let mut dialog = Dialog::open(Hole::default());
            dialog.pick("M5", HoleFit::Normal);
            dialog.type_value(Number::HoleDepth, 20.0);
            for (standard, name) in &looked_at {
                dialog.pick_from(*standard, name);
                assert!(dialog.depth() < 7.0);
            }
            dialog.pick(size, HoleFit::Normal);
            assert_eq!(
                dialog.depth().to_bits(),
                20.0_f64.to_bits(),
                "{looked_at:?}"
            );
        }
    }
}

#[test]
fn a_typed_depth_comes_back_with_its_expression() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.type_value(Number::HoleDepth, 21.0);
    dialog.type_expression(Number::HoleDepth, "plate");
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 5.7");
    assert!(dialog.expressions().is_empty());
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.depth().to_bits(), 21.0_f64.to_bits());
    assert_eq!(dialog.expressions(), [Input::Number(Number::HoleDepth)]);
}

#[test]
fn a_saved_hole_gets_its_depth_back_after_an_insert_was_looked_at() {
    let mut saved = Hole::default();
    saved.pick_size(Some(HoleSize::metric("M5", HoleFit::Normal)));
    saved.extent = ExtrudeExtent::Blind { depth: 17.0 };
    let mut dialog = Dialog::open_saved(saved);
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 5.7");
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.depth().to_bits(), 17.0_f64.to_bits());

    let mut insert = Hole::default();
    insert.pick_size(Some(HoleSize::new(
        HoleStandard::HeatSetInsert,
        "M3 x 5.7",
        HoleFit::Normal,
    )));
    let mut dialog = Dialog::open_saved(insert);
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.depth().to_bits(), 11.0_f64.to_bits());
}

#[test]
fn every_size_has_the_numbers_of_the_standards() {
    let rows: Vec<Row> = ISO_METRIC
        .iter()
        .map(|row| {
            (
                row.designation,
                FITS.map(|fit| row.diameter(fit)),
                row.counterbore.map(|head| (head.diameter, head.depth)),
                row.countersink,
            )
        })
        .collect();
    assert_eq!(rows, STANDARD);
}

#[test]
fn a_size_fills_the_diameter_of_its_fit() {
    let diameters = FITS.map(|fit| sized(&Hole::default(), "M5", fit).diameter());
    assert_eq!(diameters, [4.2, 5.3, 5.5, 5.8]);
}

#[test]
fn a_size_fills_the_counterbore_of_a_socket_head_screw() {
    assert_eq!(
        sized(&counterbore(), "M5", HoleFit::Normal).kind,
        HoleKind::Counterbore {
            diameter: 5.5,
            bore_diameter: 10.0,
            bore_depth: 5.4,
        }
    );
}

#[test]
fn a_size_fills_the_countersink_of_a_socket_countersunk_screw() {
    assert_eq!(
        sized(&countersink(), "M5", HoleFit::Close).kind,
        HoleKind::Countersink {
            diameter: 5.3,
            sink_diameter: 11.47,
            angle: std::f64::consts::FRAC_PI_2,
        }
    );
}

#[test]
fn a_sized_hole_turned_counterbore_takes_the_standard_head() {
    let hole = sized(&Hole::default(), "M8", HoleFit::Normal);
    assert_eq!(
        hole.counterbore(),
        HoleKind::Counterbore {
            diameter: 9.0,
            bore_diameter: 15.0,
            bore_depth: 8.6,
        }
    );
}

#[test]
fn a_size_without_a_standard_head_starts_the_recess_from_the_hole() {
    let hole = sized(
        &sized(&counterbore(), "M5", HoleFit::Normal),
        "M30",
        HoleFit::Normal,
    );
    assert!(hole.standard_counterbore().is_none());
    let HoleKind::Counterbore { bore_diameter, .. } = hole.kind else {
        panic!("the type changed: {:?}", hole.kind);
    };
    assert!(bore_diameter > 33.0, "{bore_diameter}");
}

#[test]
fn another_fit_keeps_a_typed_head() {
    let mut dialog = Dialog::open(counterbore());
    dialog.pick("M5", HoleFit::Normal);
    dialog.type_value(Number::CounterboreDiameter, 12.0);
    dialog.edit(dialog.tool().fit_edits(HoleFit::Loose));
    assert_eq!(
        dialog.hole().kind,
        HoleKind::Counterbore {
            diameter: 5.8,
            bore_diameter: 12.0,
            bore_depth: 5.4,
        }
    );
}

#[test]
fn picking_the_same_size_again_restores_its_head() {
    let mut dialog = Dialog::open(counterbore());
    dialog.pick("M5", HoleFit::Normal);
    let sized = dialog.hole().clone();
    dialog.type_value(Number::CounterboreDiameter, 12.0);
    dialog.type_expression(Number::CounterboreDepth, "head");
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.hole().kind, sized.kind);
    assert_eq!(dialog.expressions(), []);
}

#[test]
fn a_size_deepens_a_hole_nobody_chose_a_depth_for_until_its_head_fits() {
    let mut dialog = Dialog::open(counterbore());
    dialog.pick("M8", HoleFit::Normal);
    assert_eq!(dialog.depth(), 10.0, "the head fits");
    dialog.pick("M24", HoleFit::Normal);
    assert_eq!(dialog.depth(), 49.6);
    dialog.pick("M10", HoleFit::Normal);
    assert_eq!(dialog.depth(), 21.2);
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.depth(), 10.0);
}

#[test]
fn a_size_keeps_a_typed_depth() {
    let mut dialog = Dialog::open(counterbore());
    dialog.type_value(Number::HoleDepth, 9.0);
    dialog.pick("M10", HoleFit::Normal);
    assert_eq!(dialog.depth(), 9.0);

    let mut dialog = Dialog::open(counterbore());
    dialog.pick("M10", HoleFit::Normal);
    dialog.type_value(Number::HoleDepth, 9.0);
    dialog.pick("M12", HoleFit::Normal);
    assert_eq!(dialog.depth(), 9.0);

    let mut dialog = Dialog::open(counterbore());
    dialog.type_expression(Number::HoleDepth, "plate");
    dialog.pick("M10", HoleFit::Normal);
    assert_eq!(dialog.depth(), 10.0);
}

#[test]
fn a_size_keeps_the_depth_of_a_hole_opened_again() {
    let mut dialog = Dialog::open_saved(counterbore());
    dialog.pick("M10", HoleFit::Normal);
    assert_eq!(dialog.depth(), 10.0);
}

#[test]
fn typing_another_diameter_makes_the_hole_custom() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.pick("M5", HoleFit::Normal);
    dialog.type_value(Number::HoleDepth, 20.0);
    assert!(
        dialog.hole().size.is_some(),
        "the depth is no part of the size"
    );
    dialog.type_value(Number::Diameter, 5.6);
    assert_eq!(dialog.hole().size, None);
}

#[test]
fn an_expression_for_the_diameter_makes_the_hole_custom() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.pick("M5", HoleFit::Normal);
    dialog.type_expression(Number::Diameter, "bolt + 0.5");
    assert_eq!(dialog.hole().size, None);
}

#[test]
fn a_size_replaces_the_expressions_of_the_numbers_it_fills() {
    let mut dialog = Dialog::open(counterbore());
    for number in [
        Number::Diameter,
        Number::HoleDepth,
        Number::CounterboreDiameter,
    ] {
        dialog.type_expression(number, "bolt * 2");
    }
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.expressions(), [Input::Number(Number::HoleDepth)]);
}

#[test]
fn custom_keeps_every_number() {
    let before = sized(&counterbore(), "M5", HoleFit::Normal);
    let mut after = before.clone();
    after.pick_size(None);
    assert_eq!(
        after,
        Hole {
            size: None,
            ..before
        }
    );
}

#[test]
fn a_saved_size_keeps_the_numbers_it_was_saved_with() {
    let mut saved = serde_json::to_value(sized(&Hole::default(), "M5", HoleFit::Normal)).unwrap();
    saved["kind"]["Simple"]["diameter"] = 5.45.into();
    let hole: Hole = serde_json::from_value(saved).unwrap();
    assert_eq!(hole.diameter().to_bits(), 5.45_f64.to_bits());
    assert!(hole.size.is_some());
}

#[test]
fn a_custom_hole_is_saved_as_before_sizes() {
    let saved = serde_json::to_value(Hole::default()).unwrap();
    assert!(saved.get("size").is_none(), "{saved}");
}

#[test]
fn threading_a_hole_drills_the_tap_drill_of_its_screw() {
    let mut hole = sized(&Hole::default(), "M5", HoleFit::Normal);
    hole.set_threaded(true);
    assert_eq!(hole.diameter(), 4.2);
    assert_eq!(hole.size, Some(HoleSize::metric("M5", HoleFit::TapDrill)));
    assert_eq!(hole.thread.map(|t| t.to_string()), Some("M5 x 0.8".into()));
}

#[test]
fn a_hole_without_a_size_gets_no_thread() {
    let mut hole = Hole::default();
    hole.set_threaded(true);
    assert_eq!(hole, Hole::default());
}

#[test]
fn another_size_brings_its_own_thread() {
    let mut hole = sized(&Hole::default(), "M5", HoleFit::TapDrill);
    hole.set_threaded(true);
    let hole = sized(&hole, "M6", HoleFit::TapDrill);
    assert_eq!(hole.thread.map(|t| t.to_string()), Some("M6 x 1".into()));
}

#[test]
fn a_clearance_fit_takes_the_thread_away() {
    let mut hole = sized(&Hole::default(), "M5", HoleFit::TapDrill);
    hole.set_threaded(true);
    assert_eq!(sized(&hole, "M5", HoleFit::Close).thread, None);
}

#[test]
fn a_typed_diameter_keeps_the_thread() {
    let mut hole = sized(&Hole::default(), "M5", HoleFit::TapDrill);
    hole.set_threaded(true);
    hole.set_diameter(4.4);
    assert_eq!(hole.size, None);
    assert_eq!(hole.thread.map(|t| t.to_string()), Some("M5 x 0.8".into()));
}

#[test]
fn taking_the_thread_away_keeps_the_numbers() {
    let mut hole = sized(&Hole::default(), "M5", HoleFit::TapDrill);
    let plain = hole.clone();
    hole.set_threaded(true);
    hole.set_threaded(false);
    assert_eq!(hole, plain);
}

#[test]
fn every_thread_leaves_its_tap_drill_about_a_pitch_smaller_than_the_screw() {
    for row in ISO_METRIC {
        let thread = row.thread();
        let screw: f64 = row.designation[1..].parse().expect("M and a diameter");
        assert_eq!(thread.diameter, screw);
        let core = thread.diameter - thread.pitch;
        let drill = row.diameter(HoleFit::TapDrill);
        assert!((core - drill).abs() <= 0.05 + 1e-9, "{row:?}");
    }
}

/// Copied apart from the table of the app: the hole of CNC Kitchen and of ruthex, `None` for a
/// size only the other sells, and the length of the insert.
const INSERTS: [(&str, Option<f64>, Option<f64>, f64); 12] = [
    ("M2 x 3", Some(3.2), None, 3.0),
    ("M2 x 4", None, Some(3.2), 4.0),
    ("M2.5 x 4", Some(4.0), None, 4.0),
    // Two copies of the data sheet of ruthex differ, 3.9 and 4.0.
    ("M2.5 x 5.7", Some(3.9), Some(4.0), 5.7),
    ("M3 x 3", Some(4.0), None, 3.0),
    ("M3 x 4", None, Some(4.0), 4.0),
    ("M3 x 5 x 4", Some(4.4), Some(4.4), 4.0),
    ("M3 x 5.7", Some(4.0), Some(4.0), 5.7),
    ("M4 x 4", Some(5.7), Some(5.6), 4.0),
    ("M4 x 8.1", Some(5.7), Some(5.6), 8.1),
    ("M5 x 5.8", Some(6.5), Some(6.4), 5.8),
    ("M5 x 9.5", Some(6.5), Some(6.4), 9.5),
];

#[test]
fn every_insert_has_the_middle_hole_of_its_makers_and_1_mm_below_it() {
    assert_eq!(
        HoleStandard::HeatSetInsert.designations(),
        INSERTS.map(|row| row.0)
    );
    for (name, one, other, length) in INSERTS {
        let mut dialog = Dialog::open(Hole::default());
        dialog.pick_from(HoleStandard::HeatSetInsert, name);
        let (one, other) = (one.or(other).unwrap(), other.or(one).unwrap());
        let middle = f64::midpoint(one, other);
        assert!((dialog.hole().diameter() - middle).abs() < 1e-9, "{name}");
        assert!((dialog.depth() - (length + 1.0)).abs() < 1e-9, "{name}");
    }
}

#[test]
fn every_wood_screw_has_a_countersink_as_wide_as_its_head() {
    let heads = [
        ("3 mm", 3.4, 6.0),
        ("3.5 mm", 3.9, 7.0),
        ("4 mm", 4.4, 8.0),
        ("4.5 mm", 4.9, 9.0),
        ("5 mm", 5.5, 10.0),
        ("6 mm", 6.5, 12.0),
    ];
    assert_eq!(
        HoleStandard::WoodScrew.designations(),
        heads.map(|row| row.0)
    );
    for (name, diameter, sink_diameter) in heads {
        let mut dialog = Dialog::open(Hole::default());
        dialog.pick_from(HoleStandard::WoodScrew, name);
        assert_eq!(
            dialog.hole().kind,
            HoleKind::Countersink {
                diameter,
                sink_diameter,
                angle: Hole::SINK_ANGLE,
            },
            "{name}"
        );
    }
}

#[test]
fn an_insert_replaces_a_typed_depth_and_its_expression() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.type_value(Number::HoleDepth, 30.0);
    dialog.type_expression(Number::HoleDepth, "10 + 20");
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 5.7");
    assert!((dialog.depth() - 6.7).abs() < 1e-9);
    assert_eq!(dialog.expressions(), []);
}

#[test]
fn a_screw_after_an_insert_brings_the_first_depth_back() {
    let mut dialog = Dialog::open(Hole::default());
    let first = dialog.depth();
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 3");
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 5.7");
    dialog.pick("M5", HoleFit::Normal);
    assert_eq!(dialog.depth().to_bits(), first.to_bits());
}

#[test]
fn a_depth_typed_over_an_insert_stays_and_keeps_the_size() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 5.7");
    dialog.type_value(Number::HoleDepth, 9.0);
    assert!(dialog.hole().size.is_some());
    assert_eq!(dialog.tool().unchosen_depth(), None);
}

#[test]
fn an_insert_leaves_a_through_hole_through() {
    let mut hole = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..Hole::default()
    };
    hole.pick_size(Some(HoleSize::new(
        HoleStandard::HeatSetInsert,
        "M4 x 4",
        HoleFit::Normal,
    )));
    assert_eq!(hole.extent, ExtrudeExtent::ThroughAll);
}

#[test]
fn the_type_follows_the_first_wood_screw_and_the_first_insert_only() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.pick_from(HoleStandard::WoodScrew, "4 mm");
    let mut simple = dialog.hole().clone();
    simple.kind = HoleKind::Simple {
        diameter: simple.diameter(),
    };
    let edits = dialog.tool().edits(&ModelingOperation::Hole(simple));
    dialog.edit(edits);
    dialog.pick_from(HoleStandard::WoodScrew, "5 mm");
    assert_eq!(dialog.hole().kind, HoleKind::Simple { diameter: 5.5 });
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 4");
    dialog.pick_from(HoleStandard::WoodScrew, "4 mm");
    assert!(matches!(dialog.hole().kind, HoleKind::Countersink { .. }));
    dialog.pick_from(HoleStandard::HeatSetInsert, "M3 x 4");
    assert_eq!(dialog.hole().kind, HoleKind::Simple { diameter: 4.0 });
}

#[test]
fn an_insert_and_a_wood_screw_take_the_thread_away_and_give_none() {
    for (standard, name) in [
        (HoleStandard::HeatSetInsert, "M3 x 4"),
        (HoleStandard::WoodScrew, "4 mm"),
    ] {
        let mut hole = sized(&Hole::default(), "M5", HoleFit::Normal);
        hole.set_threaded(true);
        hole.pick_size(Some(HoleSize::new(standard, name, HoleFit::TapDrill)));
        assert_eq!(hole.thread, None);
        hole.set_threaded(true);
        assert_eq!(hole.thread, None, "{name} has no thread to cut");
        hole.pick_fit(HoleFit::Loose);
        assert_eq!(
            hole.size.map(|size| size.fit),
            Some(HoleFit::Normal),
            "{name} has no fit"
        );
    }
}

#[test]
fn a_recess_deeper_than_an_insert_deepens_its_hole_only_until_it_fits_again() {
    let mut dialog = Dialog::open(Hole::default());
    dialog.pick_from(HoleStandard::HeatSetInsert, "M5 x 5.8");
    let depth = dialog.tool().resting_depth();
    assert_eq!(depth, Some(6.8), "not the depth the hole started with");
}
