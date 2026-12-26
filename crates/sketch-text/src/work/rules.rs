//! What the rules that place and swap letters ask for, counted from the tables of a font.

use super::growth;
use skrifa::raw::tables::gsub::{ExtensionSubstFormat1, LigatureSubstFormat1};
use skrifa::raw::tables::layout::{
    ChainedSequenceContext, CoverageTable, Lookup, SequenceContext, SequenceLookupRecord,
};
use skrifa::raw::types::{BigEndian, Offset16};
use skrifa::raw::{FontData, FontRead, Offset, TableProvider};
use skrifa::FontRef;

/// The most entries read to count, and so the most `harfrust` reads before the first letter.
const READ: usize = 8_000_000;
/// The most steps for a text of [`LETTERS`] letters, about six seconds. Real fonts stay below 600 million, all but a few below 30 million.
const STEPS: u64 = 1_000_000_000;
const LETTERS: u64 = 500;
/// How often a rule that applies others may lead to a rule that does so again.
const DEPTH: usize = 8;
/// The longest run of letters a rule compares.
const RUN: usize = 3 * 64;
/// The most state tables, Apple's kind of rules. Each reads the whole text.
const MACHINES: usize = 1_000;
/// The kind of state table that adds letters.
const INSERTS: u32 = 5;

/// What the rules of a font ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Asked {
    /// Steps for each letter.
    steps: u64,
    /// How many letters one may turn into, at most [`growth::MOST`].
    grown: u64,
}

/// Whether the letters of a text in this font are placed in a moment, whatever its rules say.
pub fn shapes_in_time(file: &FontRef) -> bool {
    asked(file).is_some_and(|asked| asked.steps.saturating_mul(LETTERS * asked.grown) <= STEPS)
}

/// `None` when counting takes too long, or rules go round in circles.
fn asked(file: &FontRef) -> Option<Asked> {
    let mut walk = Walk { left: READ };
    let inserts = walk.machines(file)?;
    if let Some(marks) = file.gdef().ok().and_then(|gdef| gdef.mark_glyph_sets_def()) {
        for letters in marks.ok()?.coverages().iter() {
            walk.coverage(letters.ok())?;
        }
    }
    let mut asked = Asked {
        grown: 1,
        ..Asked::default()
    };
    if let Some(list) = file.gsub().ok().and_then(|table| table.lookup_list().ok()) {
        let data = list.offset_data();
        let rules = list.lookup_offsets().iter().map(BigEndian::get);
        walk.table(data, rules, true, &mut asked)?;
    }
    if let Some(list) = file.gpos().ok().and_then(|table| table.lookup_list().ok()) {
        let data = list.offset_data();
        let rules = list.lookup_offsets().iter().map(BigEndian::get);
        let mut placing = Asked::default();
        walk.table(data, rules, false, &mut placing)?;
        // What a state table adds isn't counted by letter, so each may have become the most there can be.
        let each = if inserts { growth::MOST } else { 1 };
        asked.steps = asked
            .steps
            .saturating_add(placing.steps.saturating_mul(each));
    }
    Some(asked)
}

/// One group of rules, tried in turn at each letter.
#[derive(Default)]
pub struct Group<'a> {
    steps: u64,
    /// The tables that swap letters by themselves, each with its kind.
    pub swaps: Vec<(u16, FontData<'a>)>,
    /// The groups its rules apply, and the most one rule applies.
    pub applies: Vec<u16>,
    most: u64,
}

impl Group<'_> {
    /// Counts a rule that compares `run` letters and applies `then`.
    fn rule(&mut self, run: usize, then: &[SequenceLookupRecord]) {
        self.steps += 1 + run.min(RUN) as u64;
        self.most = self.most.max(then.len() as u64);
        self.applies
            .extend(then.iter().map(SequenceLookupRecord::lookup_list_index));
    }
}

/// Counts what it reads, up to a limit.
pub struct Walk {
    left: usize,
}

impl Walk {
    pub fn read(&mut self, entries: usize) -> Option<()> {
        self.left = self.left.checked_sub(entries)?;
        Some(())
    }

    /// Whether a state table adds letters to a text.
    fn machines(&mut self, file: &FontRef) -> Option<bool> {
        let mut count = 0;
        let mut inserts = false;
        if let Ok(rules) = file.morx() {
            for chain in rules.chains().iter().take(MACHINES + 1) {
                count += 1;
                for table in chain.iter().flat_map(|c| c.subtables().iter()) {
                    count += 1;
                    if count > MACHINES {
                        return None;
                    }
                    inserts |= table.is_ok_and(|table| table.coverage() & 0xff == INSERTS);
                }
            }
        }
        if let Ok(rules) = file.kerx() {
            count += rules.subtables().iter().take(MACHINES + 1).count();
        }
        if let Ok(rules) = file.kern() {
            count += rules.subtables().take(MACHINES + 1).count();
        }
        self.read(count)?;
        (count <= MACHINES).then_some(inserts)
    }

    /// How long the list of letters is.
    fn coverage(&mut self, letters: Option<CoverageTable>) -> Option<()> {
        self.read(
            1 + letters.map_or(0, |letters| match letters {
                CoverageTable::Format1(t) => t.glyph_array().len(),
                CoverageTable::Format2(t) => t.range_records().len(),
            }),
        )
    }

    /// Adds the groups at `rules` in `data` to `asked`.
    fn table(
        &mut self,
        data: FontData,
        rules: impl Iterator<Item = Offset16>,
        swaps: bool,
        asked: &mut Asked,
    ) -> Option<()> {
        let groups = rules
            .map(|at| self.group(data.split_off(at.to_usize()), swaps))
            .collect::<Option<Vec<_>>>()?;
        // The steps of each group with those it applies, and how many rules one letter meets there.
        let mut all: Vec<(u64, u64)> = groups.iter().map(|g| (g.steps, 1)).collect();
        for round in 0.. {
            let before = all.clone();
            for (sum, group) in all.iter_mut().zip(&groups) {
                let of = |at: &u16| before.get(usize::from(*at)).copied();
                let applied = group.applies.iter().filter_map(of);
                let (steps, times) =
                    applied.fold((0, 0), |sum, next| (sum.0.max(next.0), sum.1.max(next.1)));
                sum.0 = group.steps.saturating_add(group.most.saturating_mul(steps));
                sum.1 = group.most.saturating_mul(times).max(1);
            }
            if all == before {
                break;
            }
            if round == DEPTH {
                return None;
            }
        }
        for (steps, _) in &all {
            asked.steps = asked.steps.saturating_add(*steps);
        }
        if swaps {
            asked.grown = growth::most(self, &groups, |at| all[at].1)?;
        }
        Some(())
    }

    fn group<'a>(&mut self, data: Option<FontData<'a>>, swaps: bool) -> Option<Group<'a>> {
        let mut group = Group::default();
        self.read(1)?;
        let Some((data, rules)) =
            data.and_then(|data| Some((data, Lookup::<()>::read(data).ok()?)))
        else {
            return Some(group);
        };
        for at in rules.subtable_offsets() {
            self.read(1)?;
            group.steps += 1;
            let mut kind = rules.lookup_type();
            let mut found = data.split_off(at.get().to_usize());
            if kind == if swaps { 7 } else { 9 } {
                let far = found.and_then(|data| ExtensionSubstFormat1::<()>::read(data).ok());
                kind = far
                    .as_ref()
                    .map_or(0, ExtensionSubstFormat1::extension_lookup_type);
                found = far.and_then(|far| {
                    let at = far.extension_offset().to_usize();
                    far.offset_data().split_off(at)
                });
            }
            let Some(found) = found else {
                continue;
            };
            match (swaps, kind) {
                (true, 5) | (false, 7) => self.context(found, &mut group)?,
                (true, 6) | (false, 8) => self.chained(found, &mut group)?,
                _ => {
                    let letters = found.read_at::<u16>(2).ok();
                    let letters = letters.and_then(|at| found.split_off(at.into()));
                    self.coverage(letters.and_then(|data| CoverageTable::read(data).ok()))?;
                }
            }
            if swaps && !matches!(kind, 5 | 6) {
                group.swaps.push((kind, found));
            }
            if swaps && kind == 4 {
                self.joined(found, &mut group)?;
            }
        }
        group.applies.sort_unstable();
        group.applies.dedup();
        Some(group)
    }

    /// Rules that swap several letters for one. Only those that start with the same letter are tried.
    fn joined(&mut self, data: FontData, group: &mut Group) -> Option<()> {
        let mut most = 0;
        if let Ok(rules) = LigatureSubstFormat1::read(data) {
            for set in rules.ligature_sets().iter() {
                self.read(1)?;
                let mut one = Group::default();
                for rule in set.iter().flat_map(|set| set.ligatures().iter()) {
                    self.read(1)?;
                    one.rule(rule.map_or(0, |r| r.component_count().into()), &[]);
                }
                most = most.max(one.steps);
            }
        }
        group.steps += most;
        Some(())
    }

    /// Adds the rules that start with one letter, `most` of them at the largest.
    fn set<'a>(
        &mut self,
        rules: impl Iterator<Item = (usize, &'a [SequenceLookupRecord])>,
        group: &mut Group,
        most: &mut u64,
    ) -> Option<()> {
        let before = group.steps;
        for (run, then) in rules {
            self.read(then.len())?;
            group.rule(run, then);
        }
        *most = (*most).max(group.steps - before);
        group.steps = before;
        Some(())
    }

    fn context(&mut self, data: FontData, group: &mut Group) -> Option<()> {
        let Ok(rules) = SequenceContext::read(data) else {
            return Some(());
        };
        let mut most = 0;
        match rules {
            SequenceContext::Format1(rules) => {
                self.coverage(rules.coverage().ok())?;
                let sets = rules.seq_rule_sets();
                self.read(sets.len())?;
                for set in sets.iter().flatten().flatten() {
                    let of = set.seq_rules();
                    self.read(1 + of.len())?;
                    let of = of.iter().flatten();
                    let of = of.map(|r| (r.glyph_count().into(), r.seq_lookup_records()));
                    self.set(of, group, &mut most)?;
                }
            }
            SequenceContext::Format2(rules) => {
                self.coverage(rules.coverage().ok())?;
                let sets = rules.class_seq_rule_sets();
                self.read(sets.len())?;
                for set in sets.iter().flatten().flatten() {
                    let of = set.class_seq_rules();
                    self.read(1 + of.len())?;
                    let of = of.iter().flatten();
                    let of = of.map(|r| (r.glyph_count().into(), r.seq_lookup_records()));
                    self.set(of, group, &mut most)?;
                }
            }
            SequenceContext::Format3(rules) => {
                let run = rules.glyph_count().into();
                self.coverage(rules.coverages().get(0).ok())?;
                self.set(
                    std::iter::once((run, rules.seq_lookup_records())),
                    group,
                    &mut most,
                )?;
            }
        }
        group.steps += most;
        Some(())
    }

    fn chained(&mut self, data: FontData, group: &mut Group) -> Option<()> {
        let Ok(rules) = ChainedSequenceContext::read(data) else {
            return Some(());
        };
        let mut most = 0;
        match rules {
            ChainedSequenceContext::Format1(rules) => {
                self.coverage(rules.coverage().ok())?;
                let sets = rules.chained_seq_rule_sets();
                self.read(sets.len())?;
                for set in sets.iter().flatten().flatten() {
                    let of = set.chained_seq_rules();
                    self.read(1 + of.len())?;
                    let of = of.iter().flatten().map(|r| {
                        let runs = [
                            r.backtrack_glyph_count(),
                            r.input_glyph_count(),
                            r.lookahead_glyph_count(),
                        ];
                        (whole(runs), r.seq_lookup_records())
                    });
                    self.set(of, group, &mut most)?;
                }
            }
            ChainedSequenceContext::Format2(rules) => {
                self.coverage(rules.coverage().ok())?;
                let sets = rules.chained_class_seq_rule_sets();
                self.read(sets.len())?;
                for set in sets.iter().flatten().flatten() {
                    let of = set.chained_class_seq_rules();
                    self.read(1 + of.len())?;
                    let of = of.iter().flatten().map(|r| {
                        let runs = [
                            r.backtrack_glyph_count(),
                            r.input_glyph_count(),
                            r.lookahead_glyph_count(),
                        ];
                        (whole(runs), r.seq_lookup_records())
                    });
                    self.set(of, group, &mut most)?;
                }
            }
            ChainedSequenceContext::Format3(rules) => {
                let run = whole([
                    rules.backtrack_glyph_count(),
                    rules.input_glyph_count(),
                    rules.lookahead_glyph_count(),
                ]);
                self.coverage(rules.input_coverages().get(0).ok())?;
                self.set(
                    std::iter::once((run, rules.seq_lookup_records())),
                    group,
                    &mut most,
                )?;
            }
        }
        group.steps += most;
        Some(())
    }
}

/// The letters a rule compares before, at and after the one it is tried on.
fn whole(runs: [u16; 3]) -> usize {
    runs.into_iter().map(usize::from).sum()
}
