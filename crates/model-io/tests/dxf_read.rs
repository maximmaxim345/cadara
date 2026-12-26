//! DXF files read back as curves on layers, and as the points and curves of a sketch.
#![cfg(not(target_arch = "wasm32"))]

use model_io::dxf::read::{
    Drawing, DrawingUnit, LeftOut, ReadError, MOST_CURVES, MOST_LAYERS, MOST_OBJECTS,
};
use model_io::dxf::sketched::{Sketched, SketchedCurve};
use model_io::dxf::{write, Layer, LayerColor, LineType};
use model_io::path2::{Curve2, Path2};
use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    DistanceAxis, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::Operation;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use uuid::Uuid;

/// A file of `sections`, each its name and its lines with a blank between code and value.
fn file(sections: &[(&str, &str)]) -> String {
    let mut text = String::new();
    for (name, pairs) in sections {
        text += &format!("  0\nSECTION\n  2\n{name}\n");
        for pair in pairs.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let (code, value) = pair.split_once(' ').unwrap_or((pair, ""));
            text += &format!("{code:>3}\n{value}\n");
        }
        text += "  0\nENDSEC\n";
    }
    text + "  0\nEOF\n"
}

fn entities(pairs: &str) -> Drawing {
    Drawing::read(file(&[("ENTITIES", pairs)]).as_bytes()).unwrap()
}

/// The curves of all layers.
fn curves(drawing: &Drawing) -> Vec<Curve2> {
    let layers = drawing.layers.iter();
    layers.flat_map(|layer| layer.curves.clone()).collect()
}

fn left_out(drawing: &Drawing) -> Vec<(LeftOut, usize)> {
    let layers = drawing.layers.iter();
    layers.flat_map(|layer| layer.left_out.clone()).collect()
}

fn assert_near(a: [f64; 2], b: [f64; 2]) {
    assert!(
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9,
        "{a:?} is not {b:?}"
    );
}

/// Checks where `curve` starts, has its middle and ends.
fn assert_runs(curve: &Curve2, [start, middle, end]: [[f64; 2]; 3]) {
    assert_near(curve.start(), start);
    assert_near(curve.end(), end);
    let at = match curve {
        Curve2::Line([a, b]) => [0, 1].map(|axis| f64::midpoint(a[axis], b[axis])),
        Curve2::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let angle = start + sweep / 2.0;
            [
                radius.mul_add(angle.cos(), center[0]),
                radius.mul_add(angle.sin(), center[1]),
            ]
        }
        Curve2::Polyline(_) => panic!("a drawing holds single lines and arcs"),
    };
    assert_near(at, middle);
}

#[test]
fn what_the_export_writes_reads_back_the_same() {
    let arc = |start, sweep| Curve2::Arc {
        center: [10.0, 5.0],
        radius: 5.0,
        start,
        sweep,
    };
    let slot = Path2 {
        curves: vec![
            Curve2::Line([[0.0, 0.0], [10.0, 0.0]]),
            arc(-FRAC_PI_2, PI),
            Curve2::Line([[10.0, 10.0], [0.0, 10.0]]),
            Curve2::Line([[0.0, 10.0], [0.0, 0.0]]),
        ],
    };
    let hole = Path2 {
        curves: vec![arc(0.0, TAU)],
    };
    let text = write(&[
        Layer {
            name: "CUT",
            color: LayerColor::Plain,
            line: LineType::Full,
            paths: std::slice::from_ref(&slot),
        },
        Layer {
            name: "POCKET",
            color: LayerColor::Blue,
            line: LineType::Full,
            paths: &[hole],
        },
    ])
    .unwrap();
    let drawing = Drawing::read(text.as_bytes()).unwrap();
    assert_eq!(drawing.unit, Some(DrawingUnit::MILLIMETER));
    let names: Vec<&str> = drawing
        .layers
        .iter()
        .map(|layer| layer.name.as_str())
        .collect();
    assert_eq!(names, ["CUT", "POCKET"]);
    assert!(drawing
        .layers
        .iter()
        .all(|layer| !layer.hidden && layer.left_out.is_empty()));
    assert_eq!(drawing.layers[0].curves.len(), 4);
    assert_runs(
        &drawing.layers[0].curves[1],
        [[10.0, 0.0], [15.0, 5.0], [10.0, 10.0]],
    );
    assert!(drawing.layers[1].curves[0].closed());

    let sketched = Sketched::of(&drawing.layers[0].curves, 1.0, [0.0; 2]);
    assert_eq!(
        (
            sketched.points.len(),
            sketched.curves.len(),
            sketched.loose_ends()
        ),
        (5, 4, 0)
    );
}

#[test]
fn a_polyline_becomes_lines_and_arcs_and_closes_when_it_says_so() {
    let corners = "10 0\n20 0\n10 10\n20 0\n42 1\n10 10\n20 10\n10 0\n20 10";
    for (flag, count) in [(0, 3), (1, 4), (128, 3), (129, 4)] {
        let drawing = entities(&format!("0 LWPOLYLINE\n8 A\n90 4\n70 {flag}\n{corners}"));
        let curves = curves(&drawing);
        assert_eq!(curves.len(), count);
        assert_runs(&curves[0], [[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]]);
        // A bulge of 1 is half a turn, to the right of the way it runs.
        assert_runs(&curves[1], [[10.0, 0.0], [15.0, 5.0], [10.0, 10.0]]);
    }
    let old = "0 POLYLINE\n8 A\n66 1\n70 1\n0 VERTEX\n8 A\n10 0\n20 0\n42 -0.41421356237309503
        0 VERTEX\n8 A\n10 9\n20 9\n70 16\n0 VERTEX\n8 A\n10 1\n20 1\n0 SEQEND\n8 A
        0 LINE\n10 5\n20 5\n11 6\n21 5";
    let curves = curves(&entities(old));
    assert_eq!(curves.len(), 3, "the frame of a smoothed one is no corner");
    // A quarter turn clockwise.
    let bow = 0.5_f64.sqrt();
    assert_runs(&curves[0], [[0.0, 0.0], [1.0 - bow, bow], [1.0, 1.0]]);
}

#[test]
fn an_arc_seen_from_behind_is_mirrored_and_a_tilted_one_left_out() {
    let arc = "0 ARC\n8 A\n10 5\n20 0\n40 2\n50 0\n51 90\n210 0\n220";
    let behind = entities(&format!("{arc} 0\n230 -1"));
    let bow = 2.0_f64.sqrt();
    assert_runs(
        &curves(&behind)[0],
        [[-7.0, 0.0], [-5.0 - bow, bow], [-5.0, 2.0]],
    );
    let tilted = entities(&format!("{arc} 1\n230 0"));
    assert_eq!(
        (curves(&tilted).len(), left_out(&tilted)),
        (0, vec![(LeftOut::Tilted, 1)])
    );
}

#[test]
fn blocks_are_taken_apart_where_they_are_inserted() {
    // Block B holds a line, an arc and A, which holds a line on layer 0.
    let blocks = "0 BLOCK\n8 0\n2 A\n10 1\n20 0
        0 LINE\n8 0\n10 1\n20 0\n11 2\n21 0\n0 ENDBLK
        0 BLOCK\n8 0\n2 B\n10 0\n20 0
        0 ARC\n8 own\n10 0\n20 0\n40 1\n50 0\n51 90
        0 INSERT\n8 0\n2 a\n10 3\n20 0\n0 ENDBLK";
    let read = |insert: &str| {
        let insert = format!("0 INSERT\n8 out\n2 B\n{insert}");
        Drawing::read(file(&[("BLOCKS", blocks), ("ENTITIES", &insert)]).as_bytes()).unwrap()
    };
    let of = |drawing: &Drawing, name: &str| {
        let layer = drawing
            .layers
            .iter()
            .find(|layer| layer.name == name)
            .unwrap();
        layer.curves.clone()
    };
    // Turned by a quarter, twice as large and moved.
    let turned = read("10 10\n20 0\n41 2\n42 2\n50 90");
    let bow = 2.0_f64.sqrt();
    assert_runs(
        &of(&turned, "own")[0],
        [[10.0, 2.0], [10.0 - bow, bow], [8.0, 0.0]],
    );
    assert_runs(
        &of(&turned, "out")[0],
        [[10.0, 6.0], [10.0, 7.0], [10.0, 8.0]],
    );
    // Mirrored.
    let mirrored = read("10 0\n20 0\n41 -1");
    let bow = 0.5_f64.sqrt();
    assert_runs(
        &of(&mirrored, "own")[0],
        [[-1.0, 0.0], [-bow, bow], [0.0, 1.0]],
    );
    // Two columns and three rows, turned with the insert.
    let copies = read("10 0\n20 0\n50 90\n70 2\n71 3\n44 5\n45 7");
    assert_eq!(of(&copies, "out").len(), 6);
    assert_runs(
        &of(&copies, "out")[5],
        [[-14.0, 8.0], [-14.0, 8.5], [-14.0, 9.0]],
    );
    // Stretched, an arc is no arc any more.
    let stretched = read("10 0\n20 0\n41 3");
    assert_eq!(left_out(&stretched), [(LeftOut::Ellipse, 1)]);
    assert_runs(
        &of(&stretched, "out")[0],
        [[9.0, 0.0], [10.5, 0.0], [12.0, 0.0]],
    );
}

#[test]
fn what_is_no_line_or_arc_is_counted_and_paper_and_invisible_things_are_not() {
    let drawing = entities(
        "0 SPLINE\n8 A\n0 SPLINE\n8 B\n0 MTEXT\n8 A\n1 LINE\n0 TEXT\n8 A\n0 HATCH\n8 A\n10 0
        0 INSERT\n8 A\n2 nowhere\n0 POLYLINE\n8 A\n70 64\n0 VERTEX\n10 1\n0 SEQEND
        0 LINE\n8 A\n67 1\n11 5\n0 LINE\n8 A\n60 1\n11 5\n0 LINE\n8 A\n11 0\n0 WHATEVER\n8 A",
    );
    assert_eq!(curves(&drawing), []);
    let [a, b] = drawing.layers.as_slice() else {
        panic!("{drawing:?}")
    };
    let expected = [
        (LeftOut::Spline, 1),
        (LeftOut::Text, 2),
        (LeftOut::Hatch, 1),
        (LeftOut::MissingBlock, 1),
        (LeftOut::Solid, 1),
        (LeftOut::Other, 1),
    ];
    assert_eq!(a.left_out, expected);
    assert_eq!(b.left_out, [(LeftOut::Spline, 1)]);
    assert_eq!(LeftOut::Hatch.name(1), "filled area");
}

#[test]
fn the_header_and_the_layers_say_the_unit_and_what_is_hidden() {
    let read = |header: &str| {
        let layers = "0 TABLE\n2 LAYER\n70 4\n0 LAYER\n2 Off\n70 0\n62 -3\n0 LAYER\n2 Frozen\n70 1
            0 LAYER\n2 Ma\\U+00DFe\n62 3\n0 LAYER\n2 Empty\n0 ENDTAB";
        let lines = "0 LINE\n8 OFF\n11 5\n0 LINE\n8 Frozen\n11 5\n0 LINE\n8 Ma\\U+00DFe\n11 5";
        let sections = [("HEADER", header), ("TABLES", layers), ("ENTITIES", lines)];
        Drawing::read(file(&sections).as_bytes()).unwrap()
    };
    let drawing = read("9 $INSUNITS\n70 1\n9 $MEASUREMENT\n70 0");
    let layers: Vec<(&str, bool)> = (drawing.layers.iter())
        .map(|layer| (layer.name.as_str(), layer.hidden))
        .collect();
    assert_eq!(layers, [("Off", true), ("Frozen", true), ("Maße", false)]);
    assert_eq!(
        (drawing.unit, drawing.imperial),
        (Some(DrawingUnit::INCH), true)
    );
    // 0 says there is no unit, and no number stands for one above 24.
    for (number, unknown) in [(0, false), (99, true)] {
        let drawing = read(&format!("9 $INSUNITS\n70 {number}\n9 $MEASUREMENT\n70 1"));
        let units = (drawing.unit, drawing.unit_unknown, drawing.imperial);
        assert_eq!(units, (None, unknown, false));
    }
    let named = [
        (9, "mil", 0.0254),
        (10, "yd", 914.4),
        (13, "\u{b5}m", 0.001),
    ];
    for (number, label, millimeters) in named {
        let unit = read(&format!("9 $INSUNITS\n70 {number}")).unit.unwrap();
        assert_eq!((unit.label(), unit.millimeters()), (label, millimeters));
    }
}

/// How many curves of all layers come in with a unit `scale` millimeters long, and what stays out.
fn at_scale(drawing: &Drawing, scale: f64) -> (usize, Vec<(LeftOut, usize)>) {
    let layers = || drawing.layers.iter();
    (
        layers().flat_map(|layer| layer.level(scale)).count(),
        layers().flat_map(|layer| layer.stays_out(scale)).collect(),
    )
}

#[test]
fn a_line_that_climbs_is_tilted_and_a_flat_drawing_at_another_height_is_not() {
    let line = |from: f64, to: f64| {
        let line = format!("0 LINE\n8 A\n10 0\n20 0\n30 {from}\n11 5\n21 0\n31 {to}");
        entities(&line)
    };
    assert_eq!(at_scale(&line(70.0, 70.0), 1.0), (1, vec![]));
    assert_eq!(
        at_scale(&line(0.0, 3.0), 1.0),
        (0, vec![(LeftOut::Tilted, 1)])
    );
    // The climb counts in millimeters, not in the unit of the file.
    assert_eq!(at_scale(&line(1.0, 1.005), 1.0), (1, vec![]));
    assert_eq!(at_scale(&line(1.0, 1.005), 25.4).0, 0);

    let polyline = |flag: i32, last: f64| {
        entities(&format!(
            "0 POLYLINE\n8 A\n70 {flag}\n0 VERTEX\n10 0\n20 0\n30 5\n0 VERTEX\n10 9\n20 0\n30 5
             0 VERTEX\n10 9\n20 9\n30 {last}\n0 SEQEND"
        ))
    };
    assert_eq!(at_scale(&polyline(8, 5.0), 1.0), (2, vec![]));
    assert_eq!(
        at_scale(&polyline(8, 6.0), 1.0),
        (0, vec![(LeftOut::Tilted, 1)]),
        "it counts as one"
    );
    // One in a plane has a single height, whatever its corners say.
    assert_eq!(at_scale(&polyline(0, 6.0), 1.0), (2, vec![]));

    // A block can be stretched upwards or pressed flat.
    let block = "0 BLOCK\n2 B\n0 LINE\n8 A\n11 5\n31 0.005\n0 ENDBLK";
    for (tall, count) in [(1, 1), (10, 0), (0, 1)] {
        let insert = format!("0 INSERT\n8 A\n2 B\n30 50\n43 {tall}");
        let text = file(&[("BLOCKS", block), ("ENTITIES", &insert)]);
        let drawing = Drawing::read(text.as_bytes()).unwrap();
        assert_eq!(at_scale(&drawing, 1.0).0, count, "{tall} times as tall");
    }
}

#[test]
fn a_frozen_insert_hides_all_it_holds_and_one_that_is_off_only_its_layer_0() {
    let layers = "0 LAYER\n2 Frozen\n70 1\n0 LAYER\n2 Off\n62 -7\n0 LAYER\n2 own\n62 7";
    let blocks = "0 BLOCK\n2 INNER\n0 LINE\n8 own\n11 5\n0 LINE\n8 0\n11 6\n0 ENDBLK
        0 BLOCK\n2 OUTER\n0 INSERT\n8 own\n2 INNER\n0 ENDBLK";
    let read = |layer: &str, block: &str| {
        let insert = format!("0 INSERT\n8 {layer}\n2 {block}");
        let sections = [
            ("TABLES", layers),
            ("BLOCKS", blocks),
            ("ENTITIES", &insert),
        ];
        let drawing = Drawing::read(file(&sections).as_bytes()).unwrap();
        let layers = drawing.layers.into_iter();
        let mut found: Vec<_> = layers
            .map(|layer| (layer.name, layer.hidden, layer.curves.len()))
            .collect();
        found.sort();
        found
    };
    let on = |name: &str, hidden, count| (name.to_owned(), hidden, count);
    for block in ["INNER", "OUTER"] {
        assert_eq!(read("Frozen", block), [on("Frozen", true, 2)], "{block}");
    }
    assert_eq!(
        read("Off", "INNER"),
        [on("Off", true, 1), on("own", false, 1)]
    );
    assert_eq!(read("Off", "OUTER"), [on("own", false, 2)]);
}

#[test]
fn a_polyline_without_its_end_and_a_block_of_another_file_are_not_lost() {
    let open = "0 POLYLINE\n8 A\n0 VERTEX\n10 1\n20 0\n0 VERTEX\n10 5\n20 0\n0 VERTEX\n10 5\n20 5";
    assert_eq!(curves(&entities(open)).len(), 2, "the section ends");
    let both = format!("{open}\n{open}\n0 SEQEND\n0 LINE\n8 A\n11 5");
    assert_eq!(curves(&entities(&both)).len(), 5);
    let block =
        format!("0 BLOCK\n2 B\n{open}\n0 ENDBLK\n0 BLOCK\n2 X\n70 4\n1 other.dwg\n0 ENDBLK");
    let read = |name: &str| {
        let insert = format!("0 INSERT\n8 A\n2 {name}");
        let text = file(&[("BLOCKS", &block), ("ENTITIES", &insert)]);
        Drawing::read(text.as_bytes()).unwrap()
    };
    assert_eq!(curves(&read("B")).len(), 2);
    assert_eq!(left_out(&read("X")), [(LeftOut::MissingBlock, 1)]);
}

#[test]
fn line_ends_a_byte_order_mark_and_old_letters_are_read() {
    let text = file(&[("ENTITIES", "0 LINE\n8 M\n11 5")]);
    let drawing = Drawing::read(text.as_bytes()).unwrap();
    for text in [
        text.replace('\n', "\r\n"),
        text.replace('\n', "\r"),
        format!("\u{FEFF}{text}"),
        format!("999\nmade by hand\n{text}"),
    ] {
        assert_eq!(Drawing::read(text.as_bytes()).unwrap(), drawing);
    }
    let latin: Vec<u8> = text
        .bytes()
        .map(|b| if b == b'M' { 0xDC } else { b })
        .collect();
    assert_eq!(Drawing::read(&latin).unwrap().layers[0].name, "\u{DC}");
}

#[test]
fn other_and_broken_files_get_an_error() {
    let error = |bytes: &[u8]| Drawing::read(bytes).unwrap_err();
    assert_eq!(error(b""), ReadError::NotDxf);
    assert_eq!(error(b"<html>\n<body>\n"), ReadError::NotDxf);
    assert_eq!(error(b"\x89PNG\r\n\x1a\n\0\0"), ReadError::NotDxf);
    assert_eq!(error(b"AC1032\0\0\0"), ReadError::Dwg);
    assert_eq!(error(b"AutoCAD Binary DXF\r\n\x1a\0"), ReadError::Binary);
    let entity = |line: &str| file(&[("ENTITIES", line)]);
    // The number stands in line 10.
    for number in ["five", "NaN", "inf", "1e300", ""] {
        let text = entity(&format!("0 LINE\n8 A\n10 {number}"));
        assert_eq!(error(text.as_bytes()), ReadError::Broken(10));
    }
    assert_eq!(
        error(entity("0 LINE\nx A").as_bytes()),
        ReadError::Broken(7)
    );
}

#[test]
fn a_file_cut_off_or_garbled_anywhere_never_panics() {
    let blocks = "0 BLOCK\n2 A\n0 ARC\n8 0\n40 1\n50 10\n51 80\n0 ENDBLK";
    let lines =
        "0 LWPOLYLINE\n8 A\n70 1\n10 0\n20 0\n42 1\n10 5\n20 5\n0 INSERT\n8 A\n2 A\n70 3\n44 2
        0 POLYLINE\n8 A\n0 VERTEX\n10 1\n20 1\n0 VERTEX\n10 2\n20 1\n0 SEQEND";
    let text = file(&[
        ("HEADER", "9 $INSUNITS\n70 4"),
        ("BLOCKS", blocks),
        ("ENTITIES", lines),
    ]);
    Drawing::read(text.as_bytes()).unwrap();
    for end in 0..text.len() - "EOF\n".len() {
        assert!(
            Drawing::read(&text.as_bytes()[..end]).is_err(),
            "cut at {end}"
        );
    }
    let mut bytes = text.into_bytes();
    for at in 0..bytes.len() {
        for wrong in [0, b'-', b'9', b'\n', 0xFF] {
            let right = std::mem::replace(&mut bytes[at], wrong);
            if let Ok(drawing) = Drawing::read(&bytes) {
                let _ = Sketched::of(&curves(&drawing), 1.0, [0.0; 2]).loose_ends();
            }
            bytes[at] = right;
        }
    }
}

#[test]
fn blocks_that_hold_one_another_or_too_much_come_to_an_end() {
    let read = |blocks: &str| {
        let insert = "0 INSERT\n8 A\n2 B0";
        Drawing::read(file(&[("BLOCKS", blocks), ("ENTITIES", insert)]).as_bytes())
    };
    let itself = "0 BLOCK\n2 B0\n0 INSERT\n8 A\n2 B0\n0 ENDBLK";
    assert_eq!(read(itself), Err(ReadError::TooDeep));
    // Every block holds the next one ten times.
    let nested: String = (0..12)
        .map(|n| {
            let next = format!("0 INSERT\n8 A\n2 B{}\n", n + 1).repeat(10);
            format!("0 BLOCK\n2 B{n}\n{next}0 ENDBLK\n")
        })
        .collect();
    assert_eq!(read(&nested), Err(ReadError::TooMuch));
    let empty = "0 BLOCK\n2 B1\n0 ENDBLK\n";
    let many = "0 BLOCK\n2 B0\n0 INSERT\n8 A\n2 B1\n70 2000000000\n71 2000000000\n0 ENDBLK";
    assert_eq!(read(&format!("{empty}{many}")), Err(ReadError::TooMuch));
    let lines = "0 LINE\n8 A\n11 5\n".repeat(MOST_CURVES + 1);
    let lines = Drawing::read(file(&[("ENTITIES", &lines)]).as_bytes());
    assert_eq!(lines, Err(ReadError::TooManyCurves));
}

#[test]
fn what_a_file_holds_is_limited_and_a_large_block_that_is_never_inserted_is_fine() {
    let read = |sections: &[(&str, &str)]| Drawing::read(file(sections).as_bytes());
    let line = "0 LINE\n8 A\n11 5\n";
    let block = |count: usize| format!("0 BLOCK\n2 B\n{}0 ENDBLK", line.repeat(count));
    let unused = block(3 * MOST_CURVES);
    let drawing = read(&[("BLOCKS", &unused), ("ENTITIES", line)]).unwrap();
    assert_eq!(curves(&drawing).len(), 1);
    // Texts are no curves.
    let texts = format!("{}{}", "0 TEXT\n8 A\n".repeat(60_000), line.repeat(60_000));
    let drawing = read(&[("ENTITIES", &texts)]).unwrap();
    assert_eq!(
        (curves(&drawing).len(), left_out(&drawing)),
        (60_000, vec![(LeftOut::Text, 60_000)])
    );

    let refused = |sections: &[(&str, &str)]| read(sections) == Err(ReadError::TooMuch);
    let bare = |record: &str| format!("0 BLOCK\n2 B\n{}", record.repeat(MOST_OBJECTS + 1));
    assert!(refused(&[("BLOCKS", &bare("0 TEXT\n"))]), "objects");
    let corners = format!("0 POLYLINE\n{}", "0 VERTEX\n".repeat(MOST_OBJECTS + 1));
    assert!(refused(&[("ENTITIES", &corners)]), "corners");
    let values = format!("0 LWPOLYLINE\n{}", "10 1\n".repeat(MOST_OBJECTS + 1));
    assert!(refused(&[("ENTITIES", &values)]), "values of one object");
    let layers: String = (0..=MOST_LAYERS)
        .map(|n| format!("0 LAYER\n2 L{n}\n"))
        .collect();
    assert!(refused(&[("TABLES", &layers)]), "layers");
}

/// Lines through `corners`.
fn lines(corners: &[[f64; 2]]) -> Vec<Curve2> {
    corners
        .windows(2)
        .map(|ends| Curve2::Line([ends[0], ends[1]]))
        .collect()
}

#[test]
fn ends_that_nearly_meet_share_a_point_and_wider_gaps_stay_loose() {
    let square = |gap: f64| {
        lines(&[
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, gap],
        ])
    };
    for (gap, points, loose) in [(0.0, 4, 0), (0.009, 4, 0), (0.02, 5, 2)] {
        let sketched = Sketched::of(&square(gap), 1.0, [0.0; 2]);
        assert_eq!(
            (sketched.points.len(), sketched.loose_ends()),
            (points, loose),
            "{gap}"
        );
    }
    // The gap counts in millimeters, not in the unit of the file.
    assert_eq!(Sketched::of(&square(0.009), 25.4, [0.0; 2]).loose_ends(), 2);
    // Two open ones, a closed one with a line hanging on it and a circle.
    let mut many = square(0.0);
    many.extend(lines(&[[20.0, 0.0], [30.0, 0.0], [30.0, 5.0]]));
    many.extend(lines(&[[40.0, 0.0], [50.0, 0.0]]));
    many.extend(lines(&[[10.0, 10.0], [12.0, 12.0]]));
    many.push(Curve2::Arc {
        center: [0.0; 2],
        radius: 1.0,
        start: 0.0,
        sweep: TAU,
    });
    assert_eq!(Sketched::of(&many, 1.0, [0.0; 2]).loose_ends(), 5);
}

#[test]
fn ends_at_one_place_share_a_point_whatever_lies_around_it() {
    // The second comes to the first, and the third is too far from both.
    let ends = [0.0105, 0.009, 0.0004, 0.009].map(|x| [x, 0.0]);
    let curves: Vec<Curve2> = (ends.iter().zip([10.0, 20.0, 30.0, 40.0]))
        .map(|(end, y)| Curve2::Line([*end, [0.0, y]]))
        .collect();
    let sketched = Sketched::of(&curves, 1.0, [0.0; 2]);
    let at: Vec<usize> = (sketched.curves.iter())
        .map(|curve| curve.ends().unwrap()[0])
        .collect();
    assert_eq!((at[0], at[1]), (at[1], at[3]));
    assert_ne!(at[0], at[2]);
}

#[test]
fn an_arc_whose_end_is_shared_stays_an_arc() {
    let arc = |radius, sweep| Curve2::Arc {
        center: [0.0; 2],
        radius,
        start: 0.0,
        sweep,
    };
    let check = |sketched: &Sketched, at: usize| {
        let SketchedCurve::Arc { center, ends } = sketched.curves[at] else {
            panic!("{sketched:?}");
        };
        let [c, a, b] = [center, ends[0], ends[1]].map(|at| sketched.points[at]);
        let radii = [a, b].map(|p| (p[0] - c[0]).hypot(p[1] - c[1]));
        assert!((radii[0] - radii[1]).abs() < 1e-9, "{radii:?}");
        c
    };
    // The line before it ends 0.008 mm beside its start.
    let mut curves = lines(&[[0.0, -5.0], [10.008, 0.0]]);
    curves.push(arc(10.0, FRAC_PI_2));
    let sketched = Sketched::of(&curves, 1.0, [0.0; 2]);
    assert_eq!((sketched.points.len(), sketched.curves.len()), (4, 2));
    let [x, y] = check(&sketched, 1);
    assert!(x.hypot(y) < 0.01);
    // Nearly a whole turn, whose own ends lie close: its center must not move away.
    let mut curves = lines(&[[100.0, -5.0], [100.0, -0.008]]);
    curves.push(arc(100.0, TAU - 2e-4));
    let [x, y] = check(&Sketched::of(&curves, 1.0, [0.0; 2]), 1);
    assert!(x.hypot(y) < 0.03);
    // The same with one point where both of its ends would go.
    let mut curves = lines(&[[100.0, -5.0], [100.0, -0.0075]]);
    curves.push(arc(100.0, TAU - 1.5e-4));
    let sketched = Sketched::of(&curves, 1.0, [0.0; 2]);
    assert_eq!((sketched.curves.len(), sketched.loose_ends()), (2, 4));
    let [x, y] = check(&sketched, 1);
    assert_near([x, y], [0.0; 2]);
    // One that misses the whole turn by less is a circle, and a tiny one is dropped.
    let circle = Sketched::of(&[arc(10.0, TAU - 1e-4)], 1.0, [0.0; 2]);
    assert!(matches!(circle.curves[..], [SketchedCurve::Circle { .. }]));
    assert_eq!(
        Sketched::of(&[arc(0.001, 1.0)], 1.0, [0.0; 2]),
        Sketched::default()
    );
}

/// `count` arcs of the `radius` and the length `length` gives for each, their starts strewn over a
/// square of 100 m in the corner of what a sketch solves.
fn strewn(count: u32, radius: f64, length: impl Fn(f64) -> f64) -> Vec<Curve2> {
    (0..count)
        .map(|n| {
            let share = |step: f64| (f64::from(n) * step).fract();
            let start = TAU * share(0.618_034);
            let at = [share(0.754_878), share(0.569_840)].map(|v| v.mul_add(1e5, 1.5e5 - 1e3));
            Curve2::Arc {
                center: [
                    radius.mul_add(-start.cos(), at[0]),
                    radius.mul_add(-start.sin(), at[1]),
                ],
                radius,
                start,
                sweep: length(share(0.324_718)) / radius,
            }
        })
        .collect()
}

/// Checks that a sketch of `sketched` solves, also with a dimension on its first line or arc.
#[track_caller]
fn assert_solves(sketched: &Sketched) {
    let mut sketch = Sketch::default();
    for change in sketched.changes(Uuid::new_v4) {
        sketch.apply_change(change);
    }
    let converged = |sketch: &Sketch| solve_sketch(sketch, None).state.is_some();
    assert!(converged(&sketch), "as it comes in");
    let ends = sketch.entities.iter().find_map(|(_, entity)| match entity {
        SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => {
            Some([*start, *end])
        }
        _ => None,
    });
    let [a, b] = ends.unwrap();
    let [p, q] = [a, b].map(|end| sketch.point_position(end).unwrap());
    let constraint = SketchConstraint::Distance {
        a,
        b,
        value: 1.01 * (p.x - q.x).hypot(p.y - q.y),
        axis: DistanceAxis::Aligned,
    };
    let id = Uuid::new_v4();
    sketch.apply_change(SketchChange::AddConstraint { id, constraint });
    assert!(converged(&sketch), "with a dimension");
}

#[test]
fn arcs_of_a_huge_radius_become_lines_or_stay_out_and_the_rest_solves() {
    let sketched = |arcs: &[Curve2]| Sketched::of(arcs, 1.0, [0.0; 2]);
    let arcs = |sketched: &Sketched| {
        let arc = |curve: &&SketchedCurve| matches!(curve, SketchedCurve::Arc { .. });
        sketched.curves.iter().filter(arc).count()
    };
    // Up to 200 m they stay arcs, short and long ones.
    let largest = sketched(&strewn(300, 2e5, |share| 900.0f64.mul_add(share, 0.5)));
    assert_eq!((arcs(&largest), largest.huge), (300, 0));
    assert!(largest.in_reach());
    assert_solves(&largest);
    // So do small ones, however short.
    let small = sketched(&strewn(300, 5.0, |share| 20.0f64.mul_add(share, 0.02)));
    assert_eq!((arcs(&small), small.huge), (300, 0));
    assert_solves(&small);
    // Above it those less than 0.01 mm off their chord become lines.
    let flat = sketched(&strewn(300, 1e7, |share| 800.0f64.mul_add(share, 0.5)));
    assert_eq!((flat.curves.len(), arcs(&flat), flat.huge), (300, 0, 0));
    assert_solves(&flat);
    let long = sketched(&strewn(3, 1e7, |_| 5e3));
    assert_eq!((long.curves.len(), long.huge), (0, 3));
    // The radius counts in millimeters, and circles have one too.
    let circle = strewn(1, 2e3, |_| TAU * 2e3);
    assert_eq!(Sketched::of(&circle, 1.0, [0.0; 2]).huge, 0);
    assert_eq!(Sketched::of(&circle, 1e3, [0.0; 2]).huge, 1);
}

#[test]
fn a_drawing_farther_out_than_a_sketch_solves_is_out_of_reach() {
    let at = |x: f64| Sketched::of(&lines(&[[x, 0.0], [x + 10.0, 0.0]]), 1.0, [0.0; 2]);
    assert!(at(249_000.0).in_reach());
    let far = at(-260_000.0);
    assert!(!far.in_reach());
    assert_near(far.middle(), [-259_995.0, 0.0]);
    assert!(Sketched::default().in_reach());
}

#[test]
fn curves_drawn_twice_come_once_and_the_rest_lands_scaled_and_moved_in_a_sketch() {
    let half = |start| Curve2::Arc {
        center: [3.0, 0.0],
        radius: 1.0,
        start,
        sweep: PI,
    };
    let mut curves = lines(&[[0.0, 0.0], [1.0, 0.0], [0.0, 0.0]]);
    curves.extend([half(0.0), half(PI), half(0.0)]);
    curves.push(Curve2::Arc {
        center: [3.0, 0.0],
        radius: 0.5,
        start: 0.0,
        sweep: TAU,
    });
    curves.push(Curve2::Arc {
        center: [3.0, 0.0],
        radius: 0.5,
        start: 1.0,
        sweep: -TAU,
    });
    let sketched = Sketched::of(&curves, 25.4, [1.0, 2.0]);
    assert_eq!(sketched.curves.len(), 4);
    // Two ends of the line, two of the halves, and the center they share with the circle.
    assert_eq!(sketched.points.len(), 5);

    let mut sketch = Sketch::default();
    for change in sketched.changes(Uuid::new_v4) {
        sketch.apply_change(change);
    }
    assert_eq!((sketch.points.len(), sketch.entities.len()), (5, 4));
    let flat = model_io::flat::Flat::of_sketch(&sketch, &NoProject);
    assert_eq!(
        (flat.cut.len(), flat.notes.len()),
        (3, 1),
        "only the line is open"
    );
    let [low, high] = model_io::path2::bounds(&flat.cut).unwrap();
    assert_near(low, [1.0, 2.0 - 25.4]);
    assert_near(high, [4.0_f64.mul_add(25.4, 1.0), 2.0 + 25.4]);
}
