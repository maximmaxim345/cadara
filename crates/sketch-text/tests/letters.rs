//! The letters of the built in fonts: their outlines, how they stand and what a font lacks.

use sketch_text::{set, BuiltInFont, Letter, Outline, Place, Side};

/// Latin with its accents, Greek and Cyrillic, as far as `font` has them.
fn characters(font: BuiltInFont) -> impl Iterator<Item = char> {
    ('!'..='~')
        .chain('\u{a1}'..='\u{17f}')
        .chain('\u{370}'..='\u{52f}')
        .filter(move |c| set(font, &c.to_string()).missing.is_empty())
}

fn outlines(letter: &Letter) -> Vec<&Outline> {
    letter
        .areas
        .iter()
        .flat_map(|area| std::iter::once(&area.outer).chain(&area.holes))
        .collect()
}

/// The outline as short lines, `steps` for each curve.
fn polygon(outline: &Outline, steps: u32) -> Vec<Place> {
    let mut places = Vec::new();
    for edge in &outline.edges {
        match &edge.shape {
            Side::Line([a, _]) => places.push(*a),
            Side::Curve(pieces) => {
                for [a, b, c, d] in pieces {
                    for step in 0..steps {
                        let t = f64::from(step) / f64::from(steps);
                        let u = 1.0 - t;
                        places.push([0, 1].map(|i| {
                            u.powi(3) * a[i]
                                + 3.0 * u * u * t * b[i]
                                + 3.0 * u * t * t * c[i]
                                + t.powi(3) * d[i]
                        }));
                    }
                }
            }
        }
    }
    places
}

fn sides(polygon: &[Place]) -> impl Iterator<Item = [Place; 2]> + '_ {
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .map(|(a, b)| [*a, *b])
}

/// Whether the two lines cross away from their ends.
fn cross([a, b]: [Place; 2], [c, d]: [Place; 2]) -> bool {
    let side = |a: Place, b: Place, p: Place| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    side(a, b, c) * side(a, b, d) < -1e-6 && side(c, d, a) * side(c, d, b) < -1e-6
}

fn polygons_cross(a: &[Place], b: &[Place]) -> bool {
    let of = |polygon: &[Place], i: usize, pick: fn(f64, f64) -> f64| {
        polygon.iter().map(|p| p[i]).reduce(pick).unwrap_or(0.0)
    };
    let apart = (0..2).any(|i| {
        of(a, i, f64::max) < of(b, i, f64::min) || of(b, i, f64::max) < of(a, i, f64::min)
    });
    !apart && sides(a).any(|one| sides(b).any(|other| cross(one, other)))
}

fn ends(side: &Side) -> [Place; 2] {
    match side {
        Side::Line(ends) => *ends,
        Side::Curve(pieces) => [pieces[0][0], pieces[pieces.len() - 1][3]],
    }
}

#[test]
fn every_outline_is_closed_and_numbered() {
    for font in BuiltInFont::ALL {
        for c in characters(font) {
            for letter in set(font, &c.to_string()).letters {
                let mut numbers = Vec::new();
                for outline in outlines(&letter) {
                    let edges = &outline.edges;
                    for (i, edge) in edges.iter().enumerate() {
                        let next = &edges[(i + 1) % edges.len()];
                        assert_eq!(ends(&edge.shape)[1], ends(&next.shape)[0], "{font:?} {c}");
                        numbers.push(edge.number);
                    }
                }
                numbers.sort_unstable();
                numbers.dedup();
                let count: usize = outlines(&letter).iter().map(|o| o.edges.len()).sum();
                assert_eq!(numbers.len(), count, "{font:?} {c}");
            }
        }
    }
}

/// Areas may overlap, like the two of a cedilla or of a tight pair of letters, and the solids made from them join. An area can't cross itself.
#[test]
fn no_area_of_a_letter_crosses_itself() {
    let mut crossing = Vec::new();
    for font in BuiltInFont::ALL {
        for c in characters(font) {
            for area in set(font, &c.to_string())
                .letters
                .iter()
                .flat_map(|letter| &letter.areas)
            {
                let polygons: Vec<Vec<Place>> = std::iter::once(&area.outer)
                    .chain(&area.holes)
                    .map(|outline| polygon(outline, 6))
                    .collect();
                let crosses = polygons
                    .iter()
                    .enumerate()
                    .any(|(i, a)| polygons[i..].iter().any(|b| polygons_cross(a, b)));
                if crosses {
                    crossing.push((font, c));
                }
            }
        }
    }
    assert!(crossing.is_empty(), "{crossing:?}");
}

#[test]
fn a_capital_stands_on_the_line_as_high_as_the_font_says() {
    for font in BuiltInFont::ALL {
        let text = set(font, "H");
        let heights: Vec<f64> = outlines(&text.letters[0])
            .iter()
            .flat_map(|o| polygon(o, 1))
            .map(|p| p[1])
            .collect();
        assert_eq!(heights.iter().copied().fold(f64::MAX, f64::min), 0.0);
        assert_eq!(
            heights.iter().copied().fold(f64::MIN, f64::max),
            text.capital
        );
    }
}

#[test]
fn areas_of_letters_and_their_holes() {
    for (letter, holes) in [
        ("i", vec![0, 0]),
        ("8", vec![2]),
        ("B", vec![2]),
        ("T", vec![0]),
    ] {
        for font in [BuiltInFont::Sans, BuiltInFont::Serif] {
            let text = set(font, letter);
            let mut found: Vec<usize> = text.letters[0]
                .areas
                .iter()
                .map(|a| a.holes.len())
                .collect();
            found.sort_unstable();
            assert_eq!(found, holes, "{font:?} {letter}");
        }
    }
}

#[test]
fn the_middle_of_a_stencil_letter_stays_attached() {
    for letter in ('A'..='Z').chain('a'..='z').chain('0'..='9') {
        let text = set(BuiltInFont::Stencil, &letter.to_string());
        assert!(
            text.letters[0].areas.iter().all(|a| a.holes.is_empty()),
            "{letter} has a middle that falls out"
        );
    }
}

/// Whether both are the same letter, `b` moved to the right by any distance.
fn alike(a: &Letter, b: &Letter) -> bool {
    let of = |letter: &Letter| -> Vec<Place> {
        let places: Vec<_> = outlines(letter)
            .iter()
            .flat_map(|o| polygon(o, 1))
            .collect();
        let first = places[0];
        places.iter().map(|p| [p[0] - first[0], p[1]]).collect()
    };
    a.letter == b.letter && a.nth == b.nth && of(a) == of(b)
}

#[test]
fn a_letter_keeps_its_outline_when_the_ones_beside_it_change() {
    for font in BuiltInFont::ALL {
        let before = set(font, "Offit M4").letters;
        let after = set(font, "Offit M5").letters;
        assert_eq!(
            before.len(),
            7,
            "the space leaves no mark and ffi stays three letters"
        );
        for i in 0..6 {
            assert!(alike(&before[i], &after[i]));
        }
        assert_eq!((before[1].nth, before[2].nth), (0, 1));
        assert_eq!(before[..6], after[..6]);
    }
}

#[test]
fn a_letter_the_font_lacks_is_named_and_takes_no_room() {
    let text = set(BuiltInFont::Sans, "a\u{2603}b\u{2603}\n");
    assert_eq!(text.missing, ['\u{2603}']);
    assert_eq!(
        text,
        sketch_text::Line {
            missing: vec!['\u{2603}'],
            ..set(BuiltInFont::Sans, "ab")
        }
    );
    assert!(set(BuiltInFont::Sans, "").letters.is_empty());
    assert!(set(BuiltInFont::Sans, "  ").letters.is_empty());
}

#[test]
fn an_accent_belongs_to_its_letter() {
    for text in ["\u{fc}", "u\u{308}"] {
        let line = set(BuiltInFont::Sans, text);
        assert_eq!(line.letters.len(), 1, "{text:?}");
        assert_eq!(line.letters[0].areas.len(), 3);
    }
}

/// Saved texts hold no outlines, so another file would change every part with a text in that font.
#[test]
fn the_font_files_never_change() {
    let files: [(&[u8], &str); 4] = [
        (
            include_bytes!("../fonts/FiraSans-SemiBold.ttf"),
            "e7a824b027c82a39a0033419146c777f336dfa385e2f0b5f4181271d38bebfc5",
        ),
        (
            include_bytes!("../fonts/SourceSerif4-Semibold.ttf"),
            "f85c077a552a17456c5072d1c15c097de9182bbb6c5cdf4d5f1178b5c8899eae",
        ),
        (
            include_bytes!("../fonts/AllertaStencil-Regular.ttf"),
            "bc5d7a13f85c7fe8519c696461b1ac388ffe69d62e152e2d9f43c77d19f19a1f",
        ),
        (
            include_bytes!("../fonts/ShareTechMono-Regular.ttf"),
            "2f95523978a9ca14f7cc80f1c852347952d803f952ca7f4233b2f30211b61e38",
        ),
    ];
    let found = files.map(|(file, _)| blake3::hash(file).to_hex().to_string());
    assert_eq!(found, files.map(|(_, recorded)| recorded.to_owned()));
}
