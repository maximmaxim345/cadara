//! Measure in the inspected root's frame, using the leaf's actual material.

use super::{Datum, GeometryKey, Inspection, Item, Kind, LookupError, Stale, Unavailable};
use model_io::measure::{measure_until, BodyProperties, Measurement, Target};
use modeling_module::occurrence::placed_shape;
use occara::shape::Stop;

#[derive(Debug)]
pub struct Properties {
    pub body: BodyProperties,
    pub mass_g: Result<f64, materials::Unweighed>,
}

impl Inspection<'_> {
    /// Read body properties in the inspected frame. Missing density affects only mass.
    ///
    /// # Errors
    /// The key no longer identifies a body or its properties cannot be computed.
    pub fn properties(&self, key: &GeometryKey) -> Result<Properties, LookupError> {
        let item = self.resolve(key, Kind::Body)?;
        let Item::Body(id, _) = &item else {
            return Err(Stale);
        };
        let body = BodyProperties::of(self.local_shape(&item)?)
            .ok_or(Unavailable)?
            .placed(&self.placement);
        let materials = materials::of_bodies(self.view, self.context.source, &self.model);
        let material = materials
            .into_iter()
            .find(|m| m.as_ref().is_some_and(|r| r.body == *id));
        let mass_g = materials::densities(&[material.flatten()]).and_then(|d| {
            let densities = vec![d[0]; body.solids.len()];
            body.mass(&densities)
                .map(|(grams, _)| grams)
                .ok_or(materials::Unweighed::Unowned)
        });
        Ok(Properties { body, mass_g })
    }

    fn target(&self, key: &GeometryKey) -> Result<Target, LookupError> {
        let item = self.resolve(key, key.kind())?;
        match &item {
            Item::Datum(_, Datum::Plane(frame)) => Ok(Target::Plane(frame.moved(&self.placement))),
            Item::Datum(_, Datum::Point(point)) => {
                Ok(Target::Point((self.placement * point).into()))
            }
            Item::Datum(_, Datum::Axis(_)) => Err(LookupError::UnsupportedAxis),
            _ => {
                let placed =
                    placed_shape(self.local_shape(&item)?, &self.placement).ok_or(Unavailable)?;
                if matches!(item, Item::Body(..)) {
                    return Ok(Target::Part(placed));
                }
                if let Some(face) = placed.as_face() {
                    return Ok(Target::Face(face));
                }
                if let Some(edge) = placed.as_edge() {
                    return Ok(Target::Edge(edge));
                }
                let point = placed.as_vertex().ok_or(Unavailable)?.point();
                Ok(Target::Point([point.x(), point.y(), point.z()]))
            }
        }
    }

    // A definition has its own coordinates, even inside its owning assembly.
    fn frame(&self) -> project::DataId {
        if self.context.path.is_empty() {
            self.context.source
        } else {
            self.context.primary
        }
    }

    /// Measure one or two targets in a common frame.
    ///
    /// # Errors
    /// A target is unavailable or unsupported, or the two picks refer to
    /// different snapshots, stages or coordinate frames.
    pub fn measure(
        &self,
        key: &GeometryKey,
        other: Option<(&Self, &GeometryKey)>,
        stop: &Stop,
    ) -> Result<Measurement, LookupError> {
        let mut targets = vec![self.target(key)?];
        if let Some((second, pick)) = other {
            if !std::ptr::eq(self.view, second.view)
                || self.context.document != second.context.document
                || self.context.stage != second.context.stage
                || self.frame() != second.frame()
            {
                return Err(Stale);
            }
            targets.push(second.target(pick)?);
        }
        Ok(measure_until(&targets, stop))
    }
}
