//! The units a density shows in (`docs/specs/materials.md` section 1). A density is stored in kg/m³.

use modeling_module::expression::LengthUnit;
use modeling_module::number_text::format_significant;

/// A unit of density.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DensityUnit {
    GramPerCubicCentimeter,
    KilogramPerCubicMeter,
    PoundPerCubicInch,
}

/// Kilograms in a pound over cubic meters in a cubic inch, both exact by definition.
const POUND_PER_CUBIC_INCH: f64 = 0.453_592_37 / (0.0254 * 0.0254 * 0.0254);

impl DensityUnit {
    pub const ALL: [Self; 3] = [
        Self::GramPerCubicCentimeter,
        Self::KilogramPerCubicMeter,
        Self::PoundPerCubicInch,
    ];

    /// The unit densities show in where lengths show in `length`.
    #[must_use]
    pub const fn for_length(length: LengthUnit) -> Self {
        match length {
            LengthUnit::Millimeter | LengthUnit::Centimeter => Self::GramPerCubicCentimeter,
            LengthUnit::Meter => Self::KilogramPerCubicMeter,
            LengthUnit::Inch => Self::PoundPerCubicInch,
        }
    }

    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::GramPerCubicCentimeter => "g/cm³",
            Self::KilogramPerCubicMeter => "kg/m³",
            Self::PoundPerCubicInch => "lb/in³",
        }
    }

    /// One of the unit in kg/m³.
    #[must_use]
    pub const fn factor(self) -> f64 {
        match self {
            Self::GramPerCubicCentimeter => 1000.0,
            Self::KilogramPerCubicMeter => 1.0,
            Self::PoundPerCubicInch => POUND_PER_CUBIC_INCH,
        }
    }

    /// The density of PLA in this unit, for a field that takes no text.
    #[must_use]
    pub const fn example(self) -> &'static str {
        match self {
            Self::GramPerCubicCentimeter => "1.24",
            Self::KilogramPerCubicMeter => "1240",
            Self::PoundPerCubicInch => "0.0448",
        }
    }

    /// Why a density outside what a material stores is refused, in this unit.
    #[must_use]
    pub const fn range_error(self) -> &'static str {
        match self {
            Self::GramPerCubicCentimeter => "A density is above 0 and at most 50 g/cm³.",
            Self::KilogramPerCubicMeter => "A density is above 0 and at most 50,000 kg/m³.",
            Self::PoundPerCubicInch => "A density is above 0 and at most 1.806 lb/in³.",
        }
    }
}

/// A density in kg/m³ with its unit: "1.24 g/cm³".
#[must_use]
pub fn density_text(density: f64, unit: DensityUnit) -> String {
    let mut text = format_significant(density / unit.factor(), 4);
    if unit == DensityUnit::GramPerCubicCentimeter {
        // "2.7" would look less exact than the "1.24" listed above it.
        let point = text.find('.').unwrap_or_else(|| {
            text.push('.');
            text.len() - 1
        });
        while text.len() < point + 3 {
            text.push('0');
        }
    }
    format!("{text} {}", unit.suffix())
}
