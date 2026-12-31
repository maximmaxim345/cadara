//! What side views show and where they lie (`docs/specs/drawings.md`).

mod common;

use common::{data_id, finite, front, sheet, side};
use drawing_module::{
    Cut, Direction, Drawing, DrawingTransaction, Finite, Paper, ProjectionAngle, Scale, Seen,
    Sheet, Side, ViewChange,
};
use module::DataSection;
use uuid::Uuid;

const SHEET: Uuid = Uuid::from_u128(1);

/// A front view 10 with the side views 11 to 14, and the right side 15 of the view above it.
fn drawing() -> Drawing {
    let mut drawing = Drawing::default();
    drawing.apply(DrawingTransaction::AddSheet(sheet(1)));
    let views = [
        front(10, data_id(7)),
        side(11, 10, Side::Left),
        side(12, 10, Side::Right),
        side(13, 10, Side::Above),
        side(14, 10, Side::Below),
        side(15, 13, Side::Right),
    ];
    for view in views {
        drawing.apply(DrawingTransaction::AddView { sheet: SHEET, view });
    }
    drawing
}

fn direction(drawing: &Drawing, view: u128) -> Option<Direction> {
    let (source, seen) = drawing.seen(Uuid::from_u128(view)).expect("it is there");
    assert_eq!(source, data_id(7));
    seen.direction()
}

#[test]
fn a_side_view_shows_what_someone_on_that_side_sees() {
    let mut drawing = drawing();
    let around = [11, 12, 13, 14].map(|view| direction(&drawing, view));
    let named = [
        Direction::Left,
        Direction::Right,
        Direction::Top,
        Direction::Bottom,
    ];
    assert_eq!(around, named.map(Some));
    // Another view turns its sides along.
    drawing.apply(DrawingTransaction::EditView {
        id: Uuid::from_u128(10),
        change: ViewChange::SetDirection(Direction::Back),
    });
    assert_eq!(direction(&drawing, 12), Some(Direction::Left));
}

#[test]
fn the_side_of_a_side_view_stays_in_line_with_it() {
    let (_, seen) = drawing().seen(Uuid::from_u128(15)).unwrap();
    // The right side of the view from the top has the back of the model up.
    let turned = Seen::Along {
        right: [0, 0, -1],
        up: [0, 1, 0],
    };
    assert_eq!(seen, turned);
    assert_eq!(seen.direction(), None);
}

#[test]
fn every_side_shows_the_face_that_lies_there_unmirrored() {
    use Direction::{Back, Bottom, Front, Left, Right, Top};
    // From the view on the left, the axes of the model that point right and up on the sheet in the
    // view from its left, from its right, from above and from below.
    let table = [
        (Front, ["-Y +Z", "+Y +Z", "+X +Y", "+X -Y"]),
        (Back, ["+Y +Z", "-Y +Z", "-X -Y", "-X +Y"]),
        (Top, ["+Z +Y", "-Z +Y", "+X -Z", "+X +Z"]),
        (Bottom, ["-Z -Y", "+Z -Y", "+X +Z", "+X -Z"]),
        (Left, ["-X +Z", "+X +Z", "-Y +X", "-Y -X"]),
        (Right, ["+X +Z", "-X +Z", "+Y -X", "+Y +X"]),
    ];
    let axis = |name: &str| {
        let way = if name.starts_with('-') { -1 } else { 1 };
        ["X", "Y", "Z"].map(|axis| if name.ends_with(axis) { way } else { 0 })
    };
    for (direction, sides) in table {
        for (side, axes) in Side::ALL.into_iter().zip(sides) {
            let (right, up) = axes.split_once(' ').expect("two axes");
            let wanted = Seen::Along {
                right: axis(right),
                up: axis(up),
            };
            let seen = Seen::from(direction).side(side);
            assert_eq!(seen, Some(wanted), "{side:?} of {direction:?}");
        }
    }
}

#[test]
fn four_sides_around_lead_back_to_the_first_view() {
    for start in [Direction::Front, Direction::Top, Direction::Left] {
        let start = Seen::from(start);
        for side in Side::ALL {
            let around = (0..4).try_fold(start, |seen, _| seen.side(side));
            assert_eq!(around, Some(start));
        }
    }
    assert!((Side::ALL.iter()).all(|&side| Seen::Iso.side(side).is_none()));
}

#[test]
fn the_angle_puts_the_sides_across_and_changes_nothing_they_show() {
    let mut drawing = drawing();
    let size = |view: &drawing_module::View| {
        if view.id.as_u128() == 10 {
            [80.0, 40.0]
        } else {
            [30.0, 20.0]
        }
    };
    let places = |drawing: &Drawing| -> Vec<[f64; 2]> {
        (drawing.places(SHEET, size).into_iter())
            .map(|(_, at)| at)
            .collect()
    };
    let shown = |drawing: &Drawing| [10, 11, 12, 13, 14, 15].map(|v| direction(drawing, v));

    drawing.apply(DrawingTransaction::SetAngle(ProjectionAngle::Third));
    let (third, before) = (places(&drawing), shown(&drawing));
    let [x, y] = third[0];
    // Half of both views and the gap between them.
    let (beside, above) = (40.0 + 15.0 + 20.0, 20.0 + 10.0 + 20.0);
    assert_eq!(third[1..3], [[x - beside, y], [x + beside, y]]);
    assert_eq!(third[3..5], [[x, y + above], [x, y - above]]);
    assert_eq!(third[5], [x + 15.0 + 15.0 + 20.0, y + above]);

    drawing.apply(DrawingTransaction::SetAngle(ProjectionAngle::First));
    let first = places(&drawing);
    assert_eq!(first[1..3], [third[2], third[1]]);
    assert_eq!(first[3..5], [third[4], third[3]]);
    assert_eq!(shown(&drawing), before);
}

#[test]
fn sides_follow_the_view_they_belong_to() {
    let mut drawing = drawing();
    let places = |drawing: &Drawing| drawing.places(SHEET, |_| [30.0, 20.0]);
    let before = places(&drawing);
    let [x, y] = before[0].1;
    drawing.apply(DrawingTransaction::EditView {
        id: Uuid::from_u128(10),
        change: ViewChange::SetPlace([finite(x + 7.0), finite(y - 3.0)]),
    });
    for ((id, at), (_, moved)) in before.into_iter().zip(places(&drawing)) {
        assert_eq!(moved, [at[0] + 7.0, at[1] - 3.0], "{id}");
    }
}

/// Where the views of [`drawing`] lie on the sheet of 210 x 297 mm with the Front view at `front`,
/// `wide` by `high`, and each other view 30 x 20 mm.
fn laid_out(front: [f64; 2], [wide, high]: [f64; 2], angle: ProjectionAngle) -> Vec<[f64; 2]> {
    let mut drawing = drawing();
    drawing.apply(DrawingTransaction::SetAngle(angle));
    drawing.apply(DrawingTransaction::EditView {
        id: Uuid::from_u128(10),
        change: ViewChange::SetPlace(front.map(finite)),
    });
    let size = |view: &drawing_module::View| match view.id.as_u128() {
        10 => [wide, high],
        _ => [30.0, 20.0],
    };
    let places = drawing.places(SHEET, size);
    places.into_iter().map(|(_, at)| at).collect()
}

#[test]
fn a_side_view_comes_closer_before_it_would_leave_the_paper() {
    let angle = ProjectionAngle::Third;
    // 105 mm from the middle to either edge, of which half the front view and a side view take 80.
    let [_, left, right, ..] = laid_out([105.0, 150.0], [100.0, 40.0], angle)[..] else {
        panic!("all views are there");
    };
    assert_eq!([left, right], [[20.0, 150.0], [190.0, 150.0]], "20 mm away");
    let [_, left, right, ..] = laid_out([105.0, 150.0], [130.0, 40.0], angle)[..] else {
        panic!("all views are there");
    };
    assert_eq!([left, right], [[15.0, 150.0], [195.0, 150.0]], "10 mm away");
    // Without room for both the two touch, as long as its middle stays on the paper.
    let [_, left, right, ..] = laid_out([105.0, 150.0], [190.0, 40.0], angle)[..] else {
        panic!("all views are there");
    };
    assert_eq!([left, right], [[0.0, 150.0], [210.0, 150.0]]);
    let [_, left, ..] = laid_out([105.0, 150.0], [170.0, 40.0], angle)[..] else {
        panic!("all views are there");
    };
    assert_eq!(left, [5.0, 150.0], "the edges of the two touch");
}

#[test]
fn the_middle_of_every_view_stays_on_the_sheet_in_line_with_its_view() {
    // The view each of the others belongs to and the axis the two share, by their place in the list.
    let line = [(1, 0, 1), (2, 0, 1), (3, 0, 0), (4, 0, 0), (5, 3, 1)];
    for angle in [ProjectionAngle::First, ProjectionAngle::Third] {
        for front in [[105.0, 150.0], [0.0, 297.0], [210.0, 0.0], [900.0, -40.0]] {
            for size in [[1.0, 1.0], [150.0, 200.0], [209.0, 40.0], [1e6, 1e6]] {
                let places = laid_out(front, size, angle);
                for at in &places {
                    let on_sheet = (0.0..=210.0).contains(&at[0]) && (0.0..=297.0).contains(&at[1]);
                    assert!(on_sheet, "{at:?} of {size:?} at {front:?}");
                }
                for (view, of, axis) in line {
                    assert!(
                        (places[view][axis] - places[of][axis]).abs() < 1e-9,
                        "{view} left the line of {of}: {places:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_title_block_lies_in_the_lower_right_corner_of_every_paper() {
    let own = |width: f64, height: f64| Paper::Custom {
        width: Finite::try_from(width).unwrap(),
        height: Finite::try_from(height).unwrap(),
    };
    let papers = [
        Paper::A4,
        Paper::A0,
        Paper::AnsiA,
        own(60.0, 25.0),
        own(900.0, 20.0),
    ];
    for paper in papers {
        for landscape in [false, true] {
            let mut sheet = Sheet::new("Sheet 1", paper, Scale::FULL);
            sheet.landscape = landscape;
            let (border, block, room) = (sheet.border(), sheet.title_block(), sheet.room());
            assert_eq!(block.high[0].to_bits(), border.high[0].to_bits());
            assert_eq!(block.low[1].to_bits(), border.low[1].to_bits());
            assert!(border.grown(1e-9).holds(&block), "{paper:?} {landscape}");
            assert!(border.holds(&room) && !room.overlaps(&block));
            assert!(room.size().iter().all(|side| *side > 0.0), "{room:?}");
        }
    }
    let mut sheet = Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
    sheet.landscape = true;
    let border = sheet.border();
    assert_eq!((border.low, border.high), ([20.0, 10.0], [287.0, 200.0]));
    assert_eq!(sheet.title_block().size(), [180.0, 22.0]);
}

/// Along a line from one place to another of the view `of`.
fn section(id: u128, of: u128, line: [[f64; 2]; 2], flipped: bool) -> drawing_module::View {
    let line = line.map(|end| end.map(finite));
    let cut = Cut {
        flipped,
        ..Cut::along(line)
    };
    let mut view = drawing_module::View::new(drawing_module::Shows::Section {
        of: Uuid::from_u128(of),
        letter: "A".into(),
        cut,
        at: [150.0, 100.0].map(finite),
    });
    view.id = Uuid::from_u128(id);
    view
}

/// The way right and up on the sheet and the depth of the plane of the section `line` of the front.
fn cut_open(line: [[f64; 2]; 2], flipped: bool) -> ([[f64; 3]; 2], f64) {
    let mut drawing = drawing();
    let view = section(16, 10, line, flipped);
    drawing.apply(DrawingTransaction::AddView { sheet: SHEET, view });
    let (source, seen) = drawing.seen(Uuid::from_u128(16)).expect("it is there");
    assert_eq!((source, seen.direction()), (data_id(7), None));
    let Seen::Cut { right, up, depth } = seen else {
        panic!("a section cuts: {seen:?}")
    };
    let ways = [right, up].map(|way| way.map(Finite::get).map(|side| side + 0.0));
    (ways, depth.get())
}

#[test]
fn a_section_looks_where_its_arrows_point() {
    // Up the front view at X 10: the arrows point left, so it looks at the model from its right.
    let up = [[10.0, 0.0], [10.0, 50.0]];
    let [right, left] = [false, true].map(|flipped| cut_open(up, flipped));
    assert_eq!(right, ([[0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 10.0));
    assert_eq!(left, ([[0.0, -1.0, 0.0], [0.0, 0.0, 1.0]], -10.0));
    // The way the line was drawn turns the arrows and not the sheet.
    let down = cut_open([up[1], up[0]], true);
    assert_eq!(down, right);
    // To the right at Z 20: up, so from below, with the line level.
    let level = [[0.0, 20.0], [30.0, 20.0]];
    let [below, above] = [false, true].map(|flipped| cut_open(level, flipped));
    assert_eq!(below, ([[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]], -20.0));
    assert_eq!(above, ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], 20.0));
}

#[test]
fn a_section_of_a_side_view_cuts_what_that_shows() {
    let mut drawing = drawing();
    // From the right, X on the sheet is Y of the model.
    let view = section(16, 12, [[4.0, 0.0], [4.0, 9.0]], false);
    drawing.apply(DrawingTransaction::AddView { sheet: SHEET, view });
    let (_, seen) = drawing.seen(Uuid::from_u128(16)).expect("it is there");
    let Seen::Cut { right, up, depth } = seen else {
        panic!("a section cuts: {seen:?}")
    };
    assert_eq!(
        right.map(Finite::get).map(|side| side + 0.0),
        [-1.0, 0.0, 0.0]
    );
    assert_eq!(up.map(Finite::get).map(|side| side + 0.0), [0.0, 0.0, 1.0]);
    assert!((depth.get() - 4.0).abs() < 1e-9);
    assert!(seen.side(Side::Left).is_none(), "it has no sides");
}
