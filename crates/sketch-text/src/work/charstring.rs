//! Walks the outline program of a CFF letter without drawing it.

use super::{Work, LETTER};
use skrifa::raw::tables::postscript::dict::{entries, Entry};
use skrifa::raw::tables::postscript::{BlendState, FdSelect, Index, Stack, StringId};
use skrifa::raw::tables::variations::ItemVariationStore;
use skrifa::raw::types::Fixed;
use skrifa::raw::{FontData, FontRead, TableProvider};
use skrifa::{FontRef, GlyphId};
use std::ops::Range;

/// How deep subroutines call each other, as `skrifa` allows.
const DEPTH: u32 = 10;
/// The most numbers one `blend` may read from the variations of a font: regions times axes.
const BLENDED: usize = 4_096;

/// What the outline of `glyph` asks for. Two numbers or operators of its program count as a point.
pub fn of_letter(file: &FontRef, glyph: GlyphId, is_cff2: bool) -> Option<Work> {
    let mut walk = Walk::new(file, glyph, is_cff2)?;
    let program = walk.letters.get(index(glyph)).ok()?;
    walk.run(program, 0)?;
    Some(Work {
        points: walk.work.points.div_ceil(2),
        ..walk.work
    })
}

const fn index(glyph: GlyphId) -> usize {
    glyph.to_u32() as usize
}

struct Walk<'a> {
    table: FontData<'a>,
    letters: Index<'a>,
    global: Index<'a>,
    local: Option<Index<'a>>,
    blend: Option<BlendState<'a>>,
    store: Option<ItemVariationStore<'a>>,
    is_cff2: bool,
    stack: Stack,
    stems: usize,
    has_width: bool,
    /// Its points count each number and operator.
    work: Work,
}

/// What the top dictionary says of a table.
#[derive(Default)]
struct Top<'a> {
    letters: Index<'a>,
    fonts: Index<'a>,
    font_of: Option<FdSelect<'a>>,
    private: Range<usize>,
    store: Option<ItemVariationStore<'a>>,
}

impl<'a> Top<'a> {
    fn read(table: FontData<'a>, dict: &'a [u8], is_cff2: bool) -> Option<Self> {
        let from = |at: usize| table.as_bytes().get(at..);
        let mut top = Self::default();
        for entry in entries(dict, None) {
            match entry.ok()? {
                Entry::CharstringsOffset(at) => {
                    top.letters = Index::new(from(at)?, is_cff2).ok()?;
                }
                Entry::FdArrayOffset(at) => top.fonts = Index::new(from(at)?, is_cff2).ok()?,
                Entry::FdSelectOffset(at) => {
                    top.font_of = Some(FdSelect::read(FontData::new(from(at)?)).ok()?);
                }
                Entry::PrivateDictRange(range) => top.private = range,
                Entry::VariationStoreOffset(at) if is_cff2 => {
                    let store = FontData::new(from(at.checked_add(2)?)?);
                    top.store = Some(ItemVariationStore::read(store).ok()?);
                }
                _ => {}
            }
        }
        Some(top)
    }
}

impl<'a> Walk<'a> {
    fn new(file: &FontRef<'a>, glyph: GlyphId, is_cff2: bool) -> Option<Self> {
        let (table, dict, global) = if is_cff2 {
            let cff = file.cff2().ok()?;
            (
                cff.offset_data(),
                cff.top_dict_data(),
                cff.global_subrs().into(),
            )
        } else {
            let cff = file.cff().ok()?;
            let dict = cff.top_dicts().get(0).ok()?;
            (cff.offset_data(), dict, cff.global_subrs().into())
        };
        let top = Top::read(table, dict, is_cff2)?;
        let mut private = top.private;
        let mut read = 0;
        if top.fonts.count() > 0 {
            let font = top.font_of.and_then(|fonts| fonts.font_index(glyph));
            let font = top.fonts.get(font.unwrap_or(0).into()).ok()?;
            read += font.len();
            private = entries(font, None).find_map(|entry| match entry {
                Ok(Entry::PrivateDictRange(range)) => Some(range),
                _ => None,
            })?;
        }
        let mut walk = Self {
            table,
            letters: top.letters,
            global,
            local: None,
            blend: None,
            store: top.store,
            is_cff2,
            stack: Stack::new(),
            stems: 0,
            has_width: false,
            work: Work::default(),
        };
        // The library reads both dictionaries again for each letter.
        walk.count(read + private.len())?;
        let (local, variations) = walk.private(private)?;
        walk.local = local;
        walk.blend_with(variations)?;
        Some(walk)
    }

    /// The subroutines and the variations the private dictionary at `range` names.
    fn private(&mut self, range: Range<usize>) -> Option<(Option<Index<'a>>, u16)> {
        self.blend_with(0)?;
        let (mut local, mut variations) = (None, 0);
        for entry in entries(self.table.as_bytes().get(range.clone())?, self.blend.take()) {
            match entry.ok()? {
                Entry::SubrsOffset(at) => {
                    let from = self.table.as_bytes().get(range.start.checked_add(at)?..);
                    local = Some(Index::new(from?, self.is_cff2).ok()?);
                }
                Entry::VariationStoreIndex(at) => variations = at,
                _ => {}
            }
        }
        Some((local, variations))
    }

    /// Blends with the variations at place `at` of the font from now on.
    fn blend_with(&mut self, at: u16) -> Option<()> {
        let Some(store) = &self.store else {
            return Some(());
        };
        let axes = store.variation_region_list().ok()?.axis_count();
        let all = store.item_variation_data();
        // A program may switch between them, so the largest counts.
        let most = all
            .iter()
            .flatten()
            .flatten()
            .map(|data| data.region_index_count());
        if usize::from(most.max().unwrap_or(0)).max(16) * usize::from(axes) > BLENDED {
            return None;
        }
        self.blend = Some(BlendState::new(store.clone(), &[], at).ok()?);
        Some(())
    }

    fn count(&mut self, read: usize) -> Option<()> {
        self.work = self.work.and(0, read, TOKENS)?;
        Some(())
    }

    fn run(&mut self, mut program: &'a [u8], depth: u32) -> Option<()> {
        self.work = self.work.and(1, 0, TOKENS)?;
        if depth > DEPTH {
            return None;
        }
        while let Some((&first, rest)) = program.split_first() {
            self.count(1)?;
            program = rest;
            let next = |n: usize| rest.get(..n);
            match first {
                28 => {
                    let two = next(2)?.try_into().ok()?;
                    self.stack.push(i32::from(i16::from_be_bytes(two))).ok()?;
                    program = &rest[2..];
                }
                32..=246 => self.stack.push(i32::from(first) - 139).ok()?,
                247..=254 => {
                    let low = i32::from(*rest.first()?);
                    let number = if first < 251 {
                        (i32::from(first) - 247) * 256 + low + 108
                    } else {
                        -(i32::from(first) - 251) * 256 - low - 108
                    };
                    self.stack.push(number).ok()?;
                    program = &rest[1..];
                }
                255 => {
                    let four = i32::from_be_bytes(next(4)?.try_into().ok()?);
                    self.stack.push(Fixed::from_bits(four)).ok()?;
                    program = &rest[4..];
                }
                // Lines and curves.
                5..=8 | 24..=27 | 30 | 31 => self.stack.clear(),
                12 => {
                    if !matches!(rest.first()?, 34..=37) {
                        return None;
                    }
                    self.stack.clear();
                    program = &rest[1..];
                }
                // A new contour, by both ways or one.
                4 | 21 | 22 => {
                    self.work = self.work.and(1, 0, TOKENS)?;
                    self.has_width |= self.stack.len() == if first == 21 { 3 } else { 2 };
                    self.stack.clear();
                }
                1 | 3 | 18 | 23 => self.add_stems(),
                19 | 20 => {
                    self.add_stems();
                    program = rest.get(self.stems.div_ceil(8)..)?;
                }
                15 => {
                    let at = self.stack.pop_i32().ok()?;
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "the library cuts it the same way"
                    )]
                    self.blend.as_mut()?.set_store_index(at as u16).ok()?;
                }
                16 => {
                    let blend = self.blend.as_ref()?;
                    let regions = blend.region_count().ok()?;
                    self.stack.apply_blend(blend).ok()?;
                    self.count(regions)?;
                }
                10 | 29 => {
                    let programs = if first == 10 {
                        self.local.as_ref()?
                    } else {
                        &self.global
                    };
                    let at = self.stack.pop_i32().ok()? + programs.subr_bias();
                    let called = programs.get(usize::try_from(at).ok()?).ok()?;
                    self.run(called, depth + 1)?;
                }
                11 => return Some(()),
                14 => return self.end(depth),
                _ => return None,
            }
        }
        Some(())
    }

    fn add_stems(&mut self) {
        self.has_width |= self.stack.len_is_odd();
        self.stems += self.stack.len() / 2;
        self.stack.clear();
    }

    /// The end of a letter, which may name an accent and the letter under it.
    fn end(&mut self, depth: u32) -> Option<()> {
        let count = self.stack.len();
        if count != 4 && (count != 5 || self.has_width) {
            if !self.has_width && count > 0 {
                self.has_width = true;
                self.stack.clear();
            }
            return Some(());
        }
        let codes = [self.stack.pop_i32().ok()?, self.stack.pop_i32().ok()?];
        self.stack.clear();
        self.has_width |= count == 5;
        let cff = skrifa::raw::tables::cff::Cff::read(self.table).ok()?;
        let names = cff.charset(0).ok()??;
        for code in codes {
            let name = standard_name(u8::try_from(code).ok()?);
            let glyph = names.glyph_id(StringId::new(name)).ok()?;
            let program = self.letters.get(index(glyph)).ok()?;
            self.run(program, depth + 1)?;
        }
        Some(())
    }
}

/// The most numbers and operators, of which two make a point.
const TOKENS: Work = Work {
    parts: LETTER.parts,
    points: 2 * LETTER.points,
};

/// The number of the name the standard encoding of the format gives `code`.
fn standard_name(code: u8) -> u16 {
    let code = u16::from(code);
    match code {
        32..=126 => code - 31,
        161..=175 => code - 65,
        177..=180 => code - 66,
        182..=189 => code - 67,
        191 => 123,
        193..=200 => code - 69,
        202 | 203 => code - 70,
        205..=208 => code - 71,
        225 => 138,
        227 => 139,
        232..=235 => code - 92,
        241 => 144,
        245 => 145,
        248..=251 => code - 102,
        _ => 0,
    }
}
