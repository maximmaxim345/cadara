//! Values of any saved type made from a seed: the type's own `Deserialize` asks for its fields
//! and variants, so a new variant is made as soon as it exists.

use serde::de::value::StrDeserializer;
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error as _, Expected, MapAccess,
    SeqAccess, VariantAccess, Visitor,
};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// A small generator, the same edits for the same seed.
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn number(&mut self) -> f64 {
        let small = f64::from(u32::try_from(self.below(2001)).unwrap()) / 10.0 - 100.0;
        match self.below(3) {
            0 => *self.pick(&NUMBERS),
            1 => small.round(),
            _ => small,
        }
    }
}

const NUMBERS: [f64; 12] = [
    0.0,
    -0.0,
    1.0,
    1e-9,
    -1e-300,
    f64::MIN_POSITIVE,
    std::f64::consts::PI,
    360.0,
    1e9,
    -1e30,
    1e300,
    f64::MAX,
];

const WHOLE: [u32; 12] = [0, 1, 2, 3, 4, 6, 12, 100, 1_000, 10_001, 1 << 31, u32::MAX];

pub const TEXTS: [&str; 17] = [
    "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
    "",
    " ",
    "w",
    "w?",
    "width",
    "sum",
    "/Bracket",
    "/Parts/Pin",
    "../..",
    "10",
    "w + 1",
    "2 * (width + sum) / 0",
    "((((((((1",
    "1e999 mm",
    "\u{202e}\u{0}é\u{1f600}\n",
    "sqrt(-1) ^ 1000000",
];

/// The variants holding args of a module, which read only as part of a log.
const ERASED: [&str; 3] = ["Transaction", "UserTransaction", "Resolve"];

/// An enum by its name and variants.
type Enum = (&'static str, &'static [&'static str]);

/// A variant with its enum.
type Chosen = (Enum, &'static str);

/// Makes values naming the `ids` and `texts` of a project.
pub struct Maker {
    pub ids: Vec<Uuid>,
    pub texts: Vec<String>,
    /// The variants made so far of every enum met.
    made: BTreeMap<Enum, BTreeSet<&'static str>>,
    /// The enums met inside each variant.
    inside: BTreeMap<Chosen, BTreeSet<Enum>>,
    /// The variants not made yet and those holding one.
    wanted: BTreeSet<Chosen>,
}

impl Maker {
    pub const fn new(ids: Vec<Uuid>, texts: Vec<String>) -> Self {
        Self {
            ids,
            texts,
            made: BTreeMap::new(),
            inside: BTreeMap::new(),
            wanted: BTreeSet::new(),
        }
    }

    /// A value of `T`, with a variant not made yet while one is left and comes out soon.
    pub fn make<T: DeserializeOwned>(&mut self, rng: &mut Rng) -> T {
        self.want();
        for tried in 0..10_000 {
            let mut making = Making {
                maker: self,
                rng,
                depth: 0,
                chosen: Vec::new(),
                around: None,
            };
            let made = T::deserialize(&mut making);
            let chosen = making.chosen;
            if let Ok(value) = made {
                let new = |((of, variant), _): &(Chosen, _)| {
                    let made = self.made.get(of);
                    made.is_none_or(|made| !made.contains(variant))
                };
                if tried < 100 && !self.wanted.is_empty() && !chosen.iter().any(new) {
                    continue;
                }
                for ((of, variant), around) in chosen {
                    self.made.entry(of).or_default().insert(variant);
                    if let Some(around) = around {
                        self.inside.entry(around).or_default().insert(of);
                    }
                }
                return value;
            }
        }
        panic!("No value of {} came out.", std::any::type_name::<T>());
    }

    fn want(&mut self) {
        let made = self.made.iter();
        self.wanted = made
            .flat_map(|(of, made)| {
                let missing = open_variants(*of).filter(|v| !made.contains(v));
                missing.map(|variant| (*of, variant))
            })
            .collect();
        loop {
            let enums: BTreeSet<Enum> = self.wanted.iter().map(|(of, _)| *of).collect();
            let holding = self.inside.iter();
            let holding = holding.filter(|(_, inside)| !inside.is_disjoint(&enums));
            let holding: Vec<_> = holding.map(|(variant, _)| *variant).collect();
            let before = self.wanted.len();
            self.wanted.extend(holding);
            if self.wanted.len() == before {
                return;
            }
        }
    }

    /// The variants never made of the enums met, as `Enum::Variant`.
    pub fn missing(&self) -> Vec<String> {
        let all = self.made.iter();
        all.flat_map(|(of, made)| {
            let missing = open_variants(*of).filter(|v| !made.contains(v));
            missing.map(|variant| format!("{}::{variant}", of.0))
        })
        .collect()
    }

    /// The number of variants made.
    pub fn count(&self) -> usize {
        self.made.values().map(BTreeSet::len).sum()
    }
}

/// The variants of an enum a [`Maker`] makes.
fn open_variants((name, variants): Enum) -> impl Iterator<Item = &'static str> {
    let erased: &[&str] = if name == "Change" { &ERASED } else { &[] };
    variants.iter().copied().filter(|v| !erased.contains(v))
}

type Error = serde::de::value::Error;

/// One value in the making.
struct Making<'a> {
    maker: &'a Maker,
    rng: &'a mut Rng,
    depth: usize,
    /// Each variant chosen with the one around it.
    chosen: Vec<(Chosen, Option<Chosen>)>,
    around: Option<Chosen>,
}

impl Making<'_> {
    /// The length of a list, none where the value nests deep.
    fn length(&mut self) -> usize {
        match self.depth {
            0..12 => self.rng.below(4),
            12..20 => self.rng.below(2),
            _ => 0,
        }
    }

    fn text(&mut self) -> String {
        let known = !self.maker.texts.is_empty() && self.rng.below(2) == 0;
        match self.rng.below(40) {
            0 => "x".repeat(1_024),
            1 => vec!["w"; 2_000].join("+"),
            2 => format!("{}1{}", "(".repeat(300), ")".repeat(300)),
            _ if known => self.rng.pick(&self.maker.texts).clone(),
            _ => (*self.rng.pick(&TEXTS)).to_string(),
        }
    }

    fn id(&mut self) -> Uuid {
        if self.maker.ids.is_empty() || self.rng.below(8) == 0 {
            Uuid::from_u128(u128::from(self.rng.next() % 64))
        } else {
            *self.rng.pick(&self.maker.ids)
        }
    }

    fn deeper<T>(&mut self, make: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth > 40 {
            return Err(Error::custom("It nests too deep."));
        }
        self.depth += 1;
        let out = make(self);
        self.depth -= 1;
        out
    }
}

macro_rules! whole {
    ($($method:ident $visit:ident $type:ty),*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            let number = i64::from(*self.rng.pick(&WHOLE));
            let bound = i64::try_from(<$type>::MAX).unwrap_or(i64::MAX);
            visitor.$visit(<$type>::try_from(number.min(bound)).expect("it is in range"))
        })*
    };
}

impl<'de> Deserializer<'de> for &mut Making<'_> {
    type Error = Error;

    whole!(
        deserialize_i8 visit_i8 i8, deserialize_i16 visit_i16 i16,
        deserialize_i32 visit_i32 i32, deserialize_i64 visit_i64 i64,
        deserialize_u8 visit_u8 u8, deserialize_u16 visit_u16 u16,
        deserialize_u32 visit_u32 u32, deserialize_u64 visit_u64 u64
    );

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        // Names of faces read from a list, or from a text which nobody makes by chance.
        let wanted = (&visitor as &dyn Expected).to_string();
        if wanted == "a list of names" {
            return self.deserialize_seq(visitor);
        }
        match self.rng.below(4) {
            0 => visitor.visit_unit(),
            1 => visitor.visit_bool(true),
            2 => visitor.visit_f64(self.rng.number()),
            _ => visitor.visit_string(self.text()),
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(self.rng.below(2) == 0)
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_f64(visitor)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_f64(self.rng.number())
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_char('w')
    }

    /// Ids read a borrowed text, every other text an owned one.
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_string(self.id().to_string())
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_string(self.text())
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bytes(self.id().as_bytes())
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.depth > 20 || self.rng.below(3) == 0 {
            visitor.visit_none()
        } else {
            self.deeper(|making| visitor.visit_some(making))
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let length = self.length();
        self.deserialize_tuple(length, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        length: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deeper(|making| visitor.visit_seq(Items { making, length }))
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        length: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(length, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let length = self.length();
        self.deeper(|making| visitor.visit_map(Items { making, length }))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deeper(|making| visitor.visit_map(Fields { making, fields }))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let of = (name, variants);
        let all: Vec<&str> = open_variants(of).collect();
        let wanted = all.iter().copied();
        let wanted: Vec<&str> = wanted
            .filter(|v| self.maker.wanted.contains(&(of, *v)))
            .collect();
        let from = if wanted.is_empty() || self.rng.below(3) == 0 {
            &all
        } else {
            &wanted
        };
        let variant = *self.rng.pick(from);
        self.chosen.push(((of, variant), self.around));
        let around = self.around.replace((of, variant));
        let made = self.deeper(|making| visitor.visit_enum(Variant { making, variant }));
        self.around = around;
        made
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_string(self.text())
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }
}

struct Items<'a, 'b> {
    making: &'a mut Making<'b>,
    length: usize,
}

impl<'de> SeqAccess<'de> for Items<'_, '_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.length == 0 {
            return Ok(None);
        }
        self.length -= 1;
        seed.deserialize(&mut *self.making).map(Some)
    }
}

impl<'de> MapAccess<'de> for Items<'_, '_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        self.next_element_seed(seed)
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(&mut *self.making)
    }
}

struct Fields<'a, 'b> {
    making: &'a mut Making<'b>,
    fields: &'static [&'static str],
}

impl<'de> MapAccess<'de> for Fields<'_, '_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        let Some((field, rest)) = self.fields.split_first() else {
            return Ok(None);
        };
        self.fields = rest;
        seed.deserialize(StrDeserializer::new(field)).map(Some)
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(&mut *self.making)
    }
}

struct Variant<'a, 'b> {
    making: &'a mut Making<'b>,
    variant: &'static str,
}

impl<'de> EnumAccess<'de> for Variant<'_, '_> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<(T::Value, Self), Error> {
        let variant = seed.deserialize(StrDeserializer::<Error>::new(self.variant))?;
        Ok((variant, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_, '_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.making)
    }

    fn tuple_variant<V: Visitor<'de>>(self, length: usize, visitor: V) -> Result<V::Value, Error> {
        self.making.deserialize_tuple(length, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.making.deserialize_struct("", fields, visitor)
    }
}
