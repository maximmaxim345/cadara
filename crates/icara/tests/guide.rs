//! The text of a guide with the controls it names.

use icara::GuidePiece::{Control, Words};

#[test]
fn a_label_in_brackets_names_a_control() {
    assert_eq!(
        icara::guide_pieces("Click [Rect], then [Sketch on it]."),
        [
            Words("Click "),
            Control("Rect"),
            Words(", then "),
            Control("Sketch on it"),
            Words("."),
        ]
    );
    assert_eq!(icara::guide_pieces("[Skip]"), [Control("Skip")]);
    assert_eq!(
        icara::guide_pieces("An open [ stays"),
        [Words("An open [ stays")]
    );
    assert_eq!(icara::guide_pieces(""), []);
}
