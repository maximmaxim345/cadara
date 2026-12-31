//! What the commands for sheet metal take.
use super::{given, inputs::sizes};
use serde::{Deserialize, Serialize};

/// Which way a sheet gets its width from the plane of its sketch.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WidthSide {
    #[default]
    One,
    Symmetric,
    Other,
}

/// Where the bend of a flange starts: at the edge, or behind it so that nothing passes it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlangePosition {
    #[default]
    Beyond,
    Flush,
}

crate::named::commands! { "kind",
/// The cut beside a bend that ends within the sheet.
pub enum Relief {
    None {},
    Square {
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        width_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        depth_mm: Option<f64>,
    },
    Round {
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        width_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        depth_mm: Option<f64>,
    },
}
}

impl Relief {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::None {} => true,
            Self::Square { width_mm, depth_mm } | Self::Round { width_mm, depth_mm } => {
                sizes([*width_mm, *depth_mm])
            }
        }
    }
}
