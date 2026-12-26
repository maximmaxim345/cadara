//! The made up language that shows where a longer text is cut off, and which text is no text of
//! the catalog.

use crate::file::add_words;
use crate::Piece;

/// Around each text. One without the second is cut off.
const MARKS: [&str; 2] = ["\u{2039}", "\u{203a}"];

/// `english` with accents and every vowel twice, which is longer by about 40 percent.
pub fn made_from(english: &[Piece]) -> Vec<Piece> {
    let mut pieces = vec![Piece::Words(MARKS[0].to_owned())];
    for piece in stretched(english) {
        match piece {
            Piece::Words(words) => add_words(&mut pieces, &words),
            piece => pieces.push(piece),
        }
    }
    add_words(&mut pieces, MARKS[1]);
    pieces
}

fn stretched(pieces: &[Piece]) -> Vec<Piece> {
    let stretch = |piece: &Piece| match piece {
        Piece::Words(words) => Piece::Words(words.chars().flat_map(letters).collect()),
        Piece::Choice { gap, forms, other } => Piece::Choice {
            gap: gap.clone(),
            forms: (forms.iter())
                .map(|(form, words)| (*form, stretched(words)))
                .collect(),
            other: stretched(other),
        },
        Piece::Gap(_) | Piece::Named(_) => piece.clone(),
    };
    pieces.iter().map(stretch).collect()
}

fn letters(letter: char) -> impl Iterator<Item = char> {
    let (accented, times) = match letter {
        'a' => ('å', 2),
        'e' => ('é', 2),
        'i' => ('ï', 2),
        'o' => ('ö', 2),
        'u' => ('ü', 2),
        'A' => ('Å', 2),
        'E' => ('É', 2),
        'I' => ('Ï', 2),
        'O' => ('Ö', 2),
        'U' => ('Ü', 2),
        'c' => ('ç', 1),
        'n' => ('ñ', 1),
        's' => ('š', 1),
        'y' => ('ý', 1),
        'z' => ('ž', 1),
        'C' => ('Ç', 1),
        'N' => ('Ñ', 1),
        'S' => ('Š', 1),
        'Y' => ('Ý', 1),
        'Z' => ('Ž', 1),
        other => (other, 1),
    };
    std::iter::repeat_n(accented, times)
}
