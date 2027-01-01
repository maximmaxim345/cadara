//! Candidate enumeration and revalidation share the same identity rules.

use super::{
    unique, Ambiguous, GeometryKey, Inspection, LookupError, Stale, TooLarge, Unavailable,
};
use design_commands::{GeometryFilter, GeometryType};
use modeling_module::{
    body::{BodyId, PieceMark},
    operation::{
        datum_axis::WorldLine,
        sketch::{ResolvedFrame, Sketch},
    },
    persistent_data::BuiltModel,
    profile::{build_profile, Profile, ProfileRegion, RegionRef},
    step_error::{ListPick, LostPick},
    topo::name::{
        Fingerprint, GeometryKey as Geometry, RefSelector, SubshapeKind, TopoName, TopoRef,
    },
};
use nalgebra::Point3;
use occara::shape::Shape;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Body,
    Topology(SubshapeKind),
    Datum,
    Region(Uuid),
    Lost,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Datum {
    Plane(ResolvedFrame),
    Point(Point3<f64>),
    Axis(WorldLine),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Body(BodyId, Option<PieceMark>),
    Subshape {
        reference: TopoRef,
        body: Option<BodyId>,
    },
    Datum(Uuid, Datum),
    Region(ProfileRegion),
    Lost(LostPick),
}

fn seed(id: &BodyId) -> usize {
    id.seed.as_ref().map_or(0, TopoName::heap_size)
}

fn names(items: &[TopoName]) -> usize {
    size_of_val(items) + items.iter().map(TopoName::heap_size).sum::<usize>()
}

fn reference_bytes(reference: &TopoRef) -> usize {
    let extra = match &reference.selector {
        RefSelector::Near(place) => size_of_val(&**place) + size_of_val(&place.sides[..]),
        _ => 0,
    };
    reference.name.heap_size() + names(&reference.adjacency) + extra
}

impl Item {
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self {
            Self::Body(..) => Kind::Body,
            Self::Subshape { reference, .. } => Kind::Topology(reference.name.kind),
            Self::Datum(..) => Kind::Datum,
            Self::Region(r) => Kind::Region(r.key.sketch),
            Self::Lost(_) => Kind::Lost,
        }
    }

    pub(super) fn heap_size(&self) -> usize {
        match self {
            Self::Body(id, mark) => {
                seed(id) + mark.as_ref().map_or(0, |m| seed(&m.body) + names(&m.faces))
            }
            Self::Subshape { reference, body } => {
                reference_bytes(reference) + body.as_ref().map_or(0, seed)
            }
            Self::Datum(..) => 0,
            Self::Region(r) => {
                size_of_val(&r.key.boundary[..])
                    + size_of_val(&r.outer.fragments[..])
                    + size_of_val(&r.holes[..])
                    + r.holes
                        .iter()
                        .map(|h| size_of_val(&h.fragments[..]))
                        .sum::<usize>()
            }
            Self::Lost(lost) => match &lost.pick {
                ListPick::Body(id) => seed(id),
                ListPick::Region(r) => {
                    size_of_val(&**r)
                        + size_of_val(&r.key.boundary[..])
                        + size_of_val(&r.boundary[..])
                        + size_of_val(&r.accepted[..])
                        + r.accepted
                            .iter()
                            .map(|key| size_of_val(&key.boundary[..]))
                            .sum::<usize>()
                }
                ListPick::Subshape(r) => size_of_val(&**r) + reference_bytes(r),
                ListPick::Step(_) | ListPick::SketchItem(_) => 0,
            },
        }
    }
}

fn contains(shape: &Shape, kind: SubshapeKind, target: &Shape) -> bool {
    match kind {
        SubshapeKind::Face => shape.faces().any(|f| Shape::from_face(&f).is_same(target)),
        SubshapeKind::Edge => shape.edges().any(|e| Shape::from_edge(&e).is_same(target)),
        SubshapeKind::Vertex => shape
            .vertices()
            .any(|v| Shape::from_vertex(&v).is_same(target)),
    }
}

/// Match only the live name, fragment geometry and neighbors. The editor's
/// repair path can choose a nearby replacement, which is unsafe for a new pick.
///
/// # Errors
/// The reference lacks a single known shape or has no unique exact match.
pub fn exact_subshape<'a>(model: &'a BuiltModel, r: &TopoRef) -> Result<&'a Shape, LookupError> {
    if !matches!(r.selector, RefSelector::Single)
        || matches!(r.fingerprint.geometry, Geometry::Unknown)
    {
        return Err(Unavailable);
    }
    let matches = model
        .names
        .resolve(&r.name)
        .iter()
        .filter(|s| s.fingerprint == r.fingerprint)
        .filter(|s| model.neighbors().of(&s.shape) == r.adjacency);
    Ok(&unique(matches)?.shape)
}

/// The face, edge or vertex of a body in `earlier` with the name of `picked`, a pick in a later
/// state of the same Part. It can lie elsewhere there. Of several pieces the nearest one.
pub fn same_name(earlier: &BuiltModel, picked: &TopoRef) -> Option<TopoRef> {
    let apart = |shape: &Fingerprint| shape.distance(&picked.fingerprint);
    let live = earlier.names.resolve(&picked.name).iter();
    let shape = &live
        .min_by(|a, b| apart(&a.fingerprint).total_cmp(&apart(&b.fingerprint)))?
        .shape;
    let kind = picked.name.kind;
    let bodies = &earlier.bodies;
    bodies.iter().find(|b| contains(&b.shape, kind, shape))?;
    let neighbors = earlier.neighbors();
    Some(neighbors.placed(neighbors.reference(shape)?, shape))
}

fn keeps(filter: &GeometryFilter, geometry: Geometry) -> bool {
    let (kind, radii) = match geometry {
        Geometry::Plane { .. } => (Some(GeometryType::Plane), [None; 2]),
        Geometry::Cylinder { radius, .. } => (Some(GeometryType::Cylinder), [Some(radius), None]),
        Geometry::Cone { .. } => (Some(GeometryType::Cone), [None; 2]),
        Geometry::Sphere { radius } => (Some(GeometryType::Sphere), [Some(radius), None]),
        Geometry::Torus { major, minor, .. } => {
            (Some(GeometryType::Torus), [Some(major), Some(minor)])
        }
        Geometry::OtherSurface => (Some(GeometryType::OtherSurface), [None; 2]),
        Geometry::Line { .. } => (Some(GeometryType::Line), [None; 2]),
        Geometry::Circle { radius, .. } => (Some(GeometryType::Circle), [Some(radius), None]),
        Geometry::OtherCurve => (Some(GeometryType::OtherCurve), [None; 2]),
        Geometry::Point | Geometry::Unknown => (None, [None; 2]),
    };
    (filter.geometry.is_none() || filter.geometry == kind)
        && (filter.radius_mm.is_none()
            || radii.into_iter().flatten().any(|r| filter.takes_radius(r)))
}

fn profile(id: Uuid, sketch: &Sketch) -> Result<Profile, LookupError> {
    let profile = build_profile(id, sketch);
    if profile.too_large {
        return Err(TooLarge);
    }
    Ok(profile)
}

impl Inspection<'_> {
    fn datums(&self) -> impl Iterator<Item = (Uuid, Datum)> + '_ {
        let planes = self
            .model
            .datum_frames
            .iter()
            .map(|(id, f)| (*id, Datum::Plane(f.clone())));
        let points = self
            .model
            .datum_points
            .iter()
            .map(|(id, p)| (*id, Datum::Point(*p)));
        let axes = self
            .model
            .datum_axes
            .iter()
            .map(|(id, a)| (*id, Datum::Axis(*a)));
        planes.chain(points).chain(axes)
    }

    fn walked_sketch(&self, id: Uuid) -> Result<&Sketch, LookupError> {
        let (_, sketch) = unique(self.model.sketches.iter().filter(|(step, _)| *step == id))?;
        Ok(sketch)
    }

    // Build the profile once for the whole selection. Record the same
    // boundaries and sketch pattern metadata as a pick in the viewport.
    pub(crate) fn pick_regions(
        &self,
        id: Uuid,
        checked: &Sketch,
        keys: &[&GeometryKey],
    ) -> Result<Vec<RegionRef>, LookupError> {
        // The walked sketch must be the same bounded input that History
        // can reproduce. Check all handles before splitting any curves.
        if self.walked_sketch(id)? != checked {
            return Err(Stale);
        }
        for key in keys {
            self.check(key, Kind::Region(id))?;
        }
        let profile = profile(id, checked)?;
        let mut picks = Vec::with_capacity(keys.len());
        for key in keys {
            let Item::Region(region) = &key.item else {
                return Err(Stale);
            };
            // Picking a letter would select a whole text and needs separate evidence.
            if region.text.is_some()
                || Self::region(&profile.regions, region)? != key.item
                || picks.iter().any(|r: &RegionRef| r.key == region.key)
            {
                return Err(Stale);
            }
            picks.push(profile.pick(region, region.probe));
        }
        Ok(checked.region_picks(id, picks))
    }

    /// Read a bounded page in registration order. The authority binds the offset
    /// to the snapshot and complete query, and issues handles only for this page.
    ///
    /// # Errors
    /// The requested items cannot be identified uniquely or the sketch
    /// exceeds the region limit.
    pub fn page(
        &self,
        kind: Kind,
        offset: usize,
    ) -> Result<(Vec<GeometryKey>, Option<usize>), LookupError> {
        self.page_of(kind, &GeometryFilter::default(), offset)
    }

    /// Like [`Inspection::page`], for the bodies and subshapes `filter` keeps. The offset
    /// counts only those.
    ///
    /// # Errors
    /// Like [`Inspection::page`].
    pub fn page_of(
        &self,
        kind: Kind,
        filter: &GeometryFilter,
        offset: usize,
    ) -> Result<(Vec<GeometryKey>, Option<usize>), LookupError> {
        let model = &self.model;
        match kind {
            Kind::Body => {
                let bodies = model
                    .bodies
                    .iter()
                    .filter(|b| filter.step.is_none_or(|step| b.id.step == step));
                self.collect_page(bodies, offset, |body| self.body(&body.id))
            }
            Kind::Topology(want) => {
                if !model.occurrences.is_empty() {
                    return Err(Stale);
                }
                let inside = filter.body_step.map(|step| self.shapes_of(step, want));
                let shapes = model
                    .names
                    .named()
                    .filter(|(name, _)| name.kind == want)
                    .filter(|(name, _)| filter.step.is_none_or(|step| name.step == step))
                    .flat_map(|(name, live)| {
                        live.iter()
                            .filter(move |s| model.names.name_of(&s.shape) == Some(name))
                    })
                    .filter(|s| keeps(filter, s.fingerprint.geometry))
                    .filter(|s| {
                        inside.as_ref().is_none_or(|shapes| {
                            shapes
                                .get(&s.shape.identity_hash())
                                .is_some_and(|alike| alike.iter().any(|b| b.is_same(&s.shape)))
                        })
                    });
                self.collect_page(shapes, offset, |live| self.subshape(&live.shape))
            }
            Kind::Datum => self.collect_page(self.datums(), offset, |(id, _)| self.datum(id)),
            Kind::Region(id) => {
                let regions = profile(id, self.walked_sketch(id)?)?.regions;
                self.collect_page(regions.iter(), offset, |r| Self::region(&regions, r))
            }
            Kind::Lost => self.collect_page(model.lost_picks.iter(), offset, |p| self.lost(p)),
        }
    }

    /// The subshapes of the bodies `step` made, by the hash of their identity.
    fn shapes_of(&self, step: Uuid, kind: SubshapeKind) -> HashMap<u64, Vec<Shape>> {
        let mut found: HashMap<_, Vec<_>> = HashMap::new();
        let bodies = self.model.bodies.iter().filter(|b| b.id.step == step);
        for body in bodies {
            let shapes: Vec<_> = match kind {
                SubshapeKind::Face => body.shape.faces().map(|f| Shape::from_face(&f)).collect(),
                SubshapeKind::Edge => body.shape.edges().map(|e| Shape::from_edge(&e)).collect(),
                SubshapeKind::Vertex => {
                    let vertices = body.shape.vertices();
                    vertices.map(|v| Shape::from_vertex(&v)).collect()
                }
            };
            for shape in shapes {
                found.entry(shape.identity_hash()).or_default().push(shape);
            }
        }
        found
    }

    fn collect_page<T>(
        &self,
        items: impl Iterator<Item = T>,
        offset: usize,
        evidence: impl Fn(T) -> Result<Item, LookupError>,
    ) -> Result<(Vec<GeometryKey>, Option<usize>), LookupError> {
        let (rows, next) = super::page(items, offset);
        let keys = rows
            .into_iter()
            .map(|row| {
                let key = GeometryKey {
                    context: self.context.clone(),
                    item: evidence(row)?,
                };
                if key.retained_bytes() > 64 * 1024 {
                    return Err(TooLarge);
                }
                Ok(key)
            })
            .collect::<Result<_, _>>()?;
        Ok((keys, next))
    }

    fn subshape(&self, shape: &Shape) -> Result<Item, LookupError> {
        let reference = self.model.neighbors().reference(shape).ok_or(Stale)?;
        let kind = reference.name.kind;
        let actual = exact_subshape(&self.model, &reference)?;
        if !actual.is_same(shape) {
            return Err(Stale);
        }
        let mut bodies = self
            .model
            .bodies
            .iter()
            .filter(|b| contains(&b.shape, kind, shape));
        let body = bodies.next().map(|b| b.id.clone());
        if bodies.next().is_some() {
            return Err(Ambiguous);
        }
        Ok(Item::Subshape { reference, body })
    }

    fn body(&self, id: &BodyId) -> Result<Item, LookupError> {
        let body = unique(self.model.bodies.iter().filter(|b| b.id == *id))?;
        Ok(Item::Body(body.id.clone(), self.model.piece_mark(id)))
    }

    fn datum(&self, id: Uuid) -> Result<Item, LookupError> {
        let (_, datum) = unique(self.datums().filter(|(now, _)| *now == id))?;
        Ok(Item::Datum(id, datum))
    }

    fn lost(&self, p: &LostPick) -> Result<Item, LookupError> {
        Ok(Item::Lost(
            unique(self.model.lost_picks.iter().filter(|l| *l == p))?.clone(),
        ))
    }

    fn region(regions: &[ProfileRegion], r: &ProfileRegion) -> Result<Item, LookupError> {
        Ok(Item::Region(
            unique(regions.iter().filter(|now| now.key == r.key))?.clone(),
        ))
    }

    /// Look up the original item and check it still matches the key.
    ///
    /// # Errors
    /// The kind or context changed, or the item cannot be recovered exactly.
    pub fn resolve(&self, key: &GeometryKey, expected: Kind) -> Result<Item, LookupError> {
        self.check(key, expected)?;
        let item = match &key.item {
            Item::Subshape { reference, .. } => {
                self.subshape(exact_subshape(&self.model, reference)?)?
            }
            Item::Body(id, _) => self.body(id)?,
            Item::Lost(p) => self.lost(p)?,
            Item::Region(r) => {
                let id = r.key.sketch;
                Self::region(&profile(id, self.walked_sketch(id)?)?.regions, r)?
            }
            Item::Datum(id, _) => self.datum(*id)?,
        };
        if item != key.item {
            return Err(Stale);
        }
        Ok(item)
    }

    /// Make the local reference a step or joint stores for a newly picked
    /// subshape. An occurrence still needs its placement applied by the caller.
    ///
    /// # Errors
    /// The selection is stale, is outside a solid, or would resolve to a
    /// different shape when used by the feature.
    pub fn placed_subshape(
        &self,
        key: &GeometryKey,
        kind: SubshapeKind,
    ) -> Result<TopoRef, LookupError> {
        self.exact(&self.on_body(key, kind)?)
    }

    /// What `key` names in `picked`, an earlier state of the same placement. The placement may have
    /// moved since. Its source has to be the same and hold the same shape in the same place.
    ///
    /// # Errors
    /// As for [`Self::placed_subshape`], or the source changed.
    pub fn moved_subshape(
        &self,
        picked: &Self,
        key: &GeometryKey,
        kind: SubshapeKind,
    ) -> Result<TopoRef, LookupError> {
        let reference = picked.on_body(key, kind)?;
        let placed = picked.exact(&reference)?;
        if !self.context.same_source(&picked.context) || self.exact(&reference)? != placed {
            return Err(Stale);
        }
        Ok(placed)
    }

    fn on_body(&self, key: &GeometryKey, kind: SubshapeKind) -> Result<TopoRef, LookupError> {
        let Item::Subshape {
            reference,
            body: Some(_),
        } = self.resolve(key, Kind::Topology(kind))?
        else {
            return Err(Unavailable);
        };
        Ok(reference)
    }

    fn exact(&self, reference: &TopoRef) -> Result<TopoRef, LookupError> {
        // The feature's own resolver also supports repair. Require it to land
        // on this exact pick before adding the context used by later repairs.
        let shape = self.model.names.resolve_single(reference).ok_or(Stale)?;
        let neighbors = self.model.neighbors();
        if neighbors.reference(shape).as_ref() != Some(reference) {
            return Err(Stale);
        }
        Ok(neighbors.placed(reference.clone(), shape))
    }

    /// Return the selected shape’s fingerprint in the inspected frame.
    ///
    /// # Errors
    /// The key does not resolve to a single face, edge or vertex.
    pub fn geometry(
        &self,
        key: &GeometryKey,
    ) -> Result<modeling_module::topo::name::Fingerprint, LookupError> {
        let Item::Subshape { reference, .. } = self.resolve(key, key.kind())? else {
            return Err(Stale);
        };
        Ok(reference.fingerprint.transformed(&self.placement))
    }

    pub(super) fn local_shape(&self, item: &Item) -> Result<&Shape, LookupError> {
        match item {
            Item::Body(id, _) => {
                Ok(&unique(self.model.bodies.iter().filter(|b| b.id == *id))?.shape)
            }
            Item::Subshape { reference, .. } => exact_subshape(&self.model, reference),
            _ => Err(Stale),
        }
    }
}
