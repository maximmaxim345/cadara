use modeling_module::inputs::HeldFiles;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_workspace::viewport::dimension_layout::{layout, Placed};
use modeling_workspace::viewport::layout_memo::{Inputs, LayoutMemo};
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// `count` lines of length 10 above each other, each with its length dimensioned.
fn lines(count: u32) -> Sketch {
    let mut sketch = Sketch::default();
    for n in 0..count {
        let k = u128::from(n) * 10;
        for (end, x) in [(1, 0.0), (2, 10.0)] {
            let pos = Point2D::new(x, 0.7 * f64::from(n));
            sketch
                .points
                .push((id(k + end), SketchPoint { pos, fixed: false }));
        }
        sketch.entities.push((
            id(k + 3),
            SketchEntity::Line {
                start: id(k + 1),
                end: id(k + 2),
            },
        ));
        sketch.constraints.push((
            id(k + 4),
            SketchConstraint::Distance {
                a: id(k + 1),
                b: id(k + 2),
                value: 10.0,
                axis: DistanceAxis::Aligned,
            },
        ));
    }
    sketch.entities.push((
        id(900),
        SketchEntity::Circle {
            center: id(1),
            radius: 2.0,
        },
    ));
    sketch.constraints.push((
        id(901),
        SketchConstraint::Radius {
            entity: id(900),
            value: 2.0,
        },
    ));
    sketch
}

fn fresh(inputs: Inputs<'_>) -> Vec<Placed> {
    layout(
        inputs.sketch,
        inputs.preview,
        inputs.radii,
        inputs.world_per_px,
        inputs.widths,
        inputs.pill_height_px,
        inputs.dragged,
        inputs.covered,
        inputs.spots,
        inputs.files,
    )
}

#[test]
fn a_layout_follows_every_input() {
    let (sketch, longer) = (lines(3), lines(4));
    let base = Inputs {
        sketch: &sketch,
        preview: &[],
        radii: &[],
        world_per_px: 0.05,
        widths: &[],
        pill_height_px: 28.0,
        dragged: None,
        covered: &[],
        spots: &[],
        files: &HeldFiles::default(),
    };
    let far = Point2D::new(40.0, 40.0);
    let middle = (Point2D::new(3.0, -2.0), Point2D::new(7.0, 4.0));
    let kept = (0..100)
        .map(|spot| [(id(24), spot)])
        .find(|spots| fresh(Inputs { spots, ..base }) != fresh(base));
    let kept = kept.expect("the value has a second free spot");
    let changed = [
        Inputs {
            sketch: &longer,
            ..base
        },
        Inputs {
            preview: &[(id(2), Point2D::new(12.0, 3.0))],
            ..base
        },
        Inputs {
            radii: &[(id(900), 3.0)],
            ..base
        },
        Inputs {
            world_per_px: 0.08,
            ..base
        },
        Inputs {
            widths: &[(id(4), 200.0)],
            ..base
        },
        Inputs {
            pill_height_px: 44.0,
            ..base
        },
        Inputs {
            dragged: Some((id(4), far)),
            ..base
        },
        Inputs {
            covered: &[middle],
            ..base
        },
        Inputs {
            spots: &kept,
            ..base
        },
    ];
    for (n, inputs) in changed.into_iter().enumerate() {
        let memo = LayoutMemo::default();
        assert_eq!(memo.layout(base), fresh(base));
        assert_ne!(fresh(inputs), fresh(base), "input {n} changes nothing here");
        assert_eq!(memo.layout(inputs), fresh(inputs), "input {n}");
        assert_eq!(memo.layout(base), fresh(base), "back from input {n}");
    }
}

#[test]
fn a_layout_stays_right_among_more_sizes_than_are_kept() {
    let sketch = lines(3);
    let memo = LayoutMemo::default();
    let shared = memo.clone();
    for round in 0..3 {
        for n in 1..8 {
            let inputs = Inputs {
                sketch: &sketch,
                preview: &[],
                radii: &[],
                world_per_px: 0.02 * f64::from(n),
                widths: &[],
                pill_height_px: 28.0,
                dragged: None,
                covered: &[],
                spots: &[],
                files: &HeldFiles::default(),
            };
            assert_eq!(
                memo.layout(inputs),
                fresh(inputs),
                "size {n} in round {round}"
            );
            assert_eq!(
                shared.layout(inputs),
                fresh(inputs),
                "the clone at size {n}"
            );
        }
    }
}
