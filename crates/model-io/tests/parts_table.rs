//! The parts list of a sheet and the numbers around its view.

use drawing_module::{Area, Finite, Paper, PartsTable, Scale, Sheet};
use model_io::balloons::{balloons, on_sheet, Balloon, Laid, Shown};
use model_io::parts_table::{Row, Table};
use std::collections::BTreeMap;
use uuid::Uuid;
use view_lines::{Curve2, Item, LineKind, Source, ViewLine};

const VIEW: Uuid = Uuid::from_u128(2);

fn sheet(paper: Paper) -> Sheet {
    let mut sheet = Sheet::new("Sheet 1", paper, Scale::FULL);
    sheet.landscape = true;
    sheet
}

fn rows(count: u32) -> Vec<Row> {
    (1..=count)
        .map(|number| Row {
            number,
            quantity: 2,
            name: format!("Part {number}"),
            material: String::new(),
        })
        .collect()
}

fn place(at: [f64; 2]) -> Option<[Finite; 2]> {
    Some(at.map(|n| Finite::try_from(n).unwrap()))
}

fn texts(table: &Table) -> Vec<&str> {
    table
        .texts
        .iter()
        .map(model_io::page::Text::words)
        .collect()
}

/// An edge of the solid `solid` across the square of 10 mm around `at`.
fn edge(solid: u32, at: [f64; 2]) -> ViewLine {
    ViewLine {
        curve: Curve2::Line([[at[0] - 5.0, at[1]], [at[0] + 5.0, at[1]]]),
        kind: LineKind::Edge,
        hidden: false,
        from: Source {
            solid,
            item: Item::Edge(0),
        },
    }
}

/// Whether the straight lines of two balloons cross.
fn cross(a: &Balloon, b: &Balloon) -> bool {
    let side = |from: [f64; 2], to: [f64; 2], at: [f64; 2]| {
        (to[0] - from[0]) * (at[1] - from[1]) - (to[1] - from[1]) * (at[0] - from[0])
    };
    side(a.at, a.tip, b.at) * side(a.at, a.tip, b.tip) < 0.0
        && side(b.at, b.tip, a.at) * side(b.at, b.tip, a.tip) < 0.0
}

#[test]
fn a_list_stands_on_the_title_block_and_grows_up() {
    let sheet = sheet(Paper::A3);
    let mut rows = rows(2);
    rows[1].name = "A name\nof two lines".into();
    rows[1].material = "Steel".into();
    let table = Table::of(&sheet, &rows, None);
    assert_eq!(
        texts(&table),
        [
            "No.",
            "Qty",
            "Name",
            "Material",
            "1",
            "2",
            "Part 1",
            "2",
            "2",
            "A name of two lines",
            "Steel"
        ]
    );
    let block = sheet.title_block();
    let area = table.area().unwrap();
    assert_eq!(area.low, [block.low[0], block.high[1]]);
    assert!((area.high[0] - block.high[0]).abs() < 1e-9);
    assert!((area.size()[1] - 21.0).abs() < 1e-9, "three rows");
    let heights: Vec<_> = table.texts.iter().map(|text| text.at[1]).collect();
    assert!(heights.is_sorted(), "{heights:?}");
}

#[test]
fn a_long_list_goes_on_to_the_left_and_stays_within_the_border() {
    let a3 = sheet(Paper::A3);
    let border = a3.border();
    let table = Table::of(&a3, &rows(50), None);
    assert_eq!((table.areas.len(), table.left_over), (2, 0));
    assert!(border.holds(&table.area().unwrap()));
    assert!((table.areas[1].high[0] - table.areas[0].low[0]).abs() < 1e-9);
    // On paper without room some rows are missing, and the list says how many.
    let a4 = sheet(Paper::A4);
    let table = Table::of(&a4, &rows(50), None);
    let written = texts(&table)
        .iter()
        .filter(|t| t.starts_with("Part "))
        .count();
    assert_eq!(written + table.left_over, 50);
    assert!(table.left_over > 0 && written > 0);
    assert!(a4.border().holds(&table.area().unwrap()));
}

#[test]
fn a_moved_list_keeps_within_the_border() {
    let sheet = sheet(Paper::A3);
    let border = sheet.border();
    let inside = Table::of(&sheet, &rows(3), place([250.0, 150.0]));
    assert_eq!(inside.corner(), Some([250.0, 150.0]));
    for at in [[-90.0, -40.0], [900.0, 900.0], [30.0, 280.0]] {
        let table = Table::of(&sheet, &rows(3), place(at));
        assert!(border.holds(&table.area().unwrap()), "at {at:?}");
        assert_eq!(table.left_over, 0);
    }
}

#[test]
fn a_list_without_rows_says_why() {
    let sheet = sheet(Paper::A3);
    let table = Table::without_rows(&sheet, "A step of it fails.", None);
    assert_eq!(
        texts(&table),
        ["No.", "Qty", "Name", "Material", "A step of it fails."]
    );
    assert!((table.area().unwrap().size()[1] - 14.0).abs() < 1e-9);
}

/// Twelve parts in three rows, each an edge, as a view of 80 mm by 60 mm.
fn crowd() -> (Vec<ViewLine>, Laid) {
    let lines = (0..12u32).map(|solid| {
        let (column, row) = (solid % 4, solid / 4);
        let at = [column, row].map(|n| f64::from(n) * 20.0);
        edge(solid, [at[0] - 30.0, at[1] - 20.0])
    });
    let laid = Laid {
        middle: [0.0; 2],
        factor: 1.0,
        size: [80.0, 60.0],
    };
    (lines.collect(), laid)
}

#[test]
fn numbers_go_around_the_view_without_a_crossing() {
    let (lines, laid) = crowd();
    // Three solids are of the part 1, and one is of none in the list.
    let number_of = |solid: u32| match solid {
        0 | 5 | 7 => Some(1),
        11 => None,
        other => Some(other + 1),
    };
    let found = balloons(&lines, laid, number_of, &BTreeMap::new(), |_| true);
    let numbers: Vec<_> = found.iter().map(|balloon| balloon.number).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 7, 9, 10, 11]);
    let view = Area::around([0.0; 2], laid.size);
    for (index, one) in found.iter().enumerate() {
        assert!(!view.overlaps(&one.area([0.0; 2])), "{one:?}");
        for other in &found[index + 1..] {
            assert!(!cross(one, other), "{one:?} {other:?}");
            assert!(!one.area([0.0; 2]).overlaps(&other.area([0.0; 2])));
        }
    }
    let first = &found[0];
    assert_eq!(first.tip, [-30.0, -20.0], "the one nearest to the outside");
}

#[test]
fn numbers_stand_in_one_row_farther_out_rather_than_in_two() {
    let (lines, laid) = crowd();
    // The rows nearest to the view have no room for all twelve above it.
    let above = |circle: &Area| circle.middle()[0].abs() < circle.middle()[1];
    let found = balloons(&lines, laid, Some, &BTreeMap::new(), above);
    assert_eq!(found.len(), 12);
    let row = found[0].at[1];
    assert!(found.iter().all(|one| one.at[1] == row), "{found:?}");
    // Where no row has room for all, they stand in several.
    let narrow = |circle: &Area| above(circle) && circle.middle()[0].abs() < 30.0;
    let found = balloons(&lines, laid, Some, &BTreeMap::new(), narrow);
    assert_eq!(found.len(), 12);
    assert!(found.iter().any(|one| one.at[1] != found[0].at[1]));
}

#[test]
fn a_number_someone_moved_stays_and_the_others_make_room() {
    let (lines, laid) = crowd();
    let number_of = |solid: u32| Some(solid + 1);
    let free = balloons(&lines, laid, number_of, &BTreeMap::new(), |_| true);
    let taken = free[4].at;
    let placed = BTreeMap::from([(1, place(taken).unwrap())]);
    let found = balloons(&lines, laid, number_of, &placed, |_| true);
    assert_eq!(found[0].at, taken);
    let near = found[1..].iter().map(|other| other.distance(taken));
    assert!(near.fold(f64::MAX, f64::min) > 4.5, "{found:?}");
    // Without a free place each part still has its number.
    let crowded = balloons(&lines, laid, number_of, &placed, |_| false);
    assert_eq!(crowded.len(), 12);
}

#[test]
fn a_part_behind_others_has_no_number_and_what_is_hidden_does_not_count() {
    let (mut lines, laid) = crowd();
    lines[3].hidden = true;
    lines[4].kind = LineKind::Hatch;
    let found = balloons(
        &lines,
        laid,
        |solid| Some(solid + 1),
        &BTreeMap::new(),
        |_| true,
    );
    assert_eq!(found.len(), 10);
    assert!(!found.iter().any(|b| [4, 5].contains(&b.number)));
}

#[test]
fn numbers_keep_within_the_border_and_off_lists_views_and_marks() {
    let sheet = sheet(Paper::A3);
    let (lines, laid) = crowd();
    let numbers: Vec<_> = (1..=12).map(Some).collect();
    let at = [70.0, 220.0];
    let list = PartsTable::new(Uuid::from_u128(4), VIEW);
    let table = Table::of(&sheet, &rows(12), None);
    let areas = [(VIEW, Area::around(at, laid.size))];
    let mark = Area::around([70.0, 175.0], [60.0, 10.0]);
    let shown = Shown {
        lines: &lines,
        numbers: &numbers,
        laid,
        at,
    };
    let found = on_sheet(&sheet, &[(&list, &table, Some(shown))], &areas, &[mark]);
    let taken = [areas[0].1, mark, table.areas[0], sheet.title_block()];
    assert_eq!(found[0].len(), 12);
    for balloon in &found[0] {
        let area = balloon.area(at);
        assert!(sheet.border().holds(&area), "{balloon:?}");
        assert!(!taken.iter().any(|taken| taken.overlaps(&area)));
    }
    let mut without = list.clone();
    without.balloons = false;
    let none = on_sheet(&sheet, &[(&without, &table, Some(shown))], &areas, &[]);
    assert_eq!(none, [Vec::new()]);
    let waiting = on_sheet(&sheet, &[(&list, &table, None)], &areas, &[]);
    assert_eq!(waiting, [Vec::new()]);
}

#[test]
fn a_number_is_drawn_as_a_circle_with_an_arrow_to_its_part() {
    let balloon = Balloon {
        number: 12,
        at: [0.0, 0.0],
        tip: [20.0, 0.0],
    };
    let (lines, arrow, text) = balloon.drawn([100.0, 50.0]);
    let Curve2::Line([from, to]) = lines[1] else {
        panic!("a straight line: {lines:?}")
    };
    assert!((from[0] - 104.5).abs() < 1e-9 && (to[0] - 117.0).abs() < 1e-9);
    assert_eq!(arrow.unwrap()[0], [120.0, 50.0]);
    assert_eq!(text.words(), "12");
    // On its part it needs no line.
    let near = Balloon {
        tip: [3.0, 0.0],
        ..balloon
    };
    let (lines, arrow, _) = near.drawn([0.0; 2]);
    assert_eq!((lines.len(), arrow), (1, None));
}

#[test]
fn a_view_larger_than_any_paper_gets_its_numbers_at_once() {
    let (lines, laid) = crowd();
    for factor in [1e3, 1e9, 4_294_967_295.0] {
        let laid = Laid {
            factor,
            size: laid.size.map(|size| size * factor),
            ..laid
        };
        let tried = std::cell::Cell::new(0);
        let found = balloons(&lines, laid, Some, &BTreeMap::new(), |_| {
            tried.set(tried.get() + 1);
            true
        });
        assert_eq!(found.len(), 12, "at {factor}");
        assert!(tried.get() < 20_000, "{} places", tried.get());
    }
}

#[test]
fn a_new_list_goes_where_it_covers_no_view() {
    let a4 = sheet(Paper::A4);
    let border = a4.border();
    let placed = |views: &[Area], marks: &[Area]| {
        let at = Table::free_place(&a4, 6, views, marks);
        (at, Table::of(&a4, &rows(6), at))
    };
    let clear = |table: &Table, taken: &[Area]| {
        (table.areas.iter()).all(|own| taken.iter().all(|other| !other.overlaps(own)))
    };
    // Room above the title block.
    let small = Area::around([60.0, 150.0], [40.0, 40.0]);
    assert_eq!(placed(&[small], &[]).0, None);

    let on_block = Area::around([240.0, 90.0], [60.0, 60.0]);
    let (at, table) = placed(&[on_block], &[]);
    assert!(at.is_some() && clear(&table, &[on_block]), "{at:?}");
    assert!(border.holds(&table.area().unwrap()));
    let corner = table.area().unwrap();
    assert!(
        (corner.low[0] - border.low[0]).abs() < 1e-3
            && (corner.high[1] - border.high[1]).abs() < 1e-3
    );
    // Clear of what else lies on the sheet where that goes too.
    let note = Area::around([40.0, 190.0], [40.0, 10.0]);
    let (_, table) = placed(&[on_block], &[note]);
    assert!(clear(&table, &[on_block, note]));

    // A view all over the sheet leaves none, and the list stays on the title block.
    let all = Area::around(border.middle(), border.size());
    assert_eq!(placed(&[all], &[]).0, None);
}
