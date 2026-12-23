//! Where a new view goes on its sheet.

use drawing_workspace::place::{clear_place, Taken};

/// A landscape A4 sheet.
const A4: [f64; 2] = [297.0, 210.0];

fn view(at: [f64; 2], size: [f64; 2]) -> Taken {
    Taken { at, size }
}

#[test]
fn the_first_view_goes_to_the_middle() {
    assert_eq!(clear_place(A4, &[], [80.0, 50.0]), [148.5, 105.0]);
}

#[test]
fn a_view_goes_right_of_the_last_one_when_it_fits() {
    let first = view([60.0, 150.0], [40.0, 30.0]);
    let last = view([80.0, 90.0], [60.0, 20.0]);
    let at = clear_place(A4, &[first, last], [50.0, 40.0]);
    assert_eq!(at, [80.0 + 30.0 + 10.0 + 25.0, 90.0]);
}

#[test]
fn a_view_goes_below_the_last_one_without_room_on_its_right() {
    let last = view([200.0, 150.0], [100.0, 40.0]);
    let at = clear_place(A4, &[last], [80.0, 50.0]);
    assert_eq!(at, [200.0, 150.0 - 20.0 - 10.0 - 25.0]);
}

#[test]
fn a_view_takes_other_free_room_over_covering_a_view() {
    // Right of the last view is the border, below it the other view.
    let other = view([220.0, 60.0], [100.0, 60.0]);
    let last = view([220.0, 150.0], [100.0, 60.0]);
    let size = [80.0, 60.0];
    let at = clear_place(A4, &[other, last], size);
    for taken in [other, last] {
        let apart = (0..2)
            .any(|i| (at[i] - taken.at[i]).abs() >= (size[i] + taken.size[i]) / 2.0 + 10.0 - 1e-6);
        assert!(apart, "{at:?} is too close to {taken:?}");
    }
    assert!(at[0] - 40.0 >= 25.0 && at[0] + 40.0 <= 297.0 - 15.0);
    assert!(at[1] - 30.0 >= 15.0 && at[1] + 30.0 <= 210.0 - 15.0);
}

#[test]
fn a_view_without_free_room_goes_to_the_middle() {
    let taken = view([148.5, 105.0], [200.0, 140.0]);
    assert_eq!(clear_place(A4, &[taken], [80.0, 50.0]), [148.5, 105.0]);
    assert_eq!(clear_place(A4, &[], [400.0, 300.0]), [148.5, 105.0]);
}
