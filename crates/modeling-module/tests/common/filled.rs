//! Values of saved types with every field filled, those added later too, since serde names the
//! fields and variants of a type to whatever it reads from.

use serde::de::value::Error;
use serde::de::{
    DeserializeOwned, DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde::{forward_to_deserialize_any, Deserializer};
use std::cell::{Cell, RefCell};

/// A value of `T` for each `round`, whose enum `name` is the variant `picked` wherever it occurs
/// first. `None` where `T` refuses the value.
pub fn filled<T: DeserializeOwned>(round: u64, name: &str, picked: &str) -> Option<T> {
    let state = State {
        random: Cell::new(0x2545_f491_4f6c_dd1d ^ (round + 1)),
        name,
        picked: Cell::new(Some(picked)),
        variants: RefCell::default(),
    };
    T::deserialize(Filler {
        state: &state,
        depth: 0,
    })
    .ok()
}

/// The names of the variants of the enum `name` that `T` holds.
pub fn variants_of<T: DeserializeOwned>(name: &str) -> Vec<&'static str> {
    (0..100)
        .find_map(|round| {
            let state = State {
                random: Cell::new(0x2545_f491_4f6c_dd1d ^ (round + 1)),
                name,
                picked: Cell::new(None),
                variants: RefCell::default(),
            };
            let _ = T::deserialize(Filler {
                state: &state,
                depth: 0,
            });
            let variants = state.variants.take();
            (!variants.is_empty()).then_some(variants)
        })
        .expect("the type holds the enum")
}

struct State<'a> {
    random: Cell<u64>,
    name: &'a str,
    picked: Cell<Option<&'a str>>,
    variants: RefCell<Vec<&'static str>>,
}

#[derive(Clone, Copy)]
struct Filler<'a> {
    state: &'a State<'a>,
    depth: usize,
}

impl<'a> Filler<'a> {
    fn pick(self, n: usize) -> usize {
        let mut x = self.state.random.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state.random.set(x);
        usize::try_from(x % n as u64).expect("below n")
    }

    const fn deeper(self) -> Self {
        Self {
            depth: self.depth + 1,
            ..self
        }
    }

    /// Whether lists and options still get an element, so recursive types end.
    const fn room(self) -> bool {
        self.depth < 8
    }

    const fn items(self, left: usize) -> Items<'a> {
        Items { filler: self, left }
    }
}

struct Items<'a> {
    filler: Filler<'a>,
    left: usize,
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.filler.deeper()).map(Some)
    }
}

impl<'de> MapAccess<'de> for Items<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        self.next_element_seed(seed)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(self.filler.deeper())
    }
}

macro_rules! small_numbers {
    ($($method:ident)*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            self.deserialize_u64(visitor)
        })*
    };
}

impl<'de> Deserializer<'de> for Filler<'_> {
    type Error = Error;

    /// What takes more than one kind of value is a list, like the names a name was made from.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(self.pick(2) == 1)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_u64(3 + self.pick(5) as u64)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_f64(0.5 + self.pick(40) as f64 / 4.0)
    }

    /// Ids read a `str`, other texts a `String`.
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let id = (0..2).fold(0_u128, |id, _| (id << 64) | self.pick(usize::MAX) as u128);
        visitor.visit_string(uuid::Uuid::from_u128(id).to_string())
    }

    /// Also the hash an attachment goes by.
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let digits = (0..64).map(|_| char::from(b"0123456789abcdef"[self.pick(16)]));
        visitor.visit_string(digits.collect())
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.room() && self.pick(4) != 0 {
            visitor.visit_some(self.deeper())
        } else {
            visitor.visit_none()
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(usize::from(self.room())))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(len))
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(len))
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_map(self.items(usize::from(self.room())))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(fields.len()))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if self.depth > 40 {
            return Err(serde::de::Error::custom(format!("{name} nests too deep")));
        }
        let mut index = self.pick(variants.len());
        if name == self.state.name {
            *self.state.variants.borrow_mut() = variants.to_vec();
            if let Some(picked) = self.state.picked.take() {
                index = (variants.iter().position(|variant| *variant == picked))
                    .expect("the enum has the variant");
            }
        }
        visitor.visit_enum(Variant {
            variant: variants[index],
            filler: self.deeper(),
        })
    }

    small_numbers! {
        deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64
        deserialize_u8 deserialize_u16 deserialize_u32
    }

    forward_to_deserialize_any! { f32 char bytes byte_buf identifier ignored_any }
}

struct Variant<'a> {
    variant: &'static str,
    filler: Filler<'a>,
}

impl<'de> EnumAccess<'de> for Variant<'_> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let variant = seed.deserialize(self.variant.into_deserializer())?;
        Ok((variant, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.filler)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(self.filler.items(len))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_seq(self.filler.items(fields.len()))
    }
}
