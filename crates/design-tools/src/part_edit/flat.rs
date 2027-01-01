//! How a body of bent sheet is laid flat, as the Flat pattern dialog saves it.
use super::{json, problem, solids::built_body, Edit, Error, PersistentData, Tx, Value};
use design_commands::part_edit::FlatBase;
use model_io::flat::unfold::{DoubtKind, Unfolded};
use model_io::path2::bounds;
use modeling_module::{
    expression::LengthUnit,
    flat_pattern::{BendAllowance, KFactor},
    persistent_data::BuiltModel,
    tool::bodies,
    topo::name::TopoRef,
};
use std::collections::BTreeMap;
use texts::untranslated;
use uuid::Uuid;

const fn name(doubt: DoubtKind) -> &'static str {
    match doubt {
        DoubtKind::Wider(_) => "opening_across_bend",
        DoubtKind::Slanted => "slanted_opening",
        DoubtKind::SlantedRim => "slanted_rim",
        DoubtKind::AtRim => "opening_at_rim",
        DoubtKind::Shared => "shared_opening",
        DoubtKind::NoRelief => "bends_meet",
        DoubtKind::PastRim => "material_past_rim",
        DoubtKind::Thinner => "thinner_rim",
        DoubtKind::Volume { .. } => "other_volume",
        DoubtKind::OtherPieces(_) => "other_pieces",
    }
}

/// The flat sheet a designer has to look at before it is cut.
fn report(sheet: &Unfolded) -> Value {
    let [low, high] = bounds(&sheet.flat.cut).unwrap_or_default();
    let bends: Vec<_> = (sheet.bends.iter())
        .map(|bend| {
            json!({"angle_deg":bend.angle.to_degrees(),"inside_radius_mm":bend.radius,
                "direction":if bend.up { "up" } else { "down" }})
        })
        .take(design_commands::PAGE_SIZE)
        .collect();
    let mut warnings = BTreeMap::new();
    for doubt in &sheet.doubts {
        *warnings.entry(name(doubt.kind)).or_insert(0) += 1;
    }
    json!({"size_mm":[high[0] - low[0], high[1] - low[1]],"thickness_mm":sheet.thickness,
        "bend_count":sheet.bends.len(),"bends":bends,"warnings":warnings})
}

/// Saves the choices only when the body lies flat with them, as the dialog does. `picked` is the
/// face the command names.
pub(super) fn edit(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    picked: Option<TopoRef>,
) -> Result<(Uuid, Vec<Tx>, Value), Error> {
    let Edit::SetFlatPattern {
        body_step,
        k_factor,
        base,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let body = built_body(part, model, body_step)?;
    let mut pattern = part
        .flat_pattern_in(model, &body.id)
        .map_or_default(|(_, saved)| saved.clone());
    if let Some(share) = k_factor {
        pattern.bend = BendAllowance::KFactor(KFactor::new(*share).ok_or(Error::Invalid)?);
    }
    match (base, picked) {
        (None, None) => {}
        (Some(FlatBase::Largest {}), None) => pattern.base = None,
        (Some(FlatBase::Face { .. }), Some(face)) => pattern.base = Some(face),
        _ => return Err(Error::Invalid),
    }
    let writes = bodies::lay_flat(part, model, &body.id, &pattern).into_persistent();
    let face = pattern
        .base
        .as_ref()
        .map(|base| {
            bodies::base_face(model, &body.shape, base).ok_or_else(|| {
                problem(untranslated(
                    "The base face is not on this body. Pick one of its flat faces.",
                ))
            })
        })
        .transpose()?;
    let share = pattern.bend.k_factor();
    let sheet = Unfolded::of(&body.shape, face.as_ref(), share)
        .map_err(|refusal| Error::Design(refusal.text(LengthUnit::Millimeter)))?;
    // A body that can't lie flat has the same choices as one nobody chose any for.
    if writes.is_empty() {
        return Err(Error::Unchanged(untranslated(
            "The body is laid flat with these choices already.",
        )));
    }
    let mut result = report(&sheet);
    // The face saved before is gone, and one like it stands in for it.
    let base = pattern.base.as_ref();
    if base.is_some_and(|base| bodies::base_repaired_by(model, base).is_some()) {
        result["warnings"]["base_face_repaired"] = json!(1);
    }
    result["object"] = json!(body.id.step);
    result["k_factor"] = json!(share);
    result["base"] = json!(if face.is_some() { "face" } else { "largest" });
    Ok((body.id.step, writes, result))
}
