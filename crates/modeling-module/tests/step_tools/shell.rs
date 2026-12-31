use super::common::dialog::Dialog;
use super::common::fillets::cube;
use super::{face_at, started};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::ModelingOperation;
use modeling_module::tool::inputs::StepInput;
use modeling_module::tool::kind::Only;
use modeling_module::tool::shell;

#[test]
fn it_asks_for_faces_to_open_and_builds_with_them() {
    let part = cube();
    let mut dialog = Dialog::open(&part, ModelingOperation::Shell(Shell::default()));
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the faces to leave open.")
    );
    let top = face_at(&part, [5.0, 5.0, 10.0]);
    dialog.edit(|operation| {
        StepInput::Shell(Only).take(operation, vec![top.clone()]);
        assert_eq!(StepInput::Shell(Only).held(operation), [top]);
    });
    dialog.accept();
}

#[test]
fn a_new_one_starts_with_a_wall_inside_the_body() {
    let new = |accepted, side| {
        started(accepted, side, |from| {
            let mut new = Shell::default();
            shell::start(&mut new, from);
            new.thickness
        })
    };
    let accepted = Shell {
        thickness: 3.0,
        ..Shell::default()
    };
    assert_eq!(
        new(Some(ModelingOperation::Shell(accepted)), Some(40.0)),
        3.0
    );
    assert_eq!(new(None, Some(40.0)), -2.0);
    let mut picked = Shell::default();
    shell::wall_inside(&mut picked, 1.5);
    assert_eq!(picked.thickness, -1.5);
}
