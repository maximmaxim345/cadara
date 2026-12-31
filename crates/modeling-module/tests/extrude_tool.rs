//! The Extrude dialog driven through its tool, without a UI: seeding from a selection, inputs,
//! refusals, the preview and its status, Accept, Cancel and Undo inside the draft.

mod common;
use common::rect_sketch;
use modeling_module::expression::{AngleUnit, Expression, LengthUnit, Parameter, Units};
use modeling_module::inputs::NoProject;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, NextSide, Step, Turned};
use modeling_module::session_data::Draft;
use modeling_module::tool::extrude::{self, ExtentChoice, ExtentKind};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::{self, StepDialog, StepTool, Writes};
use modeling_module::ModelingModule;
use uuid::Uuid;

const SKETCH: Uuid = Uuid::from_u128(1);
const EXTRUDE: Uuid = Uuid::from_u128(2);
const DATUM: Uuid = Uuid::from_u128(3);

/// A part holding one sketch of a 40 x 25 mm rectangle, as a dialog's caller holds it.
struct Part {
    reg: project::ModuleRegistry,
    project: project::Project,
    data: project::DataId,
    dialog: StepDialog,
}

impl Part {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut part = Self {
            reg,
            project,
            data,
            dialog: StepDialog::default(),
        };
        part.commit_step(
            SKETCH,
            "Sketch 1",
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY),
                100,
                (0.0, 0.0),
                (40.0, 25.0),
            )),
        );
        part
    }

    fn commit_step(&mut self, id: Uuid, name: &str, operation: ModelingOperation) {
        let mut writes = Writes::new();
        writes.persistent(ModelingTransaction::Create(Create {
            id,
            before: None,
            name: name.into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
        self.apply(writes);
    }

    /// Runs one action of the tool and records what it writes as one change batch, returning
    /// the log entries it added.
    fn act(&mut self, action: impl FnOnce(&StepTool, &mut StepDialog) -> Writes) -> usize {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let writes = action(&StepTool::of(&data), &mut self.dialog);
        let before = self.project.log_len();
        let mut cb = project::ChangeBuilder::from(&data);
        tool::record(writes, &data, &mut cb);
        self.project
            .apply_changes_in(cb, self.data, &self.reg)
            .unwrap();
        self.project.log_len() - before
    }

    fn apply(&mut self, writes: Writes) -> usize {
        self.act(|_, _| writes)
    }

    fn read<R>(&self, read: impl FnOnce(&StepTool, &StepDialog) -> R) -> R {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        read(&StepTool::of(&data), &self.dialog)
    }

    fn steps(&self) -> Vec<Step> {
        self.read(|tool, _| tool.steps().to_vec())
    }

    fn draft(&self) -> Option<Draft> {
        self.read(|tool, _| tool.draft().cloned())
    }

    fn extrude(&self) -> Extrude {
        match self.draft().expect("a draft is open").item.operation {
            ModelingOperation::Extrude(e) => e,
            other => panic!("expected an extrude, got {other:?}"),
        }
    }

    /// Opens a new Extrude as the toolbar does with nothing selected.
    fn open_extrude(&mut self) {
        self.act(|tool, dialog| {
            *dialog = StepDialog::default();
            let mut extrude = Extrude::default();
            extrude::start(
                &mut extrude,
                tool.built_steps(),
                &NoProject,
                Rounding::Millimeters,
            );
            let mut operation = ModelingOperation::Extrude(extrude);
            let unsettled =
                tool.seed_only_region(&mut operation, &NoProject, |_, stored| stored.clone());
            assert_eq!(unsettled, None, "no projection cuts the region later");
            let part = tool.part_number(&operation, None, []);
            StepTool::open(StepTool::new_draft(
                EXTRUDE,
                "Extrude 1".into(),
                operation,
                None,
                part,
            ))
        });
    }

    /// Types `value` into `number` as its own undo step.
    fn set(&mut self, number: Number, value: f64) {
        self.act(|tool, dialog| {
            let operation = tool.with_number(number, value).unwrap();
            StepTool::edit(
                &mut dialog.batch,
                Some(tool::Batch::Number(number)),
                tool.edits(&operation),
                false,
            )
        });
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Extrude)) {
        let mut extrude = self.extrude();
        edit(&mut extrude);
        self.act(|tool, dialog| {
            StepTool::edit(
                &mut dialog.batch,
                None,
                tool.edits(&ModelingOperation::Extrude(extrude)),
                false,
            )
        });
    }

    /// What the part builds with the open draft previewed.
    fn preview_volume(&self) -> f64 {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let model = data.persistent.build_session(data.session_data);
        model.bodies.iter().map(|b| b.shape.volume()).sum()
    }
}

/// A named face of a unit cube built on its own.
fn cube_face() -> modeling_module::topo::name::TopoRef {
    nth_cube_face(0)
}

fn nth_cube_face(n: usize) -> modeling_module::topo::name::TopoRef {
    let mut cube = modeling_module::persistent_data::PersistentData::default();
    common::cube(&mut cube, 0.0, 500);
    let built = cube.build();
    let shape = &built.bodies[0].shape;
    let face = shape.faces().nth(n).expect("a cube has six faces");
    built
        .names
        .reference(&occara::shape::Shape::from_face(&face), shape)
        .expect("a face of the cube has a name")
}

fn depth(extrude: &Extrude) -> f64 {
    match extrude.extent {
        ExtrudeExtent::Blind { depth } => depth,
        ref other => panic!("expected a distance, got {other:?}"),
    }
}

#[test]
fn a_new_extrude_takes_the_only_region_of_the_newest_sketch_at_half_its_size() {
    let mut part = Part::new();
    part.open_extrude();

    let extrude = part.extrude();
    assert_eq!(extrude.sketch_id, SKETCH);
    assert!(matches!(&extrude.regions, RegionSelection::Regions(r) if r.len() == 1));
    assert_eq!(depth(&extrude), 20.0, "half of the 40 mm side, rounded");
    assert_eq!(part.draft().unwrap().item.part_number, Some(1));
}

#[test]
fn the_preview_builds_the_draft_and_the_part_keeps_nothing_of_it() {
    let mut part = Part::new();
    part.open_extrude();
    part.set(Number::Depth, 10.0);

    assert!((part.preview_volume() - 40.0 * 25.0 * 10.0).abs() < 1e-6);
    assert_eq!(part.steps().len(), 1, "the draft is not a step yet");
}

#[test]
fn a_datum_selected_with_profiles_ends_the_extrude_on_it() {
    let mut extrude = Extrude::default();
    extrude::end_on_selected_datum(&mut extrude, &[DATUM], false);
    assert_eq!(
        extrude.extent,
        ExtrudeExtent::default(),
        "a datum alone does not"
    );

    extrude::end_on_selected_datum(&mut extrude, &[DATUM], true);
    assert_eq!(extrude.extent, ExtrudeExtent::UpToDatum(DATUM));
}

#[test]
fn picked_faces_replace_the_regions_and_regions_replace_the_faces() {
    let mut part = Part::new();
    part.open_extrude();
    let regions = match part.extrude().regions {
        RegionSelection::Regions(r) => r,
        RegionSelection::All => panic!("the only region is picked"),
    };
    let face = cube_face();
    let mut extrude = part.extrude();
    extrude.faces_oriented = false;
    extrude::take_faces(&mut extrude, vec![face]);
    assert_eq!(extrude.regions, RegionSelection::Regions(vec![]));
    assert!(
        extrude.faces_oriented,
        "new faces read their normals out of the material"
    );
    extrude::take_regions(
        &mut extrude,
        SKETCH,
        RegionSelection::Regions(regions.clone()),
    );
    assert!(extrude.faces.is_empty());
    assert_eq!(extrude.regions, RegionSelection::Regions(regions));
}

#[test]
fn a_typed_value_the_depth_cannot_take_is_refused_with_its_reason() {
    let mut part = Part::new();
    part.open_extrude();

    part.read(|tool, _| {
        assert_eq!(
            tool.evaluate(Number::Depth, "0", &[]),
            Err("Enter a length other than 0, like 10 or 5 mm.".into())
        );
        assert_eq!(
            tool.evaluate(Number::Depth, "abc", &[]),
            Err("There is no parameter “abc”.".into())
        );
        assert_eq!(tool.evaluate(Number::Depth, "2 cm", &[]), Ok(20.0));
    });
}

#[test]
fn a_typed_length_past_1_km_is_refused_while_a_saved_one_stays_and_builds() {
    let mut part = Part::new();
    part.open_extrude();
    let refused = Err("Enter a length of at most 1 km.".into());
    part.read(|tool, _| {
        assert_eq!(tool.evaluate(Number::Depth, "1000 m", &[]), Ok(1e6));
        for text in ["1000001", "-1000001", "1e308"] {
            assert_eq!(tool.evaluate(Number::Depth, text, &[]), refused, "{text}");
        }
    });

    part.set(Number::Depth, 2e6);
    part.read(|tool, _| {
        assert_eq!(tool.evaluate(Number::Depth, "2000 m", &[]), Ok(2e6));
        assert_eq!(tool.evaluate(Number::Depth, "3000 m", &[]), refused);
    });
    let volume = 40.0 * 25.0 * 2e6;
    assert!((part.preview_volume() - volume).abs() < 1e-6 * volume);
}

#[test]
fn a_plain_number_reads_in_the_parts_length_unit() {
    let mut part = Part::new();
    let mut writes = Writes::new();
    writes.persistent(ModelingTransaction::SetUnits(Units {
        length: LengthUnit::Centimeter,
        angle: AngleUnit::Degree,
    }));
    part.apply(writes);
    part.open_extrude();
    assert_eq!(
        part.read(|tool, _| tool.evaluate(Number::Depth, "2", &[])),
        Ok(20.0)
    );
}

#[test]
fn a_negative_depth_keeps_adding_while_there_is_no_body_to_cut() {
    let mut part = Part::new();
    part.open_extrude();
    let operation = part
        .read(|tool, _| tool.with_number(Number::Depth, -5.0))
        .unwrap();
    let ModelingOperation::Extrude(extrude) = operation else {
        panic!("the draft is an extrude");
    };
    assert_eq!(depth(&extrude), -5.0);
    assert_eq!(extrude.mode(), ExtrudeMode::Add);
}

#[test]
fn the_first_profiles_size_the_depth() {
    let part = Part::new();
    let ModelingOperation::Sketch(sketch) = part.steps()[0].operation.clone() else {
        panic!("the first step is the sketch");
    };
    let mut extrude = Extrude {
        extent: ExtrudeExtent::Blind { depth: 7.0 },
        ..Extrude::default()
    };
    extrude::size_to_profiles(
        &mut extrude,
        Some(&sketch),
        &NoProject,
        Rounding::Millimeters,
    );
    assert_eq!(depth(&extrude), 20.0, "half the sketch");
    extrude::take_faces(&mut extrude, vec![cube_face()]);
    extrude::size_to_profiles(
        &mut extrude,
        Some(&sketch),
        &NoProject,
        Rounding::Millimeters,
    );
    assert_eq!(depth(&extrude), 0.5, "half the face");
}

#[test]
fn a_picked_face_ends_the_extrude() {
    let mut part = Part::new();
    part.open_extrude();
    let face = cube_face();
    part.edit(|e| extrude::end_on_face(e, face.clone()));
    assert_eq!(
        part.extrude().extent,
        ExtrudeExtent::UpToFace(Box::new(face))
    );
    assert_eq!(part.read(|tool, dialog| tool.refusal(dialog)), None);
}

#[test]
fn a_profile_face_picked_as_the_end_face_leaves_the_profiles_while_others_stay() {
    let (profile, end) = (cube_face(), nth_cube_face(1));
    let mut extrude = Extrude::default();
    extrude::take_faces(&mut extrude, vec![profile.clone(), end.clone()]);
    extrude::end_on_face(&mut extrude, end.clone());
    assert_eq!(extrude.faces, std::slice::from_ref(&profile));
    assert_eq!(extrude.extent, ExtrudeExtent::UpToFace(Box::new(end)));

    extrude::end_on_face(&mut extrude, profile.clone());
    assert_eq!(extrude.faces, [profile], "the only profile stays");
}

#[test]
fn to_face_refuses_accept_until_its_end_face_is_picked() {
    let mut part = Part::new();
    part.open_extrude();

    let choice = part.read(|tool, _| tool.extent(ExtentKind::UpToFace, &NoProject));
    assert_eq!(choice, Some(ExtentChoice::AwaitsEndFace(true)));
    part.dialog.end_face_pending = true;
    assert_eq!(
        part.read(|tool, dialog| tool.refusal(dialog)).as_deref(),
        Some("Pick the face or plane to extrude up to.")
    );

    part.edit(|e| extrude::end_on_datum(e, DATUM));
    assert_eq!(part.read(|tool, dialog| tool.refusal(dialog)), None);
    assert_eq!(part.extrude().extent, ExtrudeExtent::UpToDatum(DATUM));
}

#[test]
fn an_extrude_without_profiles_is_refused() {
    let mut part = Part::new();
    part.open_extrude();
    part.edit(|e| e.regions = RegionSelection::Regions(vec![]));

    assert_eq!(
        part.read(|tool, dialog| tool.refusal(dialog)).as_deref(),
        Some("Pick the regions or faces to extrude.")
    );
}

#[test]
fn the_status_names_what_the_build_said_of_the_draft_unless_it_awaits_its_end_face() {
    let mut part = Part::new();
    part.commit_step(
        Uuid::from_u128(9),
        "Extrude 0",
        ModelingOperation::Extrude(Extrude {
            sketch_id: SKETCH,
            extent: ExtrudeExtent::Blind { depth: 30.0 },
            ..Extrude::default()
        }),
    );
    part.open_extrude();
    part.edit(|e| e.regions = RegionSelection::All);
    part.set(Number::Depth, 10.0);

    let view = part.project.create_view(&part.reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part.data).unwrap();
    let model = data.persistent.build_session(data.session_data);
    let tool = StepTool::of(&data);
    let step = tool.draft().unwrap().item.clone();
    let status = tool.status(
        &step,
        &part.dialog,
        &model.errors,
        &model.warnings,
        &model.notes,
    );
    assert_eq!(
        status
            .warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect::<Vec<_>>(),
        ["This adds nothing. Pick Subtract to cut it."]
    );

    let waiting = StepDialog {
        end_face_pending: true,
        ..StepDialog::default()
    };
    let status = tool.status(
        &step,
        &waiting,
        &model.errors,
        &model.warnings,
        &model.notes,
    );
    assert!(
        status.warnings.is_empty(),
        "a build of the extent before says nothing"
    );
}

#[test]
fn accept_writes_the_step_as_one_undo_step_and_closes_the_dialog() {
    let mut part = Part::new();
    part.open_extrude();
    part.set(Number::Depth, 10.0);
    part.set(Number::Depth, 12.0);

    let entries = part.act(|tool, _| tool.accept());

    assert_eq!(entries, 1, "one log entry");
    assert!(part.draft().is_none());
    let steps = part.steps();
    let ModelingOperation::Extrude(extrude) = &steps[1].operation else {
        panic!("the extrude is the second step");
    };
    assert_eq!(depth(extrude), 12.0);
    part.project.undo_in(part.data);
    assert_eq!(part.steps().len(), 1, "undo takes the whole step back");
}

#[test]
fn cancel_closes_the_dialog_and_writes_nothing_to_the_log() {
    let mut part = Part::new();
    part.open_extrude();
    part.set(Number::Depth, 10.0);
    let entries = part.project.log_len();

    part.act(|tool, _| tool.cancel());

    assert!(part.draft().is_none());
    assert_eq!(part.project.log_len(), entries);
    assert_eq!(part.steps().len(), 1);
}

#[test]
fn undo_inside_the_draft_steps_back_one_batch_and_redo_steps_forward() {
    let mut part = Part::new();
    part.open_extrude();
    part.edit(|e| e.pick_mode(ExtrudeMode::NewBody));
    part.set(Number::Depth, 7.0);
    part.set(Number::Depth, 9.0);

    part.act(|_, dialog| StepTool::undo(dialog, false));
    assert_eq!(
        depth(&part.extrude()),
        20.0,
        "typing into one number is one step"
    );
    assert_eq!(
        part.dialog.batch.current(),
        None,
        "typing after Undo starts a step of its own"
    );
    assert_eq!(part.extrude().picked_mode, Some(ExtrudeMode::NewBody));
    part.act(|_, dialog| StepTool::undo(dialog, false));
    assert_eq!(part.extrude().picked_mode, None);
    part.act(|_, dialog| StepTool::undo(dialog, true));
    assert_eq!(part.extrude().picked_mode, Some(ExtrudeMode::NewBody));
    assert_eq!(depth(&part.extrude()), 20.0);
    assert_eq!(part.steps().len(), 1, "undo inside a draft leaves the part");
}

#[test]
fn flip_runs_the_depth_the_other_way_and_keeps_adding_without_a_body() {
    let mut part = Part::new();
    part.open_extrude();

    let (flipped, negated) = part.read(|tool, _| tool.flipped(None)).unwrap();

    assert_eq!(depth(&flipped), -20.0);
    assert_eq!(flipped.mode(), ExtrudeMode::Add, "nothing to cut yet");
    assert_eq!(negated, None, "the depth reads no expression");
}

#[test]
fn flip_turns_to_next_around_and_pressing_to_next_again_keeps_it() {
    let mut part = Part::new();
    part.open_extrude();
    part.edit(|extrude| extrude.set_extent(ExtrudeExtent::UpToNext));

    let (flipped, negated) = part.read(|tool, _| tool.flipped(None)).unwrap();

    assert_eq!(flipped.extent, ExtrudeExtent::UpToNextBackward);
    assert_eq!(flipped.mode(), ExtrudeMode::Add);
    assert_eq!(negated, None);
    assert_eq!(ExtentKind::of(&flipped.extent), Some(ExtentKind::UpToNext));
    part.edit(|extrude| *extrude = flipped.clone());
    let pressed = part.read(|tool, _| tool.extent(ExtentKind::UpToNext, &NoProject));
    assert_eq!(pressed, Some(ExtentChoice::Set(flipped)));
    let (back, _) = part.read(|tool, _| tool.flipped(None)).unwrap();
    assert_eq!(back.extent, ExtrudeExtent::UpToNext);
}

/// The side the drafted Extrude landed on.
const fn landed(backward: bool, turned: Option<Turned>) -> Option<NextSide> {
    Some(NextSide {
        step: EXTRUDE,
        backward,
        turned,
    })
}

#[test]
fn flip_shows_the_side_a_to_next_landed_on_and_accept_stores_it() {
    let mut part = Part::new();
    part.open_extrude();
    part.edit(|extrude| extrude.set_extent(ExtrudeExtent::UpToNext));
    let behind = landed(true, Some(Turned::NoBody));

    assert_eq!(
        part.read(|tool, _| tool.flip_pressed(&[], behind)),
        Some(true)
    );
    let (flipped, _) = part.read(|tool, _| tool.flipped(behind)).unwrap();
    assert_eq!(
        flipped.extent,
        ExtrudeExtent::UpToNext,
        "Flip looks along the normal, where the extent already looks"
    );
    assert_eq!(
        part.read(|tool, dialog| tool.flip_note(dialog, behind)),
        None,
        "nobody pressed Flip yet"
    );
    part.dialog.flipped = Some(flipped);
    assert_eq!(
        part.read(|tool, dialog| tool.flip_note(dialog, behind)),
        Some("The profile meets no body the other way, so Flip changes nothing.")
    );
    let partly = landed(true, Some(Turned::PartMisses));
    assert_eq!(
        part.read(|tool, dialog| tool.flip_note(dialog, partly)),
        Some("Part of the profile misses the body the other way, so Flip changes nothing.")
    );
    let ahead = landed(false, None);
    assert_eq!(
        part.read(|tool, dialog| tool.flip_note(dialog, ahead)),
        None,
        "Flip turned it"
    );

    part.act(|tool, _| tool.accept_landed(behind));
    let ModelingOperation::Extrude(accepted) = &part.steps()[1].operation else {
        panic!("the extrude is accepted");
    };
    assert_eq!(accepted.extent, ExtrudeExtent::UpToNextBackward);
}

#[test]
fn accept_of_a_to_next_saved_without_its_side_stores_it_in_one_undo_step() {
    let mut part = Part::new();
    part.commit_step(
        EXTRUDE,
        "Extrude 1",
        ModelingOperation::Extrude(Extrude {
            sketch_id: SKETCH,
            extent: ExtrudeExtent::UpToNext,
            ..Extrude::default()
        }),
    );
    let extent = |part: &Part| match &part.steps()[1].operation {
        ModelingOperation::Extrude(extrude) => extrude.extent.clone(),
        other => panic!("expected an extrude, got {other:?}"),
    };
    let edit = |part: &mut Part, landed| {
        part.act(|tool, _| StepTool::open(StepTool::edit_draft(tool.steps()[1].clone())));
        part.act(|tool, _| tool.accept_landed(landed));
    };

    edit(&mut part, landed(false, None));
    assert_eq!(extent(&part), ExtrudeExtent::UpToNext);
    edit(&mut part, None);
    assert_eq!(extent(&part), ExtrudeExtent::UpToNext, "nothing was built");
    edit(&mut part, landed(true, Some(Turned::NoBody)));
    assert_eq!(extent(&part), ExtrudeExtent::UpToNextBackward);
    edit(&mut part, landed(false, Some(Turned::NoBody)));
    assert_eq!(extent(&part), ExtrudeExtent::UpToNext);
}

#[test]
fn turning_an_extrude_around_turns_the_formula_of_its_depth_in_the_same_undo_step() {
    let mut part = Part::new();
    part.open_extrude();
    let input = Input::Number(Number::Depth);
    let mut writes = Writes::new();
    writes.persistent(ModelingTransaction::SetParameter(Parameter {
        id: Uuid::from_u128(10),
        ..Parameter::new("gap", "10 mm")
    }));
    part.apply(writes);
    let typed = Expression::new("gap", Units::default());
    part.act(|tool, _| tool.set_expression(EXTRUDE, input, Some(typed.clone()), &[]));
    let undo_steps = part.draft().unwrap().history.len();
    let before = depth(&part.extrude());

    part.act(|tool, _| tool.turned());
    assert_eq!(depth(&part.extrude()), -before);
    let draft = part.draft().unwrap();
    assert_eq!(draft.item.expressions, [(input, typed.negated())]);
    assert_eq!(draft.history.len(), undo_steps);
}

#[test]
fn flip_shows_the_way_a_depth_read_from_a_parameter_runs() {
    let mut part = Part::new();
    let set_gap = |part: &mut Part, value: &str| {
        let mut writes = Writes::new();
        writes.persistent(ModelingTransaction::SetParameter(Parameter {
            id: Uuid::from_u128(10),
            ..Parameter::new("gap", value)
        }));
        part.apply(writes);
    };
    let read_depth = |part: &mut Part, expression: Expression| {
        part.act(|tool, dialog| {
            let input = Input::Number(Number::Depth);
            tool.type_expression(&mut dialog.batch, None, input, Some(expression))
        });
    };
    let flip = |part: &mut Part| {
        let (flipped, negated) = part.read(|tool, _| tool.flipped(None)).unwrap();
        part.edit(|extrude| *extrude = flipped);
        read_depth(part, negated.expect("the depth reads the parameter"));
    };
    let choose = |part: &mut Part, kind: ExtentKind| {
        let Some(ExtentChoice::Set(chosen)) = part.read(|tool, _| tool.extent(kind, &NoProject))
        else {
            panic!("{kind:?} needs no pick");
        };
        part.edit(|extrude| *extrude = chosen);
    };
    let pressed = |part: &Part| part.read(|tool, _| tool.flip_pressed(&[], None));
    set_gap(&mut part, "4");
    part.open_extrude();
    read_depth(&mut part, Expression::new("gap", Units::default()));
    assert_eq!(pressed(&part), Some(false));

    flip(&mut part);
    assert_eq!(pressed(&part), Some(true));
    choose(&mut part, ExtentKind::UpToNext);
    assert_eq!(pressed(&part), Some(false));
    choose(&mut part, ExtentKind::Blind);
    assert_eq!(pressed(&part), Some(true), "the depth still reads -gap");
    flip(&mut part);
    assert_eq!(pressed(&part), Some(false));

    set_gap(&mut part, "-4");
    assert_eq!(pressed(&part), Some(true));
    choose(&mut part, ExtentKind::ThroughAll);
    assert_eq!(pressed(&part), None);
}

#[test]
fn a_face_extrude_does_not_depend_on_the_sketch_it_started_with() {
    use modeling_module::persistent_data::{Delete, PersistentData};
    use module::DataSection;

    let mut part = Part::new();
    part.open_extrude();
    let mut extrude = part.extrude();
    assert_eq!(extrude.sketch_id, SKETCH);
    extrude::take_faces(&mut extrude, vec![cube_face()]);
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 500);
    common::add(&mut pd, SKETCH.as_u128(), part.steps()[0].operation.clone());
    common::add(
        &mut pd,
        EXTRUDE.as_u128(),
        ModelingOperation::Extrude(extrude),
    );
    assert!(pd.build().errors.is_empty());
    assert!(pd.dependents(&[SKETCH]).is_empty());
    assert_eq!(pd.order_blocker(2..3, 4), None);
    let block = Uuid::from_u128(501);
    assert_eq!(pd.dependents(&[block]), [EXTRUDE]);
    assert_eq!(pd.order_blocker(1..2, 4), Some((3, 1)));

    pd.apply(ModelingTransaction::Suppress {
        step_id: SKETCH,
        suppressed: true,
    });
    pd.apply(ModelingTransaction::Delete(Delete {
        id: block,
        name: String::new(),
    }));
    let built = pd.build();
    let [error] = built.errors.as_slice() else {
        panic!("expected the missing face, got {:?}", built.errors);
    };
    assert_eq!(error.step, EXTRUDE);
    assert!(error.to_string().contains("face"), "{error}");
}
