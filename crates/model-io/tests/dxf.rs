//! The text of DXF files, read back pair by pair.
#![cfg(not(target_arch = "wasm32"))]

use model_io::flat::Flat;
use model_io::path2::{Curve2, Path2};
use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

type Record = Vec<(u16, String)>;

/// The records of the file, each from its code 0 on, and the pairs of its header.
fn records(text: &str) -> Vec<Record> {
    let lines: Vec<&str> = text.lines().collect();
    let (pairs, rest) = lines.as_chunks::<2>();
    assert!(rest.is_empty(), "every group code has a value");
    let mut records: Vec<Record> = Vec::new();
    for [code, value] in pairs {
        let code: u16 = code.trim().parse().unwrap();
        if code == 0 {
            records.push(Vec::new());
        }
        records
            .last_mut()
            .unwrap()
            .push((code, (*value).to_owned()));
    }
    records
}

fn values(record: &Record, code: u16) -> Vec<f64> {
    let of_code = record.iter().filter(|(c, _)| *c == code);
    of_code.map(|(_, value)| value.parse().unwrap()).collect()
}

/// The entities of `kind` with their layer.
fn entities<'a>(records: &'a [Record], kind: &str) -> Vec<(&'a str, &'a Record)> {
    records
        .iter()
        .filter(|record| record[0].1 == kind)
        .filter_map(|record| {
            let layer = record.iter().find(|(code, _)| *code == 8)?;
            Some((layer.1.as_str(), record))
        })
        .collect()
}

/// A half disk with a round hole and a triangular pocket drawn as a polyline.
fn half_disk() -> Flat {
    let one = |curve| Path2 {
        curves: vec![curve],
    };
    Flat {
        cut: vec![
            Path2 {
                curves: vec![
                    Curve2::Line([[-10.0, 0.0], [10.0, 0.0]]),
                    Curve2::Arc {
                        center: [0.0, 0.0],
                        radius: 10.0,
                        start: 0.0,
                        sweep: PI,
                    },
                ],
            },
            one(Curve2::Arc {
                center: [0.0, 1.0 / 3.0 + 4.0],
                radius: 1.0,
                start: 0.3,
                sweep: TAU,
            }),
        ],
        pockets: vec![one(Curve2::Polyline(vec![
            [5.0, 1.0],
            [6.0, 1.0],
            [6.0, 2.0],
            [5.0, 1.0],
        ]))],
        notes: Vec::new(),
    }
}

#[test]
fn a_file_holds_millimeters_true_arcs_and_closed_polylines_on_their_layers() {
    let records = records(&half_disk().dxf().unwrap());
    let header = &records[0];
    let after = |name: &str| {
        let at = header.iter().position(|(_, value)| value == name).unwrap();
        header[at + 1].1.clone()
    };
    assert_eq!(after("$ACADVER"), "AC1015");
    assert_eq!(after("$INSUNITS"), "4");
    assert_eq!(after("$EXTMIN"), "-10.0");
    assert_eq!(records.last().unwrap()[0].1, "EOF");

    let [("CUT", line)] = entities(&records, "LINE")[..] else {
        panic!("one line");
    };
    assert_eq!(
        (values(line, 10), values(line, 11)),
        (vec![-10.0], vec![10.0])
    );
    let [("CUT", arc)] = entities(&records, "ARC")[..] else {
        panic!("one arc");
    };
    assert_eq!((values(arc, 50), values(arc, 51)), (vec![0.0], vec![180.0]));
    let [("CUT", circle)] = entities(&records, "CIRCLE")[..] else {
        panic!("one circle");
    };
    assert_eq!(circle.last().unwrap(), &(40, "1.0".to_owned()));
    assert_eq!(values(circle, 20), [4.333_333_333]);
    let [("POCKET", triangle)] = entities(&records, "LWPOLYLINE")[..] else {
        panic!("one polyline");
    };
    assert_eq!(values(triangle, 70), [1.0]);
    assert_eq!(values(triangle, 90), [3.0]);
    assert_eq!(values(triangle, 10), [5.0, 6.0, 6.0]);
}

#[test]
fn an_arc_running_clockwise_covers_the_same_part_of_its_circle() {
    let arc = |start, sweep| Flat {
        cut: vec![Path2 {
            curves: vec![Curve2::Arc {
                center: [0.0, 0.0],
                radius: 5.0,
                start,
                sweep,
            }],
        }],
        ..Flat::default()
    };
    let angles = |flat: &Flat| {
        let records = records(&flat.dxf().unwrap());
        let (_, arc) = entities(&records, "ARC")[0];
        (values(arc, 50)[0], values(arc, 51)[0])
    };
    assert_eq!(angles(&arc(FRAC_PI_2, -PI)), (270.0, 90.0));
    assert_eq!(angles(&arc(-FRAC_PI_2, PI)), (270.0, 90.0));
}

#[test]
fn every_handle_is_unique_and_below_the_next_free_one() {
    let records = records(&half_disk().dxf().unwrap());
    let mut handles = HashSet::new();
    for record in &records[1..] {
        let kind = record[0].1.as_str();
        let code = if kind == "DIMSTYLE" { 105 } else { 5 };
        if let Some((_, handle)) = record.iter().find(|(c, _)| *c == code) {
            let handle = u32::from_str_radix(handle, 16).unwrap();
            assert!(handles.insert(handle), "{handle:X} twice");
        }
    }
    let header = &records[0];
    let seed = header.iter().find(|(code, _)| *code == 5).unwrap();
    let seed = u32::from_str_radix(&seed.1, 16).unwrap();
    assert!(handles.len() > 20 && handles.iter().all(|handle| *handle < seed));
}
