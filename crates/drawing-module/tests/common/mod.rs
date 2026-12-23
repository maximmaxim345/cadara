#![allow(dead_code)]

use drawing_module::{Direction, Finite, Paper, Scale, Sheet, Shows, Side, View};
use project::DataId;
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
