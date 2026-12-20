use workspace_kit::ui::numbers::format_significant;

#[test]
fn significant_digits_keep_small_values_and_round_large_ones() {
    assert_eq!(format_significant(4.1e-5, 6), "0.000041");
    assert_eq!(format_significant(1e-9, 6), "0.000000001");
    assert_eq!(format_significant(22_429.203_673, 6), "22429.2");
    assert_eq!(format_significant(896_570.83, 6), "896571");
}
