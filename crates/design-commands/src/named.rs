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

/// Rename a variant the way Serde's `snake_case` does.
pub fn snake(variant: &str) -> String {
    let mut name = String::with_capacity(variant.len() + 4);
    for (index, c) in variant.char_indices() {
        if index > 0 && c.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(c.to_ascii_lowercase());
    }
    name
}

/// Reads a part of an edit without a tag, which must name its fields as well.
///
/// The field may be missing with `default`, but an explicit null is refused.
pub fn object<'de, T: serde::Deserialize<'de>, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    struct Named<T>(std::marker::PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for Named<T> {
        type Value = T;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str(texts::untranslated("an object with named fields"))
        }

        fn visit_map<A: MapAccess<'de>>(self, input: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(input))
        }
    }
    input
        .deserialize_map(Named(std::marker::PhantomData))
        .map(Some)
}

// Use a private Serde mirror so callers always reach the same tag checks,
// even when calling Edit::deserialize directly. Describe the variants only
// once. Both the derived parser and the public schema see the same fields.
//
// A leading name also lists the variants without their fields, so that each
// variant can state what holds for the command as a whole.
macro_rules! commands {
    ($(#[$action_meta:meta])* $action:ident, $tag:literal, $(#[$meta:meta])* pub enum $ty:ident {
        $(
            $(#[$variant_attr:meta])*
            $variant:ident { $($body:tt)* }
        ),* $(,)?
    }) => {
        crate::named::commands! { $tag, $(#[$meta])* pub enum $ty {
            $( $(#[$variant_attr])* $variant { $($body)* }, )*
        } }

        $(#[$action_meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $action {
            $($variant,)*
        }

        impl $action {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The tag of the command on the wire.
            #[must_use]
            pub fn name(self) -> String {
                crate::named::snake(match self {
                    $(Self::$variant => stringify!($variant),)*
                })
            }
        }

        impl $ty {
            #[must_use]
            pub const fn action(&self) -> $action {
                match self {
                    $(Self::$variant { .. } => $action::$variant,)*
                }
            }
        }
    };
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

        // Serde makes an enum without variants for the fields of a variant that has none.
        #[allow(clippy::empty_enums)]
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
