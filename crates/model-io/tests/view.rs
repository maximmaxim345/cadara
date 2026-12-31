//! A view of a solid as the layers of a DXF file.
#![cfg(not(target_arch = "wasm32"))]

use model_io::view::ViewDrawing;
use occara::geom::{Direction as Axis, Point, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use view_lines::{
    view_lines, Curve2, Direction, Item, LineKind, Options, Placed, Solid, Source, ViewLine, Work,
};

/// A rod of 5 mm radius and 20 mm height with a hole of 2 mm radius through it.
fn tube() -> Vec<Solid> {
    let foot = Point::origin().plane_axis_with(&Axis::z());
    let rod = |radius| Shape::cylinder(&foot, radius, 20.0).unwrap();
    Solid::read_all(&rod(5.0).subtract(&rod(2.0)).unwrap()).unwrap()
}

fn drawn(from: Direction) -> ViewDrawing {
    ViewDrawing::of(&view_lines(&tube(), from.frame()))
}

/// The entities of `text` as their kind and layer, sorted.
fn entities(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let (pairs, _) = lines.as_chunks::<2>();
    let from = pairs.iter().position(|p| *p == ["2", "ENTITIES"]).unwrap();
    let mut found = Vec::new();
    for [code, value] in pairs[from + 1..].iter().take_while(|p| p[1] != "ENDSEC") {
        match *code {
            "0" => found.push(((*value).to_owned(), String::new())),
            "8" => (*value).clone_into(&mut found.last_mut().unwrap().1),
            _ => {}
        }
    }
    found.sort();
    found
}

fn kinds(kind: &str, layer: &str, count: usize) -> Vec<(String, String)> {
    vec![(kind.to_owned(), layer.to_owned()); count]
}

#[test]
fn circles_seen_from_above_stay_circles() {
    let drawing = drawn(Direction::Top);
    assert_eq!(
        drawing.size().map(|v| (v * 1e6).round() / 1e6),
        [10.0, 10.0]
    );
    assert_eq!(
        entities(&drawing.dxf(true).unwrap()),
        kinds("CIRCLE", "VISIBLE", 2)
    );
}

#[test]
fn hidden_lines_lie_dashed_on_a_layer_of_their_own_when_asked_for() {
    let drawing = drawn(Direction::Front);
    let visible = kinds("LINE", "VISIBLE", 4);
    let without = drawing.dxf(false).unwrap();
    assert_eq!(entities(&without), visible);
    assert!(!without.contains("HIDDEN"));

    let with = drawing.dxf(true).unwrap();
    let both = [kinds("LINE", "HIDDEN", 2), visible].concat();
    assert_eq!(entities(&with), both);
    let layer = "  2\nHIDDEN\n 70\n0\n 62\n8\n  6\nHIDDEN\n";
    assert!(with.contains(layer), "the layer names the dashed line type");
}

/// The code 70 of every polyline of `text` with its layer.
fn polyline_flags(text: &str) -> Vec<(String, u32)> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let (pairs, _) = lines.as_chunks::<2>();
    let starts = pairs.iter().enumerate();
    starts
        .filter(|(_, pair)| **pair == ["0", "LWPOLYLINE"])
        .map(|(at, _)| {
            let value = |code| pairs[at..].iter().find(|p| p[0] == code).unwrap()[1];
            (value("8").to_owned(), value("70").parse().unwrap())
        })
        .collect()
}

#[test]
fn the_dashes_of_a_hidden_ellipse_run_on_through_its_points() {
    let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]];
    let corners = corners.map(|[x, y]| Point::new(x, y, 0.0));
    let sides = (0..4).map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap());
    let edges: Vec<Edge> = sides.collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let block = (Wire::new(&edges).unwrap().face().unwrap())
        .extrude(&Vector::new(0.0, 0.0, 40.0))
        .unwrap();
    let (sin, cos) = 30.0f64.to_radians().sin_cos();
    let axis = Axis::new(0.0, sin, cos).unwrap();
    let foot = Point::new(20.0, 15.0, 20.0).plane_axis_with(&axis);
    let hole = Shape::cylinder(&foot, 5.0, 60.0).unwrap();
    let solids = Solid::read_all(&block.subtract(&hole).unwrap()).unwrap();

    let from = |side: Direction| ViewDrawing::of(&view_lines(&solids, side.frame()));
    let front = polyline_flags(&from(Direction::Front).dxf(true).unwrap());
    assert!(!front.is_empty(), "the bottom of the hole is an ellipse");
    for (layer, flag) in front {
        assert_eq!((layer.as_str(), flag & 128), ("HIDDEN", 128));
    }
    let top = polyline_flags(&from(Direction::Top).dxf(true).unwrap());
    let visible: Vec<_> = top.iter().filter(|(layer, _)| layer == "VISIBLE").collect();
    assert!(!visible.is_empty(), "the mouth of the hole is an ellipse");
    assert!(visible.iter().all(|(_, flag)| flag & 128 == 0));
}

#[test]
fn a_line_without_a_valid_position_makes_no_file() {
    for bad in [f64::NAN, f64::INFINITY] {
        let line = ViewLine {
            curve: Curve2::Line([[0.0, 0.0], [bad, 1.0]]),
            kind: LineKind::Edge,
            hidden: false,
            from: Source {
                solid: 0,
                item: Item::Edge(0),
            },
        };
        let error = ViewDrawing::of(&[line]).dxf(false).unwrap_err();
        assert_eq!(
            error.to_string(),
            "A line of the drawing has no valid position."
        );
    }
}

#[test]
fn trails_lie_on_a_layer_of_their_own_and_hidden_ones_are_left_out() {
    let line = |kind, hidden, ends| ViewLine {
        curve: Curve2::Line(ends),
        kind,
        hidden,
        from: Source {
            solid: 0,
            item: Item::Edge(0),
        },
    };
    let edge = line(LineKind::Edge, false, [[0.0, 0.0], [10.0, 0.0]]);
    let trail = line(LineKind::Trail, false, [[5.0, 0.0], [5.0, 20.0]]);
    let behind = line(LineKind::Trail, true, [[5.0, -20.0], [5.0, 0.0]]);
    let drawing = ViewDrawing::of(&[edge, trail, behind]);
    assert_eq!(drawing.size(), [10.0, 20.0]);
    let file = drawing.dxf(true).unwrap();
    let both = [kinds("LINE", "TRAIL", 1), kinds("LINE", "VISIBLE", 1)].concat();
    assert_eq!(entities(&file), both);
    let layer = "  2\nTRAIL\n 70\n0\n 62\n7\n  6\nCHAIN\n";
    assert!(file.contains(layer), "{file}");
}

#[test]
fn center_lines_stay_out_of_the_file_a_machine_cuts() {
    let on = Options {
        axes: true,
        smooth: false,
        hidden: true,
    };
    let solids = tube();
    let placed: Vec<_> = solids.iter().map(Placed::from).collect();
    let mut work = Work::new(placed, Direction::Front.frame(), on);
    let lines = work.advance(|| false).expect("nothing stops it");
    let axes = lines.iter().filter(|line| line.kind == LineKind::Axis);
    assert_eq!(axes.count(), 1);
    let file = ViewDrawing::of(&lines).dxf(false).unwrap();
    assert_eq!(entities(&file), kinds("LINE", "VISIBLE", 4));
}
