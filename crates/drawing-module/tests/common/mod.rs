#![allow(dead_code)]

use drawing_module::{
    Along, Dimension, Direction, Finite, ItemRef, Measures, Note, Paper, Scale, Sheet, Shows, Side,
    View,
};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use project::DataId;
use std::collections::BTreeSet;
use uuid::Uuid;

pub fn data_id(n: u128) -> DataId {
    serde_json::from_value(serde_json::json!(Uuid::from_u128(n))).expect("an id is a UUID")
}

pub fn finite(number: f64) -> Finite {
    number.try_into().expect("the number is finite")
}

pub fn sheet(id: u128) -> Sheet {
    let mut sheet = Sheet::new("Sheet 1", Paper::A4, Scale::new(1, 2).expect("not zero"));
    sheet.id = Uuid::from_u128(id);
    sheet
}

/// A front view of `source`.
pub fn front(id: u128, source: DataId) -> View {
    let mut view = View::new(Shows::Model {
        source,
        direction: Direction::Front,
        at: [100.0, 150.0].map(finite),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    view.id = Uuid::from_u128(id);
    view
}

pub fn side(id: u128, of: u128, side: Side) -> View {
    let mut view = View::new(Shows::Side {
        of: Uuid::from_u128(of),
        side,
        gap: finite(20.0),
    });
    view.id = Uuid::from_u128(id);
    view
}

/// The straight edge `n` of a part.
pub fn edge(n: u128) -> ItemRef {
    ItemRef {
        path: Vec::new(),
        on: TopoRef {
            name: TopoName {
                step: Uuid::from_u128(n),
                kind: SubshapeKind::Edge,
                tag: NameTag::ChamferFace,
                parents: Vec::new(),
            },
            selector: RefSelector::Single,
            fingerprint: Fingerprint {
                centroid: [0.0, 5.0, 0.0],
                size: 10.0,
                geometry: GeometryKey::Line {
                    direction: [0.0, 1.0, 0.0],
                },
            },
            adjacency: Vec::new(),
        },
        alike: 1,
        beside: [None; 2],
        holes: Vec::new(),
        cut: None,
    }
}

/// The length of the edge 1 in the view `view`.
pub fn dimension(id: u128, view: u128) -> Dimension {
    Dimension {
        id: Uuid::from_u128(id),
        view: Uuid::from_u128(view),
        measures: Measures::Distance {
            from: edge(1),
            to: None,
            along: Along::Aligned,
        },
        at: [0.0, -12.0].map(finite),
        decimals: None,
        tolerance: None,
        text: None,
    }
}

pub fn note(id: u128, text: &str) -> Note {
    Note {
        id: Uuid::from_u128(id),
        at: [20.0, 60.0].map(finite),
        text: text.into(),
    }
}
