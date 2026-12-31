//! STEP files of the repository with something wrong in them.

/// Files the kernel wrote: one part, parts placed in assemblies, and mirrored and scaled ones.
pub const FILES: [(&str, &str); 5] = [
    (
        "plate",
        include_str!("../../../occara/tests/data/plate.step"),
    ),
    (
        "bracket",
        include_str!("../../../occara/tests/data/bracket.step"),
    ),
    (
        "frame",
        include_str!("../../../occara/tests/data/frame.step"),
    ),
    (
        "frame-shared",
        include_str!("../../../occara/tests/data/frame-shared.step"),
    ),
    (
        "mirrored",
        include_str!("../../../occara/tests/data/mirrored.step"),
    ),
];

/// `file` without the entity of this number, which others in it still name.
pub fn without(file: &str, entity: u32) -> String {
    let start = file
        .find(&format!("\n#{entity} = "))
        .expect("the file has it")
        + 1;
    let end = start + file[start..].find(";\n").expect("an entity ends") + 2;
    format!("{}{}", &file[..start], &file[end..])
}

/// `SplitMix64`, so a seed gives the same file everywhere.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % end as u64).expect("it is below a usize")
    }

    fn one<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())].clone()
    }
}

/// A part with splines, in curves, in surfaces and on them.
pub const SPLINES: &str = include_str!("../../../modeling-module/tests/data/wavy-disc.step");

/// The numbers in the entities of `file`, but for their references to each other.
pub fn numbers(file: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = file.as_bytes();
    let in_number = |byte: u8| byte.is_ascii_digit() || b"+-.E".contains(&byte);
    let mut numbers = Vec::new();
    let (mut at, mut quoted) = (file.find("DATA;").expect("a STEP file") + 5, false);
    while at < bytes.len() {
        let start = at;
        at += 1;
        quoted ^= bytes[start] == b'\'';
        let starts = bytes[start].is_ascii_digit() || b"+-".contains(&bytes[start]);
        if quoted || !starts || !b"(, ".contains(&bytes[start - 1]) {
            continue;
        }
        at += bytes[at..].iter().take_while(|b| in_number(**b)).count();
        numbers.push(start..at);
    }
    numbers
}

/// Where `file` names an entity, such as `#12`.
fn references(file: &str) -> Vec<std::ops::Range<usize>> {
    file.match_indices('#')
        .map(|(at, _)| {
            let digits = file[at + 1..].bytes().take_while(u8::is_ascii_digit);
            at..at + 1 + digits.count()
        })
        .filter(|reference| reference.len() > 1)
        .collect()
}

/// One of [`FILES`] with one to five random changes: a reference to another entity or to none, a
/// number out of range, or an entity left out.
pub fn altered(seed: u64) -> String {
    let mut random = Random(seed);
    let mut file = random.one(&FILES).1.to_owned();
    for _ in 0..=random.below(5) {
        let references = references(&file);
        let reference = random.one(&references);
        match random.below(6) {
            0..=2 => {
                let other = file[random.one(&references)].to_owned();
                file.replace_range(reference, &other);
            }
            3 if !file[reference.end..].trim_start().starts_with('=') => {
                file.replace_range(reference, "$");
            }
            4 => {
                let odd = ["1E308", "-1.", "0.", "NAN", "1E-300", "2147483647"];
                let numbers: Vec<_> = file.match_indices("0.").map(|(at, _)| at).collect();
                let at = random.one(&numbers);
                file.replace_range(at..at + 2, random.one(&odd));
            }
            _ => {
                let ends: Vec<_> = file.match_indices(";\n").map(|(at, _)| at).collect();
                let end = random.below(ends.len() - 1);
                file.replace_range(ends[end] + 1..=ends[end + 1], "");
            }
        }
    }
    file
}
