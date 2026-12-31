//! The view builds changes of a sketch only in its drawing tools and drags, which this checks. Every
//! other change of a part comes from a tool of `modeling_module::tool` (`docs/architecture.md`
//! section 3.3, The step tool).

#[path = "../../part-workspace/tests/common/mod.rs"]
mod named_changes;

use named_changes::{allowed, files, kinds_named};

/// The files that build changes of a sketch and why the view does so itself.
const SKETCH_CHANGES: [(&str, &str); 10] = [
    (
        "viewport/curve_drag.rs",
        "a drag of a curve, which tries constraints on a copy while the pointer moves",
    ),
    (
        "viewport/dimension_layout.rs",
        "where a dragged label lies and the axis its dimension reads there",
    ),
    (
        "viewport/inference.rs",
        "the automatic constraints of a point as the pointer snaps it",
    ),
    (
        "viewport/point_drag.rs",
        "a drag of a point, which tries constraints on a copy while the pointer moves",
    ),
    (
        "viewport/sketch_mode.rs",
        "the lines, arcs and points drawn click by click, and where a drag leaves points and circles",
    ),
    (
        "viewport/sketch_mode/ellipse.rs",
        "ellipses and their arcs drawn click by click",
    ),
    (
        "viewport/sketch_mode/sizes.rs",
        "the dimensions of the sizes typed while drawing",
    ),
    (
        "viewport/sketch_mode/spline.rs",
        "splines drawn click by click",
    ),
    (
        "viewport/sketch_mode/text.rs",
        "a text placed on a new line or a curve, before its dialog opens",
    ),
    (
        "viewport/sketch_mode/variants.rs",
        "circles, arcs, rectangles, slots and polygons drawn click by click, a slot's outline \
         and a polygon's shape through `modeling_module::operation`",
    ),
];

/// The files that name transactions of a part and why none of them builds one.
const READS: [(&str, &str); 1] = [(
    "viewport/state.rs",
    "finds what the last build took in place of a lost pick",
)];

#[test]
fn only_the_drawing_tools_and_drags_build_changes_of_a_sketch() {
    assert_eq!(
        files(|text| kinds_named(text, "SketchChange")),
        allowed(&SKETCH_CHANGES),
        "a change of a sketch that needs no pointer is built in `modeling_module`, where the \
         commands of an assistant find it too. A new drawing tool is added to `SKETCH_CHANGES`"
    );
}

#[test]
fn no_transaction_of_a_part_is_built_in_the_view() {
    for changes in ["ModelingTransaction", "ModelingChange"] {
        let named = files(|text| kinds_named(text, changes));
        let expected = if changes == "ModelingTransaction" {
            allowed(&READS)
        } else {
            allowed(&[])
        };
        assert_eq!(
            named, expected,
            "a change of a part is built by a tool of `modeling_module::tool`"
        );
    }
}
