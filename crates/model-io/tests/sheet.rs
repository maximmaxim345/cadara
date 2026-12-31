//! Sheets as pages, and pages as PDF and DXF files.

use drawing_module::{
    Cut, Drawing, DrawingTransaction, Finite, Note, Paper, ProjectionAngle, Scale, Sheet,
    SheetChange, TitleField,
};
use model_io::page::{pdf, Line, Page, Pen, Text, TextAs};
use model_io::sheet::CutMark;
use model_io::{font, sheet};
use module::DataSection;
use std::io::Read;
use view_lines::{Curve2, Item, LineKind, Source, ViewLine};

/// An edge along `curve`.
fn edge(curve: Curve2, hidden: bool) -> ViewLine {
    ViewLine {
        curve,
        kind: LineKind::Edge,
        hidden,
        from: Source {
            solid: 0,
            item: Item::Edge(0),
        },
    }
}

/// `lines` as they lie on a sheet with the middle of their view at 100, 80.
fn placed(lines: &[ViewLine], factor: f64, hidden: bool) -> impl Iterator<Item = Line> + '_ {
    sheet::view(lines, factor, [100.0, 80.0], hidden).map(|(_, line)| line)
}

/// A drawing of one sheet of `paper`, its long side level.
fn drawing(paper: Paper, title: &[(TitleField, &str)]) -> Drawing {
    let mut sheet = Sheet::new("Sheet 1", paper, Scale::new(1, 2).unwrap());
    sheet.landscape = true;
    let id = sheet.id;
    let mut drawing = Drawing::default();
    drawing.apply(DrawingTransaction::AddSheet(sheet));
    for (field, text) in title {
        drawing.apply(DrawingTransaction::EditSheet {
            id,
            change: SheetChange::SetTitle {
                field: *field,
                text: (*text).into(),
            },
        });
    }
    drawing
}

fn framed(drawing: &Drawing) -> Page {
    sheet::Frame::of(drawing, &drawing.sheets()[0], "Bracket drawing").page()
}

/// The streams of `file`, unpacked.
fn streams(file: &[u8]) -> Vec<Vec<u8>> {
    let find = |from: usize, what: &[u8]| {
        (file[from..].windows(what.len()).position(|w| w == what)).map(|at| from + at)
    };
    let mut streams = Vec::new();
    let mut from = 0;
    while let Some(start) = find(from, b"stream\n") {
        let start = start + b"stream\n".len();
        let end = find(start, b"\nendstream").unwrap();
        let mut unpacked = Vec::new();
        let packed = flate2::read::ZlibDecoder::new(&file[start..end]).read_to_end(&mut unpacked);
        streams.push(match packed {
            Ok(_) => unpacked,
            Err(_) => file[start..end].to_vec(),
        });
        from = end + b"\nendstream".len();
    }
    streams
}

/// The operators of the only page of `file`.
fn operators(file: &[u8]) -> Vec<String> {
    let page = String::from_utf8_lossy(&streams(file)[0]).into_owned();
    page.lines().map(str::to_owned).collect()
}

fn numbers(line: &str) -> Vec<f64> {
    (line.split_whitespace())
        .filter_map(|word| word.parse().ok())
        .collect()
}

/// The words of `file` as a program searching it reads them, through the letters it says its
/// numbers stand for.
fn searched(file: &[u8]) -> Vec<String> {
    let streams = streams(file);
    let map = String::from_utf8(streams.last().unwrap().clone()).unwrap();
    let mut letters = std::collections::HashMap::new();
    for line in map.lines() {
        let codes: Vec<_> = (line
            .split(['<', '>'])
            .filter(|code| !code.trim().is_empty()))
        .collect();
        if let (true, [number, letter]) = (line.starts_with('<'), codes.as_slice()) {
            let units: Vec<u16> = (letter.as_bytes().chunks(4))
                .map(|unit| u16::from_str_radix(std::str::from_utf8(unit).unwrap(), 16).unwrap())
                .collect();
            let number = u16::from_str_radix(number, 16).unwrap();
            letters.insert(number, String::from_utf16(&units).unwrap());
        }
    }
    let page = &streams[0];
    let mut words = Vec::new();
    let mut from = 0;
    while let Some(end) = page[from..].windows(3).position(|w| w == b" Tj") {
        let shown = &page[from..from + end];
        let start = shown.iter().rposition(|byte| *byte == b'\n').unwrap_or(0);
        words.push(
            read(&shown[start..])
                .iter()
                .map(|number| letters[number].as_str())
                .collect(),
        );
        from += end + 3;
    }
    words
}

/// The numbers of a PDF string, two bytes each.
fn read(string: &[u8]) -> Vec<u16> {
    let string = string.trim_ascii();
    let bytes: Vec<u8> = if let Some(hex) = string.strip_prefix(b"<") {
        (hex.strip_suffix(b">").unwrap().chunks(2))
            .map(|two| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap())
            .collect()
    } else {
        let mut bytes = Vec::new();
        let mut rest = string[1..string.len() - 1].iter();
        while let Some(byte) = rest.next() {
            bytes.push(match byte {
                b'\\' => match rest.next().unwrap() {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'b' => 8,
                    b'f' => 12,
                    first @ b'0'..=b'7' => {
                        // The writer gives each number three digits.
                        let more = [*first, *rest.next().unwrap(), *rest.next().unwrap()];
                        more.iter().fold(0, |byte, digit| byte * 8 + (digit - b'0'))
                    }
                    other => *other,
                },
                other => *other,
            });
        }
        bytes
    };
    bytes
        .chunks(2)
        .map(|two| u16::from_be_bytes([two[0], two[1]]))
        .collect()
}

#[test]
fn an_edge_of_100_mm_at_1_to_2_is_50_mm_in_the_pdf() {
    let lines = [edge(Curve2::Line([[-20.0, 0.0], [80.0, 0.0]]), false)];
    let drawing = drawing(Paper::A4, &[]);
    let mut page = sheet::blank(&drawing.sheets()[0]);
    let half = Scale::new(1, 2).unwrap().factor();
    page.lines.extend(placed(&lines, half, false));
    let file = pdf(&[page], "Bracket").unwrap();

    let text = String::from_utf8_lossy(&file).into_owned();
    let (_, paper) = text.split_once("/MediaBox [").unwrap();
    let paper = numbers(paper.split_once(']').unwrap().0);
    for (side, points) in [297.0, 210.0].into_iter().zip(&paper[2..]) {
        assert!((points * 25.4 / 72.0 - side).abs() < 1e-4, "{paper:?}");
    }
    let page = operators(&file);
    let unit = numbers(page.iter().find(|line| line.ends_with(" cm")).unwrap());
    let from = numbers(page.iter().find(|line| line.ends_with(" m")).unwrap());
    let to = numbers(page.iter().find(|line| line.ends_with(" l")).unwrap());
    assert!((unit[0] * 25.4 / 72.0 - 1.0).abs() < 1e-6, "{unit:?}");
    assert_eq!((from, to), (vec![75.0, 80.0], vec![125.0, 80.0]));
}

#[test]
fn pens_are_as_wide_as_the_paper_asks_for() {
    let line = |hidden, y| edge(Curve2::Line([[0.0, y], [50.0, y]]), hidden);
    let lines = [line(false, 0.0), line(true, 10.0)];
    for (paper, thick, thin, codes) in [
        (Paper::A3, "0.5 w", "0.25 w", ["50", "25"]),
        (Paper::AnsiB, "0.5 w", "0.25 w", ["50", "25"]),
        (Paper::A2, "0.7 w", "0.35 w", ["70", "35"]),
    ] {
        let drawing = drawing(paper, &[]);
        let mut page = sheet::blank(&drawing.sheets()[0]);
        page.lines.extend(placed(&lines, 1.0, true));
        let operators = operators(&pdf(std::slice::from_ref(&page), "Bracket").unwrap());
        let widths: Vec<_> = operators
            .iter()
            .filter(|line| line.ends_with(" w"))
            .collect();
        assert_eq!(widths, [thin, thick], "{paper:?}");
        assert!(operators.contains(&"[3 1] 0 d".to_owned()), "{operators:?}");

        let file = page.dxf(TextAs::Text).unwrap();
        for (layer, code) in ["VISIBLE", "HIDDEN"].into_iter().zip(codes) {
            let (_, record) = file
                .split_once(&format!("AcDbLayerTableRecord\n  2\n{layer}\n"))
                .unwrap();
            let record = record.split_once("\n  0\n").unwrap().0;
            assert!(record.ends_with(&format!("370\n{code}")), "{record}");
        }
    }
}

/// Points along the curves of `operators`, which draw one line.
fn drawn_points(operators: &[String]) -> Vec<[f64; 2]> {
    let mut from = numbers(operators.iter().find(|line| line.ends_with(" m")).unwrap());
    let mut points = Vec::new();
    for line in operators.iter().filter(|line| line.ends_with(" c")) {
        let ends = numbers(line);
        for step in 0..=10 {
            let t = f64::from(step) / 10.0;
            let u = 1.0 - t;
            points.push([0, 1].map(|axis| {
                u * u * u * from[axis]
                    + 3.0 * u * u * t * ends[axis]
                    + 3.0 * u * t * t * ends[2 + axis]
                    + t * t * t * ends[4 + axis]
            }));
        }
        from = ends[4..].to_vec();
    }
    assert!(!points.is_empty());
    points
}

#[test]
fn a_circle_in_the_pdf_is_round_and_closed() {
    let circle = Curve2::Arc {
        center: [0.0, 0.0],
        radius: 40.0,
        start: 0.0,
        sweep: std::f64::consts::TAU,
    };
    let drawing = drawing(Paper::A4, &[]);
    let mut page = sheet::blank(&drawing.sheets()[0]);
    // The middle of a view is that of its box, which is exact for straight lines.
    let across = edge(Curve2::Line([[-50.0, -50.0], [50.0, 50.0]]), false);
    let lines = [edge(circle, false), across];
    page.lines.extend(placed(&lines, 1.0, false));
    let operators = operators(&pdf(&[page], "Bracket").unwrap());
    for at in drawn_points(&operators) {
        let radius = (at[0] - 100.0).hypot(at[1] - 80.0);
        assert!((radius - 40.0).abs() < 1e-3, "{radius}");
    }
    assert!(operators.contains(&"h".to_owned()));
}

#[test]
fn an_ellipse_in_the_pdf_has_its_axes() {
    let turn = 0.4_f64;
    let ellipse = Curve2::Ellipse {
        center: [100.0, 80.0],
        major: [40.0 * turn.cos(), 40.0 * turn.sin()],
        ratio: 0.3,
        start: 0.0,
        sweep: std::f64::consts::TAU,
    };
    let mut page = sheet::blank(&drawing(Paper::A4, &[]).sheets()[0]);
    page.lines.push(Line {
        pen: Pen::Visible,
        curve: ellipse,
    });
    let points = drawn_points(&operators(&pdf(&[page], "Bracket").unwrap()));
    for at in &points {
        let [x, y] = [at[0] - 100.0, at[1] - 80.0];
        let along = x.mul_add(turn.cos(), y * turn.sin()) / 40.0;
        let across = y.mul_add(turn.cos(), -x * turn.sin()) / 12.0;
        assert!((along.hypot(across) - 1.0).abs() < 1e-3, "{at:?}");
    }
    let far = |at: &[f64; 2]| (at[0] - 100.0).hypot(at[1] - 80.0);
    assert!(points.iter().any(|at| (far(at) - 40.0).abs() < 1e-3));
    assert!(points.iter().any(|at| (far(at) - 12.0).abs() < 1e-3));
}

#[test]
fn letters_the_font_lacks_are_not_read_back_as_others() {
    let title = [(TitleField::Title, "A 漢字")];
    let file = pdf(&[framed(&drawing(Paper::A4, &title))], "Bracket").unwrap();
    let words = searched(&file);
    assert!(words.iter().any(|w| w == "A \u{FFFD}\u{FFFD}"), "{words:?}");
}

#[test]
fn the_text_of_a_pdf_can_be_searched_in_german_and_polish() {
    let drawing = drawing(
        Paper::A4,
        &[
            (TitleField::Title, "Prüfstück, groß"),
            (TitleField::Material, "Stal nierdzewna, żółć"),
            // An accent typed after its letter, as macOS hands it over.
            (TitleField::Author, "Zoe\u{308}"),
        ],
    );
    let file = pdf(&[framed(&drawing)], "Bracket").unwrap();
    let words = searched(&file);
    for expected in [
        "Prüfstück, groß",
        "Stal nierdzewna, żółć",
        "Zoë",
        "1:2",
        "1/1",
        "A4",
    ] {
        assert!(
            words.iter().any(|w| w == expected),
            "{expected} in {words:?}"
        );
    }
}

#[test]
fn the_same_text_in_a_dxf_file_is_plain_ascii() {
    let title = [(TitleField::Title, "Prüfstück 漢 100%% ^")];
    let file = framed(&drawing(Paper::A4, &title))
        .dxf(TextAs::Text)
        .unwrap();
    assert!(file.is_ascii());
    assert!(
        file.contains("\nPr\\U+00FCfst\\U+00FCck \\U+6F22 100%%%%%% ^ \n"),
        "{file}"
    );
    let lines = framed(&drawing(Paper::A4, &title))
        .dxf(TextAs::Lines)
        .unwrap();
    assert!(
        !lines.contains("\nTEXT\n  5\n"),
        "no letters are left as text"
    );
    assert!(lines.matches("LWPOLYLINE").count() > 100);
}

#[test]
fn an_empty_title_is_the_name_of_the_document() {
    let words = |drawing: &Drawing| -> Vec<String> {
        (framed(drawing).texts.iter())
            .map(|text| text.words().to_owned())
            .collect()
    };
    assert!(words(&drawing(Paper::A4, &[])).contains(&"Bracket drawing".to_owned()));
    let named = words(&drawing(Paper::A4, &[(TitleField::Title, "Holder")]));
    assert!(named.contains(&"Holder".to_owned()), "{named:?}");
    assert!(!named.contains(&"Bracket drawing".to_owned()), "{named:?}");
}

#[test]
fn everything_in_the_title_block_stays_inside_its_cells() {
    let long =
        "A very long text that no cell of a title block has room for, whatever its height is";
    let every = [
        TitleField::Title,
        TitleField::Number,
        TitleField::Author,
        TitleField::Date,
        TitleField::Material,
    ];
    let papers = [
        Paper::A4,
        Paper::A0,
        Paper::AnsiA,
        Paper::Custom {
            width: 100.0.try_into().unwrap(),
            height: 100.0.try_into().unwrap(),
        },
    ];
    for paper in papers {
        for landscape in [false, true] {
            let mut drawing = drawing(paper, &every.map(|field| (field, long)));
            let id = drawing.sheets()[0].id;
            drawing.apply(DrawingTransaction::EditSheet {
                id,
                change: SheetChange::SetLandscape(landscape),
            });
            let sheet = &drawing.sheets()[0];
            let (block, border) = (sheet.title_block(), sheet.border());
            assert!(border.grown(1e-9).holds(&block), "{paper:?}");
            let page = framed(&drawing);
            // The lines that go up through the row the text stands in, each a side of a cell.
            let sides: Vec<_> = (page.lines.iter())
                .filter_map(|line| match line.curve {
                    Curve2::Line([a, b]) if line.pen == Pen::Block && a[0] == b[0] => Some((a, b)),
                    _ => None,
                })
                .collect();
            let inside = |at: [f64; 2]| {
                block.low[0] < at[0] && at[0] < block.high[0] && at[1] > block.low[1]
            };
            let texts: Vec<_> = page.texts.iter().filter(|text| inside(text.at)).collect();
            assert!(texts.len() >= 14, "{paper:?} has {} texts", texts.len());
            for text in texts {
                let end = text.at[0] + font::width(text.words(), text.height);
                assert!(end < block.high[0], "{} on {paper:?}", text.words());
                assert!(text.at[1] + text.height < block.high[1]);
                for (a, b) in &sides {
                    let crosses = text.at[0] < a[0] && a[0] < end;
                    let level = a[1].min(b[1]) < text.at[1] && text.at[1] < a[1].max(b[1]);
                    assert!(!(crosses && level), "{} on {paper:?}", text.words());
                }
            }
        }
    }
}

#[test]
fn the_projection_symbol_has_its_circles_where_the_view_from_the_left_lies() {
    for (angle, right) in [
        (ProjectionAngle::First, true),
        (ProjectionAngle::Third, false),
    ] {
        let mut drawing = drawing(Paper::A4, &[]);
        drawing.apply(DrawingTransaction::SetAngle(angle));
        let page = framed(&drawing);
        let circle = page.lines.iter().find_map(|line| match line.curve {
            Curve2::Arc { center, .. } => Some(center[0]),
            _ => None,
        });
        // The cone is the only shape of the block with sides that are neither level nor upright.
        let slanted: Vec<_> = (page.lines.iter())
            .filter_map(|line| match line.curve {
                Curve2::Line([a, b]) if a[0] != b[0] && a[1] != b[1] => Some([a, b]),
                _ => None,
            })
            .collect();
        assert_eq!(slanted.len(), 2);
        let cone = slanted[0][0][0].midpoint(slanted[0][1][0]);
        assert_eq!(circle.unwrap() > cone, right, "{angle:?}");
        // Both circles show, so they are seen from the small end, which faces left.
        let [a, b] = slanted[0];
        let (left, other) = if a[0] < b[0] { (a, b) } else { (b, a) };
        let middle = (slanted.iter().flatten()).map(|at| at[1]).sum::<f64>() / 4.0;
        assert!((left[1] - middle).abs() < (other[1] - middle).abs());
    }
}

#[test]
fn a_line_that_lies_nowhere_makes_no_file() {
    let lost = edge(Curve2::Line([[0.0, 0.0], [f64::NAN, 1.0]]), false);
    let mut page = sheet::blank(&drawing(Paper::A4, &[]).sheets()[0]);
    page.lines.extend(placed(&[lost], 1.0, false));
    assert!(pdf(std::slice::from_ref(&page), "Bracket").is_err());
    assert!(page.dxf(TextAs::Text).is_err());
}

#[test]
fn a_text_of_a_million_letters_is_cut_like_any_other() {
    let long = "wide words ".repeat(100_000);
    let title = [(TitleField::Title, &*long), (TitleField::Material, &*long)];
    let page = framed(&drawing(Paper::A4, &title));
    let cut: Vec<_> = (page.texts.iter())
        .filter(|text| text.words().starts_with("wide"))
        .collect();
    // Two lines of the title, right of the material.
    assert_eq!(cut.len(), 3);
    for text in &cut {
        let room = if text.at[0] > 167.0 { 63.0 } else { 57.0 };
        let width = font::width(text.words(), text.height);
        assert!((room - 15.0..=room).contains(&width), "{}", text.words());
    }
    assert_eq!(cut.iter().filter(|t| t.words().ends_with('…')).count(), 2);
}

#[test]
fn only_a_view_with_another_scale_says_it_below() {
    let scale = |paper, model| Scale::new(paper, model).unwrap();
    let below = |own| sheet::label_below(None, own, scale(1, 2), [60.0, 40.0]);
    assert_eq!(below(scale(1, 2)), None);
    assert_eq!(below(scale(2, 4)), None, "the same in other numbers");
    let text = below(scale(1, 5)).unwrap();
    assert_eq!(text.words(), "1:5");
    let width = font::width("1:5", text.height);
    assert!((text.at[0] + width / 2.0).abs() < 1e-9, "in the middle");
    assert!(text.at[1] + text.height < -20.0, "clear of the view");
}

#[test]
fn arrows_and_turned_numbers_reach_both_files() {
    let mut page = sheet::blank(&drawing(Paper::A4, &[]).sheets()[0]);
    page.arrows
        .push((Pen::Dimension, [[50.0, 60.0], [53.0, 60.5], [53.0, 59.5]]));
    let number = Text::new([80.0, 70.0], 3.5, "Ø6");
    let turn = std::f64::consts::FRAC_PI_2;
    page.texts.push(number.turned(turn, Pen::Dimension));

    let file = pdf(std::slice::from_ref(&page), "Bracket").unwrap();
    assert_eq!(searched(&file), ["Ø6"]);
    let operators = operators(&file);
    let filled = operators.iter().position(|line| line == "f").unwrap();
    let corners: Vec<_> = operators[filled - 3..filled]
        .iter()
        .map(|line| numbers(line))
        .collect();
    assert_eq!(corners, [[50.0, 60.0], [53.0, 60.5], [53.0, 59.5]]);
    let placed = operators.iter().find(|line| line.ends_with(" Tm")).unwrap();
    for (found, expected) in numbers(placed)
        .iter()
        .zip([0.0, 1.0, -1.0, 0.0, 80.0, 70.0])
    {
        assert!((found - expected).abs() < 1e-6, "{placed}");
    }

    let file = page.dxf(TextAs::Text).unwrap();
    assert_eq!(file.matches("\nSOLID\n").count(), 1);
    let text = file.split("\nTEXT\n").last().unwrap();
    assert!(text.contains("\\U+00D86"), "{text}");
    assert!(text.contains("\n 50\n90"), "{text}");
    page.arrows[0].1[1][0] = f64::NAN;
    assert!(pdf(std::slice::from_ref(&page), "Bracket").is_err());
    assert!(page.dxf(TextAs::Text).is_err());
}

#[test]
fn whole_circles_get_a_center_mark_and_rounded_corners_none() {
    let arc = |center: [f64; 2], radius: f64, sweep: f64, hidden: bool| {
        let curve = Curve2::Arc {
            center,
            radius,
            start: 0.0,
            sweep,
        };
        edge(curve, hidden)
    };
    let whole = std::f64::consts::TAU;
    let lines = [
        edge(Curve2::Line([[-50.0, -40.0], [50.0, 40.0]]), false),
        // A hole with a wider one around it, in two halves.
        arc([10.0, 0.0], 5.0, whole, false),
        arc([10.0, 0.0], 8.0, whole / 2.0, false),
        arc([10.0, 0.0], 8.0, whole / 2.0, false),
        arc([40.0, 30.0], 10.0, whole / 4.0, false),
        arc([-30.0, 0.0], 2.0, whole, true),
    ];
    let marks = |hidden| {
        let marks = sheet::centers(&lines, 0.5, [100.0, 80.0], hidden);
        assert!(marks.iter().all(|line| line.pen == Pen::Center));
        marks
    };
    let reach = |marks: &[Line]| {
        let points = marks.iter().flat_map(|line| line.curve.points(0.1));
        points.map(|[x, _]| x).fold(f64::NEG_INFINITY, f64::max)
    };
    let shown = marks(false);
    assert_eq!(shown.len(), 6, "a cross and four lines");
    // The outer circle has a radius of 4 mm on paper around 105, and its mark passes it by 2.
    assert!((reach(&shown) - 111.0).abs() < 1e-9);
    assert_eq!(marks(true).len(), 8, "a small circle gets one cross");
}

#[test]
fn the_lines_of_a_note_stand_below_each_other() {
    let note = Note {
        id: uuid::Uuid::from_u128(1),
        at: [0.0, 0.0].map(|at| at.try_into().unwrap()),
        text: "Deburr all edges\n\nPart is symmetric".into(),
    };
    let texts = sheet::note(&note, [20.0, 100.0]);
    let words: Vec<_> = texts.iter().map(Text::words).collect();
    assert_eq!(words, ["Deburr all edges", "Part is symmetric"]);
    assert_eq!(texts[0].at, [20.0, 100.0]);
    assert_eq!(texts[1].at, [20.0, 88.0], "the empty line keeps its room");
}

#[test]
fn trails_are_thin_chain_lines_on_a_layer_of_their_own() {
    let along = |y| Curve2::Line([[0.0, y], [50.0, y]]);
    let trail = |hidden| ViewLine {
        kind: LineKind::Trail,
        ..edge(along(10.0), hidden)
    };
    let drawing = drawing(Paper::A4, &[]);
    let page = |lines: &[ViewLine]| {
        let mut page = sheet::blank(&drawing.sheets()[0]);
        page.lines.extend(placed(lines, 1.0, true));
        page
    };
    let edges = edge(along(0.0), false);
    let with = page(&[edges.clone(), trail(false)]);
    let operators = operators(&pdf(std::slice::from_ref(&with), "Bracket").unwrap());
    let dashes = operators.iter().position(|line| line == "[6 1 1 1] 0 d");
    assert!(dashes.is_some(), "{operators:?}");
    assert!(operators.contains(&"0.25 w".to_owned()), "{operators:?}");

    let file = with.dxf(TextAs::Text).unwrap();
    assert!(
        file.contains("AcDbLayerTableRecord\n  2\nTRAIL\n"),
        "{file}"
    );
    let (_, line_type) = file
        .split_once("AcDbLinetypeTableRecord\n  2\nCHAIN\n")
        .unwrap();
    let line_type = line_type.split_once("\n  0\n").unwrap().0;
    let lengths: Vec<f64> = (line_type.split("\n 49\n").skip(1))
        .map(|rest| rest.lines().next().unwrap().trim().parse().unwrap())
        .collect();
    assert_eq!(lengths, [6.0, -1.0, 1.0, -1.0]);

    // One behind material is left out, so the file is the one without it.
    let without = page(std::slice::from_ref(&edges))
        .dxf(TextAs::Text)
        .unwrap();
    assert!(!without.contains("CHAIN") && !without.contains("TRAIL"));
    let behind = page(&[edges, trail(true)]);
    assert_eq!(behind.dxf(TextAs::Text).unwrap(), without);
}

#[test]
fn the_projection_budget_counts_hidden_segments_and_is_shared_between_views() {
    let curve = |count: usize| Curve2::Polyline(vec![[1., 2.]; count + 1]);
    let lines = [edge(curve(7_500), false), edge(curve(2_500), true)];
    let mut left = 20_000;
    for _ in 0..2 {
        assert_eq!(
            sheet::seen_bounded(&lines, &mut left),
            Some(sheet::seen(&lines))
        );
    }
    assert_eq!(left, 0);
    assert_eq!(sheet::seen_bounded(&lines, &mut left), None);
    let mut short = 9_999;
    assert_eq!(sheet::seen_bounded(&lines, &mut short), None);
    assert_eq!(short, 9_999);
    let arc = Curve2::Arc {
        center: [0.; 2],
        radius: f64::MAX,
        start: 0.,
        sweep: std::f64::consts::TAU,
    };
    assert_eq!(sheet::seen_bounded(&[edge(arc, false)], &mut short), None);
}

#[test]
fn axes_pass_what_is_around_them_and_join_in_line() {
    let axis = |from: [f64; 2], to: [f64; 2]| ViewLine {
        kind: LineKind::Axis,
        ..edge(Curve2::Line([from, to]), false)
    };
    let edges = [
        edge(Curve2::Line([[0.0, 0.0], [100.0, 0.0]]), false),
        edge(Curve2::Line([[0.0, 40.0], [100.0, 40.0]]), false),
    ];
    // A bolt in its hole, the same hole behind it, a hole in line farther up and one beside them.
    let mut lines = edges.to_vec();
    lines.extend([
        axis([20.0, 0.0], [20.0, 10.0]),
        axis([20.0, 10.0], [20.0, 0.0]),
        axis([20.0, 12.0], [20.0, 4.0]),
        axis([20.0, 40.0], [20.0, 30.0]),
        axis([80.0, 0.0], [80.0, 40.0]),
    ]);
    let ends: Vec<_> = sheet::axes(&lines, 0.5, [100.0, 80.0])
        .into_iter()
        .map(|line| {
            assert_eq!(line.pen, Pen::Axis);
            let Curve2::Line(ends) = line.curve else {
                panic!("an axis is straight: {:?}", line.curve)
            };
            ends.map(|end| end.map(|at| (at * 1e6).round() / 1e6))
        })
        .collect();
    let upright = |x: f64, from: f64, to: f64| [[x, from], [x, to]];
    assert_eq!(
        ends,
        [
            upright(85.0, 68.0, 78.0),
            upright(85.0, 83.0, 92.0),
            upright(115.0, 68.0, 92.0),
        ]
    );
    // They change neither the box of the view nor its own lines.
    assert_eq!(sheet::seen(&lines), sheet::seen(&edges));
    assert_eq!(placed(&lines, 0.5, true).count(), 2);

    let drawing = drawing(Paper::A4, &[]);
    let mut page = sheet::blank(&drawing.sheets()[0]);
    page.lines.extend(sheet::axes(&lines, 0.5, [100.0, 80.0]));
    let file = page.dxf(TextAs::Text).unwrap();
    assert!(file.contains("AcDbLayerTableRecord\n  2\nAXIS\n"));
    assert!(file.contains("AcDbLinetypeTableRecord\n  2\nCHAIN\n"));
    let operators = operators(&pdf(std::slice::from_ref(&page), "Bracket").unwrap());
    assert!(
        operators.contains(&"[6 1 1 1] 0 d".to_owned()),
        "{operators:?}"
    );
}

#[test]
fn a_section_has_its_letters_below_with_the_scale_when_it_is_another() {
    let scale = |paper, model| Scale::new(paper, model).unwrap();
    let below = |own| sheet::label_below(Some("B"), own, scale(1, 2), [60.0, 40.0]).unwrap();
    assert_eq!(below(scale(1, 2)).words(), "B-B");
    assert_eq!(below(scale(2, 1)).words(), "B-B (2:1)");
    assert!(below(scale(1, 2)).at[1] + below(scale(1, 2)).height < -20.0);
}

#[test]
fn the_line_of_a_section_passes_its_view_with_arrows_the_way_it_looks() {
    let at = |x: f64, y: f64| [x, y].map(|at| Finite::try_from(at).unwrap());
    // Upright through x 30 of the model, whose middle lies at 20, 10, on a view at half scale.
    let mut cut = Cut::along([at(30.0, 0.0), at(30.0, 5.0)]);
    let mark = |cut: &Cut| CutMark::of("A", cut, [20.0, 10.0], 0.5, [60.0, 40.0]).unwrap();
    let left = mark(&cut);
    let ends = |mark: &CutMark| {
        let line = mark.lines.iter().find(|line| line.pen == Pen::Cut).unwrap();
        let points = line.curve.points(0.1);
        [points[0], *points.last().unwrap()]
    };
    // 8 mm of paper past the view on both sides, however short the line is.
    assert_eq!(ends(&left), [[5.0, -28.0], [5.0, 28.0]]);
    assert_eq!(left.arrows.len(), 2);
    assert!(
        left.arrows.iter().all(|[tip, ..]| tip[0] < 5.0),
        "to the left"
    );
    let letters: Vec<_> = left.letters.iter().map(Text::words).collect();
    assert_eq!(letters, ["A", "A"]);
    cut.flipped = true;
    let right = mark(&cut);
    assert_eq!(ends(&right), ends(&left));
    assert!(right.arrows.iter().all(|[tip, ..]| tip[0] > 5.0));

    let nowhere = Cut::along([at(3.0, 3.0); 2]);
    assert!(CutMark::of("A", &nowhere, [0.0; 2], 1.0, [60.0, 40.0]).is_none());
}

#[test]
fn hatching_is_thin_and_on_a_layer_of_its_own_and_not_in_the_file_of_a_view() {
    let hatch = ViewLine {
        kind: LineKind::Hatch,
        ..edge(Curve2::Line([[0.0, 0.0], [10.0, 10.0]]), false)
    };
    let around = edge(Curve2::Line([[0.0, 0.0], [10.0, 0.0]]), false);
    let lines = [hatch, around];
    let mut page = sheet::blank(&drawing(Paper::A4, &[]).sheets()[0]);
    page.lines.extend(placed(&lines, 1.0, false));
    let width = |pen: Pen| pen.width([297.0, 210.0]);
    assert!(width(Pen::Hatch) < width(Pen::Visible));
    assert!(page.dxf(TextAs::Text).unwrap().contains("\nHATCH\n"));
    let file = |lines: &[ViewLine]| {
        let view = model_io::view::ViewDrawing::of(lines);
        view.dxf(true).unwrap()
    };
    assert_eq!(file(&lines), file(&lines[1..]), "only the outline");
}

#[test]
fn literal_codes_and_letters_stay_distinct_in_dxf_text() {
    let mut page = sheet::blank(&drawing(Paper::A4, &[]).sheets()[0]);
    for (x, words) in [(10., "Ø"), (50., r"\U+00D8"), (90., r"C:\Parts\Up")] {
        page.texts
            .push(Text::new([x, 70.], 3.5, words).turned(0., Pen::Dimension));
    }
    let file = page.dxf(TextAs::Text).unwrap();
    let decoded: Vec<_> = file
        .split("\nENTITIES\n")
        .nth(1)
        .unwrap()
        .split("\nTEXT\n")
        .skip(1)
        .map(|entity| {
            let (_, word) = entity.split_once("\n  1\n").unwrap();
            let mut rest = word.lines().next().unwrap();
            let mut out = String::new();
            while let Some((before, code)) = rest.split_once(r"\U+") {
                out.push_str(before);
                out.push(char::from_u32(u32::from_str_radix(&code[..4], 16).unwrap()).unwrap());
                rest = &code[4..];
            }
            out + rest
        })
        .collect();
    assert_eq!(decoded, ["Ø", r"\U+00D8", r"C:\Parts\Up"]);
    assert!(file.contains(r"C:\Parts\Up"), "a path stays readable");
}
