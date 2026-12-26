//! The materials the app ships (`docs/specs/materials.md` section 4). Using one copies it into
//! the project's library under its id, so a project never depends on this list.

use crate::look::Look;
use crate::Material;
use uuid::{uuid, Uuid};

/// A material of the built in list. Its id never changes and is never reused, its values may
/// change in a later version, which changes no project that copied it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuiltIn {
    pub id: Uuid,
    pub name: &'static str,
    /// kg/m³, for a solid part at room temperature.
    pub density: f64,
    /// The base color as an sRGB hex code, as the spec gives it.
    pub srgb: &'static str,
    /// The stored base color, linear Rec.709.
    pub base_color: [f64; 3],
    pub base_metalness: f64,
    pub specular_roughness: f64,
    /// Transparent in reality, opaque until the look has transmission, which its tip says.
    pub draws_opaque_for_now: bool,
    /// Sold as filament or resin for 3D printers.
    pub for_printing: bool,
}

impl BuiltIn {
    /// The material a project copies on first use: the built in values only.
    #[must_use]
    pub fn material(&self) -> Material {
        Material {
            id: self.id,
            name: self.name.to_string(),
            density: Some(self.density),
            look: Look {
                base_color: self.base_color,
                base_metalness: self.base_metalness,
                specular_roughness: self.specular_roughness,
            },
            deleted: false,
        }
    }
}

/// The built in material with `id`.
#[must_use]
pub fn built_in(id: Uuid) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|m| m.id == id)
}

/// The built in material named `name`, ignoring case.
#[must_use]
pub fn built_in_named(name: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|m| m.name.eq_ignore_ascii_case(name))
}

/// Every built in material, in the order of the spec's table.
pub const BUILT_IN: &[BuiltIn] = &[
    BuiltIn {
        id: uuid!("0bde1447-db36-4322-9228-e4c800b784d9"),
        name: "PLA",
        density: 1240.0,
        srgb: "#E6E2D8",
        base_color: [0.791, 0.761, 0.687],
        base_metalness: 0.0,
        specular_roughness: 0.45,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("d90ea946-0d5b-4801-b0b8-74d3712a3bf7"),
        name: "PETG",
        density: 1270.0,
        srgb: "#B4C6CF",
        base_color: [0.456, 0.565, 0.624],
        base_metalness: 0.0,
        specular_roughness: 0.25,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("11c5fcd2-ecc7-4ce7-bf4f-09612f5db88c"),
        name: "ABS",
        density: 1040.0,
        srgb: "#3C3C3C",
        base_color: [0.045, 0.045, 0.045],
        base_metalness: 0.0,
        specular_roughness: 0.5,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("e43d7b3d-bbf9-4134-948e-aad15800ba14"),
        name: "ASA",
        density: 1070.0,
        srgb: "#D8D8CF",
        base_color: [0.687, 0.687, 0.624],
        base_metalness: 0.0,
        specular_roughness: 0.6,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("34cd63e2-91a4-4073-b140-4bf71ca44ac8"),
        name: "TPU 95A",
        density: 1220.0,
        srgb: "#303036",
        base_color: [0.030, 0.030, 0.037],
        base_metalness: 0.0,
        specular_roughness: 0.7,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("787d5d10-c4c7-41cd-8989-bbeffa9dec4c"),
        name: "Nylon (PA12)",
        density: 1010.0,
        srgb: "#5C5C5C",
        base_color: [0.107, 0.107, 0.107],
        base_metalness: 0.0,
        specular_roughness: 0.8,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("366935c4-0109-43cc-a727-2c72e5e054d1"),
        name: "Resin (standard)",
        density: 1150.0,
        srgb: "#8C8C8C",
        base_color: [0.262, 0.262, 0.262],
        base_metalness: 0.0,
        specular_roughness: 0.35,
        draws_opaque_for_now: false,
        for_printing: true,
    },
    BuiltIn {
        id: uuid!("d57f4170-def5-439a-819b-bd66e7ce7c76"),
        name: "Polycarbonate",
        density: 1200.0,
        srgb: "#D2DADF",
        base_color: [0.644, 0.701, 0.738],
        base_metalness: 0.0,
        specular_roughness: 0.15,
        draws_opaque_for_now: true,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("28da72ae-6467-4ff4-92c1-1e74047e928e"),
        name: "Acrylic (PMMA)",
        density: 1190.0,
        srgb: "#DEE7EB",
        base_color: [0.730, 0.799, 0.831],
        base_metalness: 0.0,
        specular_roughness: 0.05,
        draws_opaque_for_now: true,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("5113fcd9-b8f2-452b-9619-f71d3ffda6d3"),
        name: "Acetal (POM)",
        density: 1410.0,
        srgb: "#EDECE6",
        base_color: [0.847, 0.839, 0.791],
        base_metalness: 0.0,
        specular_roughness: 0.4,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("54a8e8c0-c441-48ed-b4c4-20d6c5f88d44"),
        name: "Plastic (generic)",
        density: 1200.0,
        srgb: "#B4B4B4",
        base_color: [0.456, 0.456, 0.456],
        base_metalness: 0.0,
        specular_roughness: 0.5,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("6102c142-8993-4276-8316-a957d95e3543"),
        name: "Aluminium 6061",
        density: 2700.0,
        srgb: "#F5F6F6",
        base_color: [0.916, 0.923, 0.924],
        base_metalness: 1.0,
        specular_roughness: 0.35,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("75163e17-f310-4b8e-beea-3f8a956f7f6e"),
        name: "Steel",
        density: 7850.0,
        srgb: "#C0BEBB",
        base_color: [0.530, 0.513, 0.494],
        base_metalness: 1.0,
        specular_roughness: 0.4,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("2bdad88b-95ec-4343-9422-ac5d8504d52c"),
        name: "Stainless steel 304",
        density: 7930.0,
        srgb: "#D6D1CB",
        base_color: [0.669, 0.639, 0.598],
        base_metalness: 1.0,
        specular_roughness: 0.3,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("c0e2fcd7-400f-4366-9dd0-b978a15f2d95"),
        name: "Brass",
        density: 8500.0,
        srgb: "#F5E4AE",
        base_color: [0.910, 0.778, 0.423],
        base_metalness: 1.0,
        specular_roughness: 0.3,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("0deb8490-634a-434a-845b-8128130e294a"),
        name: "Copper",
        density: 8940.0,
        srgb: "#F7CFBF",
        base_color: [0.932, 0.623, 0.522],
        base_metalness: 1.0,
        specular_roughness: 0.3,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("344c3461-5391-4d62-b247-66f8129310b1"),
        name: "Titanium (Ti-6Al-4V)",
        density: 4430.0,
        srgb: "#B1AAA2",
        base_color: [0.441, 0.400, 0.361],
        base_metalness: 1.0,
        specular_roughness: 0.4,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("c6139ad1-f0a3-4aaa-81de-77f0009429f4"),
        name: "Oak",
        density: 700.0,
        srgb: "#A87A45",
        base_color: [0.392, 0.195, 0.060],
        base_metalness: 0.0,
        specular_roughness: 0.6,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("23dc511e-aeaa-4b8f-b0ab-d184cbd8aca8"),
        name: "Pine",
        density: 500.0,
        srgb: "#D8B98A",
        base_color: [0.687, 0.485, 0.254],
        base_metalness: 0.0,
        specular_roughness: 0.6,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("37c82fa0-e47f-4ff1-bcbd-c92f27109218"),
        name: "Birch plywood",
        density: 680.0,
        srgb: "#DEC8A0",
        base_color: [0.730, 0.578, 0.352],
        base_metalness: 0.0,
        specular_roughness: 0.6,
        draws_opaque_for_now: false,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("1494afd5-be42-48e0-892c-597104e014f0"),
        name: "Glass",
        density: 2500.0,
        srgb: "#C9D9DC",
        base_color: [0.584, 0.694, 0.716],
        base_metalness: 0.0,
        specular_roughness: 0.05,
        draws_opaque_for_now: true,
        for_printing: false,
    },
    BuiltIn {
        id: uuid!("d7fd7af7-28eb-4ce8-bc1d-46c1b700a95f"),
        name: "Rubber",
        density: 1150.0,
        srgb: "#1E1E1E",
        base_color: [0.013, 0.013, 0.013],
        base_metalness: 0.0,
        specular_roughness: 0.85,
        draws_opaque_for_now: false,
        for_printing: false,
    },
];
