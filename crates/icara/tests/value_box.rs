use icara::{ValueBox, VALUE_BOX_WIDTH};

#[test]
fn a_degree_sign_joins_the_number_it_reads() {
    let apart = ValueBox::reading("Angle", "123456789.25".to_owned(), "\u{b0}", ()).width();
    let joined = ValueBox::reading("Angle", "123456789.25\u{b0}".to_owned(), "", ()).width();
    let millimeters = ValueBox::reading("Angle", "123456789.25".to_owned(), "mm", ()).width();

    assert!(apart > VALUE_BOX_WIDTH, "wide enough to measure: {apart}");
    assert!((apart - joined).abs() < 0.01, "{apart} reads as {joined}");
    assert!(millimeters > joined, "a unit stands apart: {millimeters}");
}
