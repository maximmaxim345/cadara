//! How many letters the swapping rules of a font may make out of one.

use super::rules::{Group, Walk};
use skrifa::raw::tables::gsub::{
    AlternateSubstFormat1, LigatureSubstFormat1, MultipleSubstFormat1,
    ReverseChainSingleSubstFormat1, SingleSubst,
};
use skrifa::raw::tables::layout::CoverageTable;
use skrifa::raw::types::{BigEndian, GlyphId16};
use skrifa::raw::{FontData, FontRead};
use std::collections::{BTreeMap, BTreeSet};

/// `harfrust` lets a text grow no further.
pub const MOST: u64 = 256;

/// What each letter may turn into, counted from the last group of rules back to the first.
struct Letters {
    sizes: Vec<u64>,
    /// What letters turn into by one more rule, where that is more.
    larger: Vec<(u16, u64)>,
}

impl Letters {
    fn size(&self, letter: BigEndian<GlyphId16>) -> u64 {
        self.sizes[usize::from(letter.get().to_u16())]
    }

    fn largest(&self, letters: &[BigEndian<GlyphId16>]) -> u64 {
        letters.iter().map(|l| self.size(*l)).max().unwrap_or(0)
    }

    fn turns_into(&mut self, letter: u16, size: u64) {
        let size = size.min(MOST);
        if size > self.sizes[usize::from(letter)] {
            self.larger.push((letter, size));
        }
    }
}

/// The most letters one may turn into when `groups` are applied in turn, each rule of one at most `times` of others. `None` when counting takes too long.
pub fn most(walk: &mut Walk, groups: &[Group], times: impl Fn(usize) -> u64) -> Option<u64> {
    let mut letters = Letters {
        sizes: vec![1; 1 << 16],
        larger: Vec::new(),
    };
    for at in (0..groups.len()).rev() {
        let mut applied = BTreeSet::from([at]);
        let mut open = vec![at];
        while let Some(group) = open.pop() {
            for next in groups[group].applies.iter().map(|at| usize::from(*at)) {
                walk.read(1)?;
                if next < groups.len() && applied.insert(next) {
                    open.push(next);
                }
            }
        }
        let times = times(at);
        let mut known = BTreeMap::new();
        let mut gain = 0;
        for _ in 0..times {
            for (kind, rules) in applied.iter().flat_map(|at| &groups[*at].swaps) {
                swap(walk, *kind, *rules, &mut letters)?;
            }
            if letters.larger.is_empty() {
                break;
            }
            let is_first = known.is_empty();
            for (letter, size) in std::mem::take(&mut letters.larger) {
                let now = &mut letters.sizes[usize::from(letter)];
                known.entry(letter).or_insert(*now);
                *now = size.max(*now);
                if is_first {
                    gain = gain.max(size - known[&letter]);
                }
            }
        }
        // A rule applies others to one letter each, so what those gain adds up.
        for (letter, before) in known {
            let now = &mut letters.sizes[usize::from(letter)];
            *now = before.saturating_add(times.saturating_mul(gain)).min(*now);
        }
    }
    letters.sizes.into_iter().max()
}

/// Applies the rules of one table to every letter.
fn swap(walk: &mut Walk, kind: u16, rules: FontData, letters: &mut Letters) -> Option<()> {
    match kind {
        1 => match SingleSubst::read(rules) {
            Ok(SingleSubst::Format1(rules)) => {
                for (letter, _) in covered(rules.coverage().ok()) {
                    walk.read(1)?;
                    let to = letter.wrapping_add_signed(rules.delta_glyph_id());
                    letters.turns_into(letter, letters.sizes[usize::from(to)]);
                }
            }
            Ok(SingleSubst::Format2(rules)) => {
                let to = rules.substitute_glyph_ids();
                one_to_one(walk, rules.coverage().ok(), to, letters)?;
            }
            Err(_) => {}
        },
        2 => {
            if let Ok(rules) = MultipleSubstFormat1::read(rules) {
                for (letter, at) in covered(rules.coverage().ok()) {
                    let to = rules.sequences().get(at).ok();
                    let to = to.map_or(&[][..], |to| to.substitute_glyph_ids());
                    walk.read(1 + to.len())?;
                    letters.turns_into(letter, to.iter().map(|l| letters.size(*l)).sum());
                }
            }
        }
        3 => {
            if let Ok(rules) = AlternateSubstFormat1::read(rules) {
                for (letter, at) in covered(rules.coverage().ok()) {
                    let to = rules.alternate_sets().get(at).ok();
                    let to = to.map_or(&[][..], |to| to.alternate_glyph_ids());
                    walk.read(1 + to.len())?;
                    letters.turns_into(letter, letters.largest(to));
                }
            }
        }
        4 => {
            if let Ok(rules) = LigatureSubstFormat1::read(rules) {
                for (letter, at) in covered(rules.coverage().ok()) {
                    walk.read(1)?;
                    let Ok(set) = rules.ligature_sets().get(at) else {
                        continue;
                    };
                    for joined in set.ligatures().iter() {
                        walk.read(1)?;
                        let to = joined.map_or(0, |to| to.ligature_glyph().to_u16());
                        letters.turns_into(letter, letters.sizes[usize::from(to)]);
                    }
                }
            }
        }
        8 => {
            if let Ok(rules) = ReverseChainSingleSubstFormat1::read(rules) {
                let to = rules.substitute_glyph_ids();
                one_to_one(walk, rules.coverage().ok(), to, letters)?;
            }
        }
        _ => {}
    }
    Some(())
}

fn one_to_one(
    walk: &mut Walk,
    from: Option<CoverageTable>,
    to: &[BigEndian<GlyphId16>],
    letters: &mut Letters,
) -> Option<()> {
    for (letter, at) in covered(from) {
        walk.read(1)?;
        if let Some(to) = to.get(at) {
            letters.turns_into(letter, letters.size(*to));
        }
    }
    Some(())
}

/// The letters a table has rules for, each with the place of its rule.
fn covered(letters: Option<CoverageTable<'_>>) -> impl Iterator<Item = (u16, usize)> + '_ {
    let (single, ranges) = match letters {
        Some(CoverageTable::Format1(letters)) => (letters.glyph_array(), &[][..]),
        Some(CoverageTable::Format2(letters)) => (&[][..], letters.range_records()),
        None => (&[][..], &[][..]),
    };
    let single = single.iter().map(|letter| letter.get().to_u16()).zip(0..);
    let ranges = ranges.iter().flat_map(|range| {
        let first = range.start_glyph_id().to_u16();
        let place = usize::from(range.start_coverage_index());
        (first..=range.end_glyph_id().to_u16()).zip(place..)
    });
    single.chain(ranges)
}
