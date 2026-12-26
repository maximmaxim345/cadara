//! Small font files that ask for hours of work: each is refused, or the letter left out, in a moment.

use sketch_text::{FontError, Line, OwnFont, FIRA_SANS_SEMIBOLD};
use std::collections::BTreeMap;
use std::sync::mpsc::channel;
use std::time::Duration;

/// Far more than any of them takes, on a busy machine without optimization too.
const LIMIT: Duration = Duration::from_secs(20);
/// Letters of the fonts built here, in the order of the alphabet from 1 on.
const LETTERS: u16 = 26;

type Tables = BTreeMap<[u8; 4], Vec<u8>>;

/// The tables of a whole font, to swap some of them.
fn tables() -> Tables {
    let font = FIRA_SANS_SEMIBOLD;
    let word = |at: usize| {
        let four = font[at..at + 4].try_into().expect("four bytes");
        u32::from_be_bytes(four) as usize
    };
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let mut tables: Tables = (0..count)
        .map(|n| 12 + 16 * n)
        .map(|at| {
            let tag = font[at..at + 4].try_into().expect("four bytes");
            let data = &font[word(at + 8)..word(at + 8) + word(at + 12)];
            (tag, data.to_vec())
        })
        .collect();
    for rules in [b"GSUB", b"GPOS", b"GDEF"] {
        tables.remove(rules);
    }
    tables.insert(*b"cmap", letters_from(0x41, 0x5a, 1));
    tables
}

/// A `cmap` giving the characters from `first` to `last` the letters from `glyph` on.
fn letters_from(first: u32, last: u32, glyph: u32) -> Vec<u8> {
    let mut table = shorts(&[0, 1, 3, 10, 0, 12, 12, 0, 0, 28, 0, 0, 0, 1]);
    for number in [first, last, glyph] {
        table.extend(number.to_be_bytes());
    }
    table
}

fn shorts(numbers: &[u16]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
}

fn short(number: usize) -> u16 {
    u16::try_from(number).expect("the table is small")
}

fn file(tables: &Tables) -> Vec<u8> {
    let mut font = vec![0, 1, 0, 0];
    font.extend(shorts(&[short(tables.len()), 0, 0, 0]));
    let mut data = Vec::new();
    for (tag, table) in tables {
        font.extend(tag);
        font.extend([0; 4]);
        for number in [12 + 16 * tables.len() + data.len(), table.len()] {
            font.extend(u32::try_from(number).expect("it is small").to_be_bytes());
        }
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    font.extend(data);
    font
}

/// A font whose letters are `drawn`, the rest empty.
fn drawn(drawn: &[(char, Vec<u8>)]) -> Vec<u8> {
    let mut tables = tables();
    let mut glyf = Vec::new();
    let mut loca = vec![0; 4];
    let count = u16::from_be_bytes([tables[b"maxp"][4], tables[b"maxp"][5]]);
    for n in 0..count {
        if let Some((_, letter)) = drawn.iter().find(|(c, _)| glyph(*c) == n) {
            glyf.extend(letter);
            glyf.resize(glyf.len().next_multiple_of(4), 0);
        }
        loca.extend(u32::try_from(glyf.len()).expect("small").to_be_bytes());
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    // Places in `loca` take four bytes.
    tables.get_mut(b"head").expect("it has one")[51] = 1;
    file(&tables)
}

fn glyph(letter: char) -> u16 {
    short(letter as usize) - 0x40
}

/// A box.
fn plain() -> Vec<u8> {
    let mut letter = shorts(&[1, 0, 0, 500, 700, 3, 0]);
    letter.extend([1; 4]);
    let back = |n: i16| n.cast_unsigned();
    letter.extend(shorts(&[0, 0, 500, 0, 0, 700, back(-500), 0]));
    letter
}

/// A letter made of `count` copies of another.
fn copies(of: char, count: usize) -> Vec<u8> {
    let mut letter = shorts(&[u16::MAX, 0, 0, 500, 700]);
    for n in 1..=count {
        let has_more = if n == count { 0 } else { 0x20 };
        letter.extend(shorts(&[2 | has_more, glyph(of), 0]));
    }
    letter
}

fn soon<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = channel();
    std::thread::spawn(move || done.send(work()));
    result.recv_timeout(LIMIT).expect("it takes a moment")
}

fn read(font: Vec<u8>) -> Result<OwnFont, FontError> {
    soon(move || OwnFont::read(&font))
}

fn set(font: Vec<u8>, content: &str) -> Line {
    let content = content.to_owned();
    soon(move || {
        let read = OwnFont::read(&font).expect("its H is plain");
        read.set(&font, &content)
    })
}

#[test]
fn a_letter_of_letters_of_letters_is_left_out() {
    // 25 letters, each made of three copies of the next: 3 to the power of 24 boxes.
    let mut letters: Vec<_> = ('A'..='X').filter(|c| *c != 'H').collect();
    letters.push('Z');
    let mut all: Vec<(char, Vec<u8>)> = letters
        .windows(2)
        .map(|pair| (pair[0], copies(pair[1], 3)))
        .collect();
    all.extend([('H', plain()), ('Z', plain())]);
    let line = set(drawn(&all), "HAH");
    assert_eq!(line.missing, ['A']);
    assert_eq!(line.letters.len(), 2);
    assert_eq!(
        line,
        Line {
            missing: vec!['A'],
            ..set(drawn(&all), "HH")
        }
    );

    let as_capital: Vec<_> = all
        .into_iter()
        .filter(|(c, _)| *c != 'H')
        .chain([('H', copies('A', 2))])
        .collect();
    assert_eq!(read(drawn(&as_capital)), Err(FontError::TooMuch));
}

#[test]
fn a_letter_may_have_a_thousand_parts() {
    // Each copy counts and so does the box in it.
    for (count, missing) in [(499, false), (500, true)] {
        let letters = [('H', plain()), ('A', copies('H', count))];
        assert_eq!(!set(drawn(&letters), "A").missing.is_empty(), missing);
    }
}

#[test]
fn a_text_of_heavy_letters_ends_where_it_gets_too_much() {
    let letters = [('H', plain()), ('A', copies('H', 499))];
    let line = set(drawn(&letters), &"A".repeat(2_000));
    assert_eq!(line.letters.len(), 20);
    assert_eq!(line.missing, ['A']);
}

/// A list of programs or names as CFF stores it.
fn list(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut list = shorts(&[short(entries.len())]);
    if entries.is_empty() {
        return list;
    }
    list.push(4);
    let mut at = 1_u32;
    list.extend(at.to_be_bytes());
    for entry in entries {
        at += u32::try_from(entry.len()).expect("small");
        list.extend(at.to_be_bytes());
    }
    list.extend(entries.concat());
    list
}

/// A font with the programs `letters` from the first on, which call `shared`.
fn programs(letters: &[Vec<u8>], shared: &[Vec<u8>]) -> Vec<u8> {
    let before = [vec![1, 0, 4, 4], list(&[b"a".to_vec()])].concat();
    let after = [list(&[]), list(shared)].concat();
    let dict = |at: usize| {
        let mut dict = vec![29];
        dict.extend(u32::try_from(at).expect("small").to_be_bytes());
        dict.push(17);
        list(&[dict])
    };
    let at = before.len() + dict(0).len() + after.len();
    let mut tables = tables();
    tables.remove(b"glyf");
    tables.remove(b"loca");
    let table = [before, dict(at), after, list(letters)].concat();
    tables.insert(*b"CFF ", table);
    file(&tables)
}

/// The program of a box. Numbers up to 107 take one byte.
fn box_program() -> Vec<u8> {
    let number = |n: u8| 139 + n;
    vec![
        number(0),
        number(0),
        21,
        number(100),
        number(100),
        number(50),
        6,
        14,
    ]
}

#[test]
fn programs_calling_each_other_are_left_out() {
    let call = |n: u8| vec![32 + n, 29];
    let mut shared: Vec<Vec<u8>> = (1..10).map(|n| call(n).repeat(40)).collect();
    shared.push(vec![139, 139, 5]);
    let mut letters = vec![vec![14], [call(0), vec![14]].concat()];
    letters.resize(usize::from(LETTERS) + 1, box_program());
    let line = set(programs(&letters, &shared), "HAB");
    assert_eq!(line.missing, ['A']);
    assert_eq!(line.letters.len(), 2);

    letters[usize::from(glyph('H'))] = letters[1].clone();
    assert_eq!(read(programs(&letters, &shared)), Err(FontError::TooMuch));
}

#[test]
fn programs_calling_a_few_are_drawn() {
    let call = |n: u8| vec![32 + n, 29];
    let shared = [box_program()[..7].to_vec(), call(0)];
    let mut letters = vec![vec![14], [call(1), vec![14]].concat()];
    letters.resize(usize::from(LETTERS) + 1, box_program());
    let line = set(programs(&letters, &shared), "HA");
    assert_eq!(line.missing, []);
    assert_eq!(line.letters[0].areas.len(), line.letters[1].areas.len());
}

/// A table of rules that applies the groups `rules` in turn. The same group may stand in it many times.
fn rules(groups: &[Vec<u8>], order: &[usize]) -> Vec<u8> {
    let mut table = shorts(&[1, 0, 10, 30, 42 + 2 * short(order.len())]);
    table.extend(shorts(&[1]));
    table.extend(b"DFLT");
    table.extend(shorts(&[8, 4, 0, 0, u16::MAX, 1, 0]));
    table.extend(shorts(&[1]));
    table.extend(b"ccmp");
    table.extend(shorts(&[8, 0, short(order.len())]));
    table.extend((0..order.len()).flat_map(|n| short(n).to_be_bytes()));
    let mut at = 2 + 2 * order.len();
    let places: Vec<usize> = groups
        .iter()
        .map(|group| {
            at += group.len();
            at - group.len()
        })
        .collect();
    table.extend(shorts(&[short(order.len())]));
    table.extend(order.iter().flat_map(|n| short(places[*n]).to_be_bytes()));
    table.extend(groups.concat());
    table
}

/// A group of `times` the same rules.
fn group(kind: u16, times: usize, rule: &[u16]) -> Vec<u8> {
    let mut group = shorts(&[kind, 0, short(times)]);
    group.extend(shorts(&vec![short(6 + 2 * times); times]));
    group.extend(shorts(rule));
    group
}

fn ruled(tag: [u8; 4], rules: Vec<u8>) -> Vec<u8> {
    let mut tables = tables();
    tables.insert(tag, rules);
    file(&tables)
}

/// 20,000 rules that ask for an A after the H, and never find one.
fn vain() -> Vec<u8> {
    never_fitting(5)
}

/// [`vain`] as the `kind` of rules that swap letters, or of those that place them.
fn never_fitting(kind: u16) -> Vec<u8> {
    let count = 20_000;
    let h = glyph('H');
    let mut rule = vec![1, 8, 1, 14, 1, 1, h];
    rule.extend([short(count)]);
    rule.extend(vec![short(2 + 2 * count); count]);
    rule.extend([2, 0, glyph('A')]);
    group(kind, 1, &rule)
}

#[test]
fn rules_that_keep_the_app_busy_are_refused() {
    let h = glyph('H');
    // 5,000 groups of 5,000 times one rule for 5,000 letters, all in the same place.
    let mut wide = vec![1, 6, 0, 1, 5_000];
    wide.extend(1..=5_000);
    let wide = rules(&[group(1, 5_000, &wide)], &[0; 5_000]);
    // A letter becomes 60, three times over, then each meets rules that never fit.
    let mut more = vec![1, 8, 1, 14, 1, 1, h, 60];
    more.extend([h; 60]);
    let growing = [group(2, 1, &more), vain()];
    let growing = rules(&growing, &[0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    // A rule that applies itself and the ones that never fit, again and again.
    let mut circle = vec![3, 1, 60, 8 + 4 * 60];
    circle.extend((0..60).flat_map(|n| [0, n % 2]));
    circle.extend([1, 1, h]);
    let circle = rules(&[group(5, 1, &circle), vain()], &[0, 1]);
    for (name, table) in [("wide", wide), ("growing", growing), ("circle", circle)] {
        let font = ruled(*b"GSUB", table);
        assert!(font.len() < 500_000);
        let asked = soon(move || {
            let read = OwnFont::read(&font)?;
            Ok(read.set(&font, &"H".repeat(500)).letters.len())
        });
        assert_eq!(asked, Err(FontError::TooMuch), "{name}");
    }
}

/// Eight letters each become three others, which nothing swaps again, as in fonts of Indian scripts.
#[test]
fn rules_that_do_not_lead_to_each_other_are_no_growth() {
    let split = |letter: char| {
        let to = glyph('Z');
        let rule = [1, 8, 1, 14, 1, 1, glyph(letter), 3, to, to, to];
        group(2, 1, &rule)
    };
    let mut groups: Vec<Vec<u8>> = ('A'..='H').map(split).collect();
    groups.push(vain());
    let order: Vec<usize> = (0..groups.len()).collect();
    assert!(read(ruled(*b"GSUB", rules(&groups, &order))).is_ok());
}

#[test]
fn sets_of_marks_that_keep_the_app_busy_are_refused() {
    let (sets, ranges) = (60_000, 10_000);
    let mut marks = shorts(&[1, 2, 0, 0, 0, 0, 14, 1, short(sets)]);
    let at = u32::try_from(4 + 4 * sets).expect("small");
    marks.extend(at.to_be_bytes().repeat(sets));
    marks.extend(shorts(&[2, short(ranges)]));
    marks.extend((0..short(ranges)).flat_map(|n| shorts(&[2 * n, 2 * n, n])));
    let font = ruled(*b"GDEF", marks);
    assert_eq!(read(font), Err(FontError::TooMuch));
}

#[test]
fn a_font_naming_every_character_opens_at_once() {
    let mut tables = tables();
    tables.insert(*b"cmap", letters_from(0, 0x0010_ffff, 1));
    let font = file(&tables);
    let read = read(font.clone());
    assert!(read.is_ok());
    assert_eq!(set(font, "\u{0}\u{1}").missing, []);
}

#[test]
fn state_tables_without_end_are_refused() {
    let chains = 5_000_u16;
    let mut table = shorts(&[2, 0, 0, chains]);
    table.extend(shorts(&[0, 1, 0, 16, 0, 0, 0, 0]).repeat(chains.into()));
    assert_eq!(read(ruled(*b"morx", table)), Err(FontError::TooMuch));
}

/// State tables that each add 31 letters after every H, `count` of them in turn.
fn inserting(count: u16) -> Vec<u8> {
    let h = glyph('H');
    let mut table = shorts(&[0, 5, 0, 20, 0, 28, 0, 48, 0, 64]);
    // The H is of the one class of its own.
    table.extend(shorts(&[8, h, 1, 4]));
    table.extend(shorts(&[0, 0, 0, 0, 1]).repeat(2));
    table.extend(shorts(&[0, 0, u16::MAX, u16::MAX]));
    table.extend(shorts(&[0, 31 << 5, 0, u16::MAX]));
    table.extend(shorts(&[h; 31]));
    table.resize(table.len().next_multiple_of(4), 0);
    let long = short(12 + table.len());
    let one = [shorts(&[0, long, 0x2000, 5, 0, 1]), table].concat();
    let chain = short(16 + usize::from(count * long));
    let mut morx = shorts(&[2, 0, 0, 1, 0, 1, 0, chain, 0, 0, 0, count]);
    morx.extend(one.repeat(count.into()));
    morx
}

#[test]
fn letters_added_by_state_tables_count_for_the_rules_that_place_them() {
    let font = |added: u16, times: usize| {
        let mut tables = tables();
        tables.insert(*b"morx", inserting(added));
        if times > 0 {
            let groups = [never_fitting(7)];
            tables.insert(*b"GPOS", rules(&groups, &vec![0; times]));
        }
        file(&tables)
    };
    // Without rules that place them the added letters are little work.
    let (one, many) = (set(font(0, 0), "H").width, set(font(2, 0), "H").width);
    assert!(one > 0.0);
    assert!((many - 32.0 * 32.0 * one).abs() < 1.0, "{one} {many}");
    let heavy = font(3, 30);
    assert!(heavy.len() < 500_000);
    let asked = soon(move || {
        let read = OwnFont::read(&heavy)?;
        Ok(read.set(&heavy, "H").letters.len())
    });
    assert_eq!(asked, Err(FontError::TooMuch));
}
