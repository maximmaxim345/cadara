//! The sketch overlay keeps its buffers in a `SketchMemo` and builds them again only when the
//! sketches, the view state or the bounds of the view change.

use std::cell::Cell;
use std::sync::Arc;

use modeling_workspace::viewport::sketch_memo::SketchMemo;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::sketch_overlay::SketchDrawData;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

thread_local! {
    static BUILDS: Cell<usize> = const { Cell::new(0) };
}

/// Every input as text, so the value changes with each of them.
fn describe(
    (): (),
    sketch: &SketchDrawData,
    state: &ModelingViewportState,
    bounds: iced::Rectangle,
) -> String {
    BUILDS.set(BUILDS.get() + 1);
    format!("{sketch:?} {state:?} {bounds:?}")
}

fn bounds() -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 600.0))
}

/// The value `memo` keeps for these inputs.
fn value(
    memo: &mut SketchMemo<String>,
    sketch: &Arc<SketchDrawData>,
    state: &ModelingViewportState,
    bounds: iced::Rectangle,
) -> String {
    memo.update((), sketch, state, bounds, describe);
    memo.value().clone()
}

#[test]
fn a_change_of_any_input_builds_again() {
    let mut memo = SketchMemo::default();
    let mut sketch = Arc::new(SketchDrawData::default());
    let mut state = ModelingViewportState::default();
    let mut bounds = bounds();
    let mut last = value(&mut memo, &sketch, &state, bounds);

    Arc::make_mut(&mut sketch)
        .idle_lone
        .push((Uuid::new_v4(), Uuid::new_v4()));
    let changed = value(&mut memo, &sketch, &state, bounds);
    assert_ne!(changed, last, "a changed sketch kept the old value");
    last = changed;

    state.tools.sketch_hover = Some(SketchPick::Entity(Uuid::new_v4()));
    let changed = value(&mut memo, &sketch, &state, bounds);
    assert_ne!(changed, last, "a changed view state kept the old value");
    last = changed;

    // Pill heights read the touch density, outside the view and the tools.
    state.inbox.touch_density = true;
    let changed = value(&mut memo, &sketch, &state, bounds);
    assert_ne!(changed, last, "a changed inbox kept the old value");
    last = changed;

    bounds.height = 500.0;
    let changed = value(&mut memo, &sketch, &state, bounds);
    assert_ne!(changed, last, "changed bounds kept the old value");
    last = changed;

    // Dimension text is placed against the corner of the view.
    bounds.x = 40.0;
    bounds.y = 30.0;
    let changed = value(&mut memo, &sketch, &state, bounds);
    assert_ne!(changed, last, "moved bounds kept the old value");
}

#[test]
fn inputs_changed_back_build_their_value_again() {
    let mut memo = SketchMemo::default();
    let sketch = Arc::new(SketchDrawData::default());
    let mut state = ModelingViewportState::default();
    let first = value(&mut memo, &sketch, &state, bounds());

    state.tools.sketch_hover = Some(SketchPick::Entity(Uuid::new_v4()));
    let hovered = value(&mut memo, &sketch, &state, bounds());
    state.tools.sketch_hover = None;
    let back = value(&mut memo, &sketch, &state, bounds());

    assert_ne!(hovered, first);
    assert_eq!(
        back, first,
        "the value of the inputs before stayed after they came back"
    );
}

#[test]
fn equal_inputs_keep_the_value() {
    let mut memo = SketchMemo::default();
    let sketch = Arc::new(SketchDrawData::default());
    let state = ModelingViewportState::default();
    let first = value(&mut memo, &sketch, &state, bounds());
    let builds = BUILDS.get();

    let shared = value(&mut memo, &sketch, &state, bounds());
    // An equal sketch in another allocation, and a state copied on a write of an equal value.
    let copied = Arc::new((*sketch).clone());
    let mut written = state.clone();
    written.tools.sketch_hover = None;
    let equal = value(&mut memo, &copied, &written, bounds());

    assert_eq!(shared, first);
    assert_eq!(equal, first);
    assert_eq!(BUILDS.get(), builds, "equal inputs built the value again");
}

#[test]
fn clear_drops_the_value_and_its_inputs() {
    let mut memo = SketchMemo::default();
    let sketch = Arc::new(SketchDrawData::default());
    let state = ModelingViewportState::default();
    let first = value(&mut memo, &sketch, &state, bounds());
    memo.clear();
    assert_eq!(memo.value(), "");
    let builds = BUILDS.get();
    assert_eq!(value(&mut memo, &sketch, &state, bounds()), first);
    assert_eq!(BUILDS.get(), builds + 1, "cleared inputs kept the value");
}
