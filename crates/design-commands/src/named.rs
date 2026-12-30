//! Require a field name and a string tag for each object in an edit.
//!
//! Serde also accepts variant numbers and positional arrays. An integer
//! would select a different edit when an earlier variant was inserted.
//! Keep duplicate fields and the remaining map entries intact so the
//! derived parser can still reject duplicates and unknown fields.
use serde::de::{value::MapAccessDeserializer, DeserializeSeed, IntoDeserializer, MapAccess};

struct Fields<A> {
    input: A,
    tag: &'static str,
    reading_tag: bool,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Fields<A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        let Some(key) = self.input.next_key::<String>()? else {
            return Ok(None);
        };
        self.reading_tag = key == self.tag;
        seed.deserialize(key.into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, A::Error> {
        if self.reading_tag {
            let name = self.input.next_value::<String>()?;
            seed.deserialize(name.into_deserializer())
        } else {
            self.input.next_value_seed(seed)
        }
    }
}

pub fn fields<'de, A: MapAccess<'de>>(
    input: A,
    tag: &'static str,
) -> impl serde::Deserializer<'de, Error = A::Error> {
    MapAccessDeserializer::new(Fields {
        input,
        tag,
        reading_tag: false,
    })
}

// Use a private Serde mirror so callers always reach the same tag checks,
// even when calling Edit::deserialize directly. Describe the variants only
// once. Both the derived parser and the public schema see the same fields.
macro_rules! commands {
    ($tag:literal, $(#[$meta:meta])* pub enum $ty:ident {
        $(
            $(#[$variant_attr:meta])*
            $variant:ident {
                $(
                    $(#[doc = $doc:literal])*
                    $(#[serde($($rule:tt)*)])?
                    $(#[cfg_attr($($bound:tt)*)])*
                    $field:ident: $type:ty
                ),* $(,)?
            }
        ),* $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[cfg_attr(feature = "schema", serde(tag = $tag, rename_all = "snake_case", deny_unknown_fields))]
        pub enum $ty {
            $(
                $(#[$variant_attr])*
                $variant {
                    $(
                        $(#[doc = $doc])*
                        $(#[cfg_attr(feature = "schema", serde($($rule)*))])?
                        $(#[cfg_attr($($bound)*)])*
                        $field: $type,
                    )*
                },
            )*
        }

        const _: () = {
            use self::$ty as Command;
            #[derive(serde::Deserialize)]
            #[serde(remote = "Command", tag = $tag, rename_all = "snake_case", deny_unknown_fields)]
            enum Wire {
                $(
                    $variant {
                        $(
                            $(#[serde($($rule)*)])?
                            $field: $type,
                        )*
                    },
                )*
            }

            impl<'de> serde::Deserialize<'de> for Command {
                fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                    struct Object;
                    impl<'de> serde::de::Visitor<'de> for Object {
                        type Value = Command;

                        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                            out.write_str(concat!("an object with a string ", $tag))
                        }

                        fn visit_map<A: serde::de::MapAccess<'de>>(
                            self,
                            input: A,
                        ) -> Result<Command, A::Error> {
                            Wire::deserialize(crate::named::fields(input, $tag))
                        }
                    }
                    input.deserialize_map(Object)
                }
            }
        };
    };
}

pub(crate) use commands;
