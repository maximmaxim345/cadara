use super::cut_tools::CutTools;
use super::end_face::{up_to_end, EndFace, UpTo};
use super::naming::{
    cap_edges_along, cap_name, edge_touches_vertex, face_has_edge, insert_told_apart,
    name_prism_caps, name_prism_sides_and_spines, tell_parts_apart,
};
use super::references::{choose_regions, lacks_font, ChosenRegions};
use super::split_face::SplitWords;
use super::{
    body_is_empty, kernel_point, overlaps, point3, scaled_vector, solid_volume, sound_boolean,
    united, Check, CutError, FuseError, LastFuse, WalkState,
};
use crate::built_model::{NextSide, Turned};
use crate::operation::coil::{CoilChange, CoilProfile};
use crate::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection, ADDS_NOTHING,
    CUTS_FLIPPED, REMOVES_NOTHING,
};
use crate::operation::revolve::RevolveChange;
use crate::operation::sketch::{merge_regions, PlaneFrame, ResolvedFrame, SketchRegion};
use crate::operation::sweep::SweepChange;
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::profile::too_busy_for_regions;
use crate::snap::FaceNormal;
use crate::step_error::{
    ExtentError, ListPick, ProfileError, ProfileFeature, StepNote, StepWarning, WalkError,
};
use crate::topo::name::{
    sort_by_fingerprint, sort_parents, untwined_parents, CapSide, NameTag, RegionKey, SubshapeKind,
    TopoName, TopoRef,
};
use crate::topo::registry::{NameRegistry, ShapeMap};
use nalgebra::{Point3, Vector3};
use occara::geom::{Direction, Transformation, Vector};
use occara::shape::{
    AddableToWire, Edge, Face, OperationError, Shape, ShapeHistory, ShapeOperation, Wire,
};
use uuid::Uuid;

/// What an Add says that leaves a hollow without an opening, like a lid drawn on the rim of a box.
const SEALS_HOLLOW: &str =
    "This closes the hollow inside the part for good. For a lid that comes off, pick New body or use the Lid tool.";

/// The tool solids a region feature built, with samples of the tool when its boolean is checked.
pub(super) struct RegionTools {
    pub parts: Vec<(Shape, NameRegistry)>,
    pub samples: Option<Vec<([f64; 3], f64)>>,
}

impl From<Vec<(Shape, NameRegistry)>> for RegionTools {
    fn from(parts: Vec<(Shape, NameRegistry)>) -> Self {
        Self {
            parts,
            samples: None,
        }
    }
}

/// What the dialog offers to turn around an extrude that changes nothing.
#[derive(Debug, Clone, Copy)]
pub(super) enum Turn<'a> {
    /// Flip runs the depth of this extrude the other way and keeps the picked mode.
    Flip(&'a Extrude),
    /// The depth's sign picks the mode, `flips` telling whether Flip runs the depth the other way.
    SignedMode { flips: bool },
    /// Flip runs this To next extrude to the body the other way, if one lies there.
    ToNext(&'a Extrude),
    /// The Side of a Thicken that grows out of the body.
    Inside,
}

impl<'a> Turn<'a> {
    fn of(e: &'a Extrude) -> Option<Self> {
        if e.extent.ends_on_next() {
            return Some(Self::ToNext(e));
        }
        let flips = matches!(e.extent, ExtrudeExtent::Blind { .. });
        match e.picked_mode {
            None => Some(Self::SignedMode { flips }),
            Some(_) => flips.then_some(Self::Flip(e)),
        }
    }
}

/// Concrete distances an extent resolved to.
#[derive(Debug, Clone, Copy)]
pub(super) enum ExtentSpan {
    /// One prism along the normal (negative goes backward).
    OneSided(f64),
    /// One prism from `start` behind to `end` in front of the sketch plane.
    TwoSided { start: f64, end: f64 },
}

impl WalkState<'_> {
    pub(super) fn apply_extrude(&mut self, step: Uuid, e: &Extrude) {
        if !e.faces.is_empty() {
            self.apply_face_extrude(step, e);
            return;
        }
        let mut split: Option<StepWarning> = None;
        let extrude = |state: &mut Self, frame: &ResolvedFrame, selected: &[SketchRegion]| {
            let footprint: Vec<&Face> = selected.iter().map(|region| &region.face).collect();
            let end = state.end_of(&e.extent)?;
            let reach = state.resolve_reach(e, end.as_ref(), frame, selected, &footprint)?;
            let normal = frame.normal_dir();
            if let Some(center) = selected[0].face.centroid() {
                state.preview_depth(step, &e.extent, &center, &normal);
            }
            let parts = match reach {
                Reach::Span(span) => selected
                    .iter()
                    .map(|region| match span {
                        ExtentSpan::OneSided(depth) => {
                            extrude_region(region, step, &scaled_vector(&normal, depth))
                        }
                        ExtentSpan::TwoSided { start, end } => {
                            extrude_region_two_sided(region, step, &normal, start, end)
                        }
                    })
                    .collect::<Result<_, _>>()
                    .map_err(kernel_error)?,
                Reach::Target(target) => {
                    let (built, landing) = up_to_end(&target, end.as_ref(), |target| {
                        up_to_target(selected, target, |region, length| {
                            extrude_region_to(region, step, &normal, length, target)
                        })
                    })?;
                    state.note_next_side(step, e, &[built.turned]);
                    split = end
                        .zip(landing)
                        .and_then(|(end, landing)| state.landing_warning(step, &end, &[landing]));
                    built.parts
                }
            };
            let prisms = parts.into_iter().map(|part| (frame, part)).collect();
            let parts = state.tapered(e, prisms)?;
            state.owned_parts(step, parts).map_err(kernel_error)
        };
        let failures = self.errors.len();
        self.apply_region_feature(
            step,
            ProfileFeature::Extrude,
            e.sketch_id,
            &e.regions,
            (e.mode(), Turn::of(e)),
            extrude,
        );
        if self.errors.len() == failures {
            self.warnings.extend(split);
        }
    }

    /// Extrudes planar body faces along their outward normals, one prism per face.
    #[allow(clippy::too_many_lines)]
    fn apply_face_extrude(&mut self, step: Uuid, e: &Extrude) {
        // A pick saved before faces named alike had names of their own can stand for several of
        // them, and an extrude takes none of those.
        let (alike, picks): (Vec<TopoRef>, Vec<TopoRef>) =
            e.faces.iter().cloned().partition(|pick| {
                // A lost pick found again in several pieces takes them all.
                let several = self.names.resolve_all(pick).len() > 1;
                several && self.names.resolve_nearest(pick).is_none()
            });
        let picked = self.picked_faces(&picks);
        let profiles: Vec<FaceProfile> = picked
            .faces
            .iter()
            .filter_map(|face| self.face_profile(face, FaceNormal::new(e.faces_oriented)))
            .collect();
        if picked.unresolved || !alike.is_empty() || profiles.len() < picked.faces.len() {
            let normal = FaceNormal::new(e.faces_oriented);
            for face in &e.faces {
                let found = self.picked_faces(std::slice::from_ref(face));
                let usable = |f| self.face_profile(f, normal).is_some();
                if found.unresolved || alike.contains(face) || !found.faces.iter().all(usable) {
                    self.lose(step, ListPick::Subshape(Box::new(face.clone())));
                }
            }
            self.fail(step, ProfileError::MissingFace);
        }
        let words = SplitWords {
            taken: "extruded",
            spared: ["is left out", "are left out"],
            act: "extrude",
            pick_again: ProfileError::MissingFace.into(),
        };
        let mut split = self.split_warnings(step, &e.faces, &picked, &words, |faces| {
            ModelingTransaction::Edit {
                step_id: step,
                change: ModelingChange::Extrude(ExtrudeChange::SetFaces(faces)),
            }
        });
        let failures = self.errors.len();
        let mut prisms: Vec<(&ResolvedFrame, (Shape, NameRegistry))> = Vec::new();
        let end = if profiles.is_empty() {
            Ok(None)
        } else {
            self.end_of(&e.extent)
        };
        let end = match end {
            Ok(end) => end,
            Err(error) => {
                self.fail(step, ProfileError::Extent(error));
                return;
            }
        };
        let mut landings = Vec::new();
        let mut turned = Vec::new();
        for profile in &profiles {
            let reach = self.resolve_reach(e, end.as_ref(), &profile.frame, &[], &[&profile.face]);
            let reach = match reach {
                Ok(reach) => reach,
                Err(error) => {
                    self.fail(step, ProfileError::Extent(error));
                    return;
                }
            };
            let normal = profile.frame.normal_dir();
            if let Some(center) = profile.face.centroid() {
                self.preview_depth(step, &e.extent, &center, &normal);
            }
            let built = match reach {
                Reach::Span(span) => extrude_face_profile(profile, step, &normal, span)
                    .map(|part| (vec![part], None))
                    .map_err(kernel_error),
                Reach::Target(target) => up_to_end(&target, end.as_ref(), |target| {
                    let profile = std::slice::from_ref(profile);
                    up_to_target(profile, target, |profile, length| {
                        extrude_face_profile_to(profile, step, length, target)
                    })
                })
                .map(|(built, landing)| {
                    landings.extend(landing);
                    (built.parts, built.turned)
                }),
            };
            let owned = |mut built: Vec<(Shape, NameRegistry)>| {
                if self.own_body_steps.contains(&step) {
                    for (solid, names) in &mut built {
                        name_shared_start(names, step, profile, solid);
                    }
                }
                built
            };
            let built = built.map(|(built, side)| (owned(built), side));
            match built {
                Ok((built, side)) => {
                    prisms.extend(built.into_iter().map(|part| (&profile.frame, part)));
                    turned.push(side);
                }
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        split.extend(end.and_then(|end| self.landing_warning(step, &end, &landings)));
        self.note_next_side(step, e, &turned);
        // The taper names what it tilts by the faces it had, so the copies come after it.
        let parts = self
            .tapered(e, prisms)
            .and_then(|parts| self.owned_parts(step, parts).map_err(kernel_error));
        let mut parts = match parts {
            Ok(parts) => parts,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        tell_parts_apart(&mut parts);
        self.merge_feature_tool(
            step,
            parts,
            e.mode(),
            ProfileFeature::Extrude,
            Turn::of(e),
            None,
        );
        if self.errors.len() == failures {
            self.warnings.extend(split);
        }
    }

    /// The name of the face among `faces` that meets `face` at `edge`.
    pub(super) fn name_beside(
        &self,
        faces: &[Face],
        face: &Shape,
        edge: &Shape,
    ) -> Option<TopoName> {
        faces
            .iter()
            .find(|f| !Shape::from_face(f).is_same(face) && face_has_edge(f, edge))
            .and_then(|f| self.names.name_of(&Shape::from_face(f)))
            .cloned()
    }

    /// The `parts` of `step`, with a copy of each one that shares a face, edge or vertex with the body
    /// when `step` makes a body of its own.
    pub(super) fn owned_parts(
        &self,
        step: Uuid,
        parts: Vec<(Shape, NameRegistry)>,
    ) -> Result<Vec<(Shape, NameRegistry)>, OperationError> {
        if !self.own_body_steps.contains(&step) {
            return Ok(parts);
        }
        let in_body = ShapeMap::of([((), self.body.clone())]);
        parts
            .into_iter()
            .map(|(solid, mut names)| {
                if !in_body.shares_with(&solid) {
                    return Ok((solid, names));
                }
                let copy = solid.copy_op();
                let own = copy.shape()?;
                names.retain_in(&solid);
                names.apply_history(&copy, &own);
                Ok((own, names))
            })
            .collect()
    }

    /// Keeps the side the To next extrude `e` landed on, `turned` saying for each of its profiles
    /// why it runs the other way than its extent. Warns when that moves a step off the side it
    /// was made for: one that stores its side, or one that failed before the other way was tried.
    fn note_next_side(&mut self, step: Uuid, e: &Extrude, turned: &[Option<Turned>]) {
        if !e.extent.ends_on_next() || turned.is_empty() {
            return;
        }
        let stored_backward = e.extent == ExtrudeExtent::UpToNextBackward;
        let whole = turned.iter().all(Option::is_some);
        let Some(why) = turned.iter().flatten().copied().max() else {
            self.next_sides.push(NextSide {
                step,
                backward: stored_backward,
                turned: None,
            });
            return;
        };
        if whole {
            self.next_sides.push(NextSide {
                step,
                backward: !stored_backward,
                turned: Some(why),
            });
        }
        if !stored_backward && why == Turned::NoBody {
            return;
        }
        let runs = if e.mode() == ExtrudeMode::Subtract {
            "cuts on"
        } else {
            "runs to"
        };
        let message = match why {
            _ if !whole => format!(
                "Part of the profile misses the body on the side this was made for, so that part {runs} the other side."
            ),
            Turned::PartMisses => format!(
                "Part of the profile misses the body on the side this was made for, so it now {runs} the other side."
            ),
            Turned::NoBody => format!(
                "The profile meets no body on the side this was made for, so it now {runs} the other side."
            ),
        };
        let mut other = e.clone();
        other.flip();
        self.warnings.push(StepWarning {
            step,
            message,
            accept: whole
                .then_some(ModelingTransaction::Edit {
                    step_id: step,
                    change: ModelingChange::Extrude(ExtrudeChange::SetExtent(other.extent)),
                })
                .into_iter()
                .collect(),
            pick_again: None,
            only_here: false,
        });
    }

    /// Whether the extrude `e` would add material to the body after Flip.
    fn adds_flipped(&self, step: Uuid, e: &Extrude) -> bool {
        let body = self.body.solids();
        self.flipped_parts(step, e).is_some_and(|parts| {
            parts.iter().any(|(part, _)| {
                part.subtract_all_op(&body)
                    .shape()
                    .is_ok_and(|outside| outside.volume() > part.volume() * 1e-6)
            })
        })
    }

    /// Whether the extrude `e` would cut into the body after Flip.
    fn cuts_flipped(&self, step: Uuid, e: &Extrude) -> bool {
        let body = self.body.solids();
        self.flipped_parts(step, e).is_some_and(|parts| {
            parts
                .iter()
                .any(|(part, _)| body.iter().any(|solid| overlaps(solid, part)))
        })
    }

    /// The solids the Distance or To next extrude `e` makes after Flip, `None` when it fails that way.
    fn flipped_parts(&self, step: Uuid, e: &Extrude) -> Option<Vec<(Shape, NameRegistry)>> {
        let mut other = e.clone();
        other.flip();
        let reach = |frame: &ResolvedFrame| self.resolve_reach(&other, None, frame, &[], &[]).ok();
        if e.faces.is_empty() {
            let sketch = self.sketch_outputs.get(&e.sketch_id)?;
            let chosen = choose_regions(
                e.sketch_id,
                &sketch.regions,
                &e.regions,
                &sketch.sketch,
                self.sources,
            )
            .chosen;
            let selected = merge_regions(e.sketch_id, &sketch.sketch, &sketch.frame, chosen);
            let normal = sketch.frame.normal_dir();
            return match reach(&sketch.frame)? {
                Reach::Span(ExtentSpan::OneSided(depth)) => selected
                    .iter()
                    .map(|region| extrude_region(region, step, &scaled_vector(&normal, depth)).ok())
                    .collect(),
                Reach::Span(ExtentSpan::TwoSided { .. }) => None,
                Reach::Target(target) => {
                    let landed = up_to_target(&selected, &target, |region, length| {
                        extrude_region_to(region, step, &normal, length, &target)
                    });
                    Some(landed.ok()?.parts)
                }
            };
        }
        let faces = self.picked_faces(&e.faces).faces;
        let parts = faces.iter().map(|face| {
            let profile = self.face_profile(face, FaceNormal::new(e.faces_oriented))?;
            match reach(&profile.frame)? {
                Reach::Span(span) => {
                    let normal = profile.frame.normal_dir();
                    let part = extrude_face_profile(&profile, step, &normal, span).ok()?;
                    Some(vec![part])
                }
                Reach::Target(target) => {
                    let landed = up_to_target(&[profile], &target, |profile, length| {
                        extrude_face_profile_to(profile, step, length, &target)
                    });
                    Some(landed.ok()?.parts)
                }
            }
        });
        Some(parts.collect::<Option<Vec<_>>>()?.concat())
    }

    /// The planar body face `picked`, framed along its `normal`, with its edges and vertices named
    /// by their neighbor faces.
    fn face_profile(&self, picked: &Face, normal: FaceNormal) -> Option<FaceProfile> {
        let picked = Shape::from_face(picked);
        // The body's own copy carries the orientation the outward normal needs.
        let faces: Vec<Face> = self.body.faces().collect();
        let face = faces
            .iter()
            .find(|f| Shape::from_face(f).is_same(&picked))?
            .clone();
        let normal = normal.of(&face)?;
        let centroid = face.centroid()?;
        let centroid = [centroid.x(), centroid.y(), centroid.z()];
        let frame = ResolvedFrame::on_plane(
            centroid.into(),
            normal,
            &PlaneFrame::new(centroid, [1.0, 0.0, 0.0]),
        );
        let face_sub = Shape::from_face(&face);
        let source = self.names.name_of(&face_sub)?.clone();
        let edges: Vec<(TopoName, Edge)> = face
            .edges()
            .map(|edge| {
                let neighbor = self
                    .name_beside(&faces, &face_sub, &Shape::from_edge(&edge))
                    .unwrap_or_else(|| source.clone());
                (neighbor, edge)
            })
            .collect();
        let edges = sort_by_fingerprint(edges, |(_, edge)| {
            NameRegistry::fingerprint(&Shape::from_edge(edge))
        });
        let edges = with_indices(edges, |(neighbor, _)| {
            vec![source.clone(), neighbor.clone()]
        });
        let vertices: Vec<(Vec<TopoName>, Shape)> = face_sub
            .vertices()
            .map(|vertex| {
                let vertex = Shape::from_vertex(&vertex);
                let mut neighbors: Vec<TopoName> = edges
                    .iter()
                    .filter(|(_, _, (_, e))| edge_touches_vertex(e, &vertex))
                    .map(|(parents, _, _)| parents[1].clone())
                    .collect();
                sort_parents(&mut neighbors);
                neighbors.insert(0, source.clone());
                (neighbors, vertex)
            })
            .collect();
        let vertices =
            sort_by_fingerprint(vertices, |(_, vertex)| NameRegistry::fingerprint(vertex));
        let vertices = with_indices(vertices, |(parents, _)| parents.clone())
            .into_iter()
            .map(|(parents, index, (_, vertex))| (parents, index, vertex))
            .collect();
        Some(FaceProfile {
            source,
            face,
            frame,
            edges: edges
                .into_iter()
                .map(|(parents, index, (_, edge))| (parents, index, edge))
                .collect(),
            vertices,
        })
    }

    /// Fuses per-region solids and applies the add/subtract mode to the
    /// body, remapping names through every boolean. `turn` names what the
    /// dialog offers to turn around an extrude that changes nothing. Given
    /// `samples`, points spread through the tool with their weights in its
    /// volume, the boolean is checked.
    #[allow(clippy::too_many_lines)]
    pub(super) fn merge_feature_tool(
        &mut self,
        step: Uuid,
        parts: Vec<(Shape, NameRegistry)>,
        mode: ExtrudeMode,
        feature: ProfileFeature,
        turn: Option<Turn<'_>>,
        samples: Option<Vec<([f64; 3], f64)>>,
    ) {
        let mut combined: Option<(Shape, NameRegistry)> = None;
        for (solid, names) in parts {
            combined = Some(match combined {
                None => (solid, names),
                Some((acc, mut acc_names)) => {
                    let fuse = |fuzzy: Option<f64>| {
                        let op = fuzzy.map_or_else(
                            || acc.fuse_op(&solid),
                            |fuzzy| acc.fuse_all_fuzzy_op(std::slice::from_ref(&solid), fuzzy),
                        );
                        let fused = op.shape()?;
                        Ok((op, fused))
                    };
                    let inputs = vec![acc.clone(), solid.clone()];
                    let Ok(fused) = sound_boolean(fuse, inputs, &self.volumes) else {
                        self.fail(step, ProfileError::Boolean(feature));
                        return;
                    };
                    acc_names.merge(names);
                    for (history, made) in fused.history() {
                        acc_names.apply_history(history, made);
                    }
                    (fused.body, acc_names)
                }
            });
        }
        let Some((tool, new_names)) = combined else {
            return;
        };
        let solids = tool.solids();
        if solids.iter().any(|solid| self.volume_of(solid) <= 1e-9) {
            self.fail(step, ProfileError::NoVolume(feature));
            return;
        }
        let check = samples.map(|samples| Check {
            volume: self.volume_of(&tool),
            samples,
        });
        let checked_volume = check.as_ref().map(|check| check.volume);
        let warn = |warnings: &mut Vec<StepWarning>, message: String, only_here: bool| {
            warnings.push(StepWarning {
                step,
                message,
                accept: vec![],
                pick_again: None,
                only_here,
            });
        };
        let combined = match mode {
            ExtrudeMode::Add => {
                let before = (!body_is_empty(&self.body)).then(|| {
                    let body = self.body.clone();
                    let added = checked_volume.unwrap_or_else(|| self.volume_of(&tool));
                    let volume = self.volume_of(&body);
                    (body.solids(), volume, added, body.hollows())
                });
                let fused = self.fuse_into_body(step, tool, new_names, check);
                fused.map(|fused| {
                    if self.last_fuse == LastFuse::Unchecked {
                        return;
                    }
                    let Some((solids, volume, added, hollows)) = before else {
                        let parts = fused.solids().len();
                        if parts > 1 {
                            let message = format!(
                                "This makes {parts} separate parts, since its pieces don't touch."
                            );
                            self.notes.push(StepNote::new(step, message));
                        }
                        return;
                    };
                    let after = self.volume_of(&fused);
                    let adds = |before: f64, after: f64| after - before > added * 1e-6;
                    // Bodies that overlap each other count what they share twice in their summed volume.
                    let adds = adds(volume, after) || {
                        let after = fused.solids();
                        let changed = |solids: &[Shape], other: &[Shape]| {
                            solids
                                .iter()
                                .filter(|solid| !other.iter().any(|kept| kept.is_same(solid)))
                                .cloned()
                                .collect::<Vec<_>>()
                        };
                        let (before, after) = (changed(&solids, &after), changed(&after, &solids));
                        let united_volume =
                            |solids: &[Shape]| solid_volume(&self.volumes, &united(solids)?);
                        before.len() > 1
                            && united_volume(&before)
                                .zip(united_volume(&after))
                                .is_some_and(|(before, after)| adds(before, after))
                    };
                    if !adds {
                        let hint = match turn {
                            Some(Turn::Flip(_)) => " Press Flip to extrude the other way.",
                            Some(Turn::ToNext(e)) if self.adds_flipped(step, e) => {
                                " Press Flip to extrude the other way."
                            }
                            Some(Turn::ToNext(e)) if e.picked_mode.is_some() => "",
                            Some(Turn::SignedMode { .. } | Turn::ToNext(_)) => {
                                " Pick Subtract to cut it."
                            }
                            Some(Turn::Inside) | None => "",
                        };
                        warn(&mut self.warnings, format!("{ADDS_NOTHING}{hint}"), true);
                    } else if fused.solids().len() > solids.len()
                        && self.last_fuse != LastFuse::SteppedAside
                    {
                        let message = "Doesn't touch the body, so this becomes a separate part.";
                        self.notes.push(StepNote::new(step, message));
                    } else if fused.hollows() > hollows {
                        self.notes.push(StepNote::new(step, SEALS_HOLLOW));
                    }
                })
            }
            ExtrudeMode::Subtract if body_is_empty(&self.body) => {
                self.fail(step, ProfileError::NoBody(feature));
                return;
            }
            ExtrudeMode::Subtract => {
                let removes_nothing = |state: &Self| {
                    match turn {
                        Some(Turn::Flip(e)) if state.cuts_flipped(step, e) => {
                            CUTS_FLIPPED.to_owned()
                        }
                        // Flip would make it an add.
                        Some(Turn::SignedMode { flips: true }) => {
                            format!("{REMOVES_NOTHING} Pick Add to add it.")
                        }
                        Some(Turn::Inside) => {
                            format!("{REMOVES_NOTHING} Pick Inside to cut into the body.")
                        }
                        _ => REMOVES_NOTHING.into(),
                    }
                };
                // A checked cut tells from the volume it removed, since the overlap test is a boolean that can fail on its own.
                let before = check.is_some().then(|| self.volume_of(&self.body.clone()));
                if before.is_none()
                    && !self
                        .body
                        .solids()
                        .iter()
                        .any(|solid| overlaps(solid, &tool))
                {
                    let message = removes_nothing(self);
                    warn(&mut self.warnings, message, false);
                }
                let tools = CutTools {
                    step,
                    shapes: vec![tool],
                    along: vec![self.extrudes_along(step)],
                    names: new_names.clone(),
                };
                match self.subtract_from_body(step, &tools.shapes, new_names, check) {
                    Err(CutError::RemovesAll) => {
                        self.fail(step, ProfileError::RemovesBody);
                        return;
                    }
                    Ok(()) => {
                        self.cut_tools.push(tools);
                        if let (Some(body), Some(tool_volume)) = (before, checked_volume) {
                            if body - self.volume_of(&self.body.clone()) <= tool_volume * 1e-6 {
                                let message = removes_nothing(self);
                                warn(&mut self.warnings, message, false);
                            }
                        }
                        Ok(())
                    }
                    Err(CutError::Kernel) => Err(FuseError::Kernel),
                }
            }
            ExtrudeMode::NewBody => self.add_bodies(step, tool, new_names),
        };
        match combined {
            Ok(()) => {}
            Err(FuseError::Kernel) => self.fail(step, ProfileError::Boolean(feature)),
            Err(FuseError::LineContact) => self.fail(step, ProfileError::LineContact),
        }
    }

    /// The end face of `extent`, when it ends on one.
    fn end_of(&self, extent: &ExtrudeExtent) -> Result<Option<EndFace>, ExtentError> {
        match extent {
            ExtrudeExtent::UpToFace(pick) => self.end_face(pick).map(Some),
            _ => Ok(None),
        }
    }

    /// How far the extent of `e` with the end face `end` reaches along the normal, or for To next, a curved To face and
    /// an end plane tilted against the profiles in `footprint` the shape the extrude ends on.
    fn resolve_reach(
        &self,
        e: &Extrude,
        end: Option<&EndFace>,
        frame: &ResolvedFrame,
        regions: &[SketchRegion],
        footprint: &[&Face],
    ) -> Result<Reach, ExtentError> {
        let extent = &e.extent;
        match extent {
            ExtrudeExtent::UpToNext | ExtrudeExtent::UpToNextBackward => {
                if body_is_empty(&self.body) {
                    return Err(ExtentError::NoBodyToReach);
                }
                Ok(Reach::Target(Target {
                    shape: self.body.clone(),
                    reach: self.body_reach(frame).ok_or(ExtentError::Unmeasured)?,
                    misses: ExtentError::MissesBody,
                    unmet: ExtentError::NoHit,
                    through_wall: e.mode() == ExtrudeMode::Subtract,
                    backward: *extent == ExtrudeExtent::UpToNextBackward,
                    turns_from_part: true,
                }))
            }
            ExtrudeExtent::UpToFace(_) => {
                let face = end.ok_or(ExtentError::MissingEndFace)?;
                if let Some(plane) = face.plane() {
                    if !e.ends_on_plane {
                        return depth_to_plane(frame, plane, EndPlane::FACE).map(Reach::Span);
                    }
                    return plane_reach(frame, plane, footprint, EndPlane::FACE);
                }
                Ok(Reach::Target(Target {
                    shape: face.shape(),
                    reach: self.body_reach(frame).ok_or(ExtentError::Unmeasured)?,
                    misses: ExtentError::MissesEndFace,
                    unmet: ExtentError::MissesEndFace,
                    through_wall: false,
                    backward: false,
                    turns_from_part: false,
                }))
            }
            ExtrudeExtent::UpToDatum(id) => {
                let datum = self
                    .datum_frames
                    .get(id)
                    .ok_or(ExtentError::MissingEndDatum)?;
                plane_reach(
                    frame,
                    (datum.origin, datum.normal),
                    footprint,
                    EndPlane::DATUM,
                )
            }
            ExtrudeExtent::ThroughAll
                if e.mode() == ExtrudeMode::Subtract && !body_is_empty(&self.body) =>
            {
                let reach = self.body_reach(frame).ok_or(ExtentError::Unmeasured)?;
                Ok(Reach::Span(ExtentSpan::TwoSided {
                    start: reach,
                    end: reach,
                }))
            }
            _ => Ok(Reach::Span(self.resolve_extent(extent, frame, regions)?)),
        }
    }

    /// The distances along the normal an extent reaches.
    pub(super) fn resolve_extent(
        &self,
        extent: &ExtrudeExtent,
        frame: &ResolvedFrame,
        regions: &[SketchRegion],
    ) -> Result<ExtentSpan, ExtentError> {
        match extent {
            ExtrudeExtent::Blind { depth } => {
                if depth.abs() <= 1e-12 {
                    return Err(ExtentError::Zero);
                }
                Ok(ExtentSpan::OneSided(*depth))
            }
            ExtrudeExtent::Symmetric { depth } => {
                if depth.abs() <= 1e-12 {
                    return Err(ExtentError::Zero);
                }
                Ok(ExtentSpan::TwoSided {
                    start: depth / 2.0,
                    end: depth / 2.0,
                })
            }
            ExtrudeExtent::TwoSides { start, end } => {
                if (start + end).abs() <= 1e-12 {
                    return Err(ExtentError::Zero);
                }
                Ok(ExtentSpan::TwoSided {
                    start: *start,
                    end: *end,
                })
            }
            ExtrudeExtent::ThroughAll => {
                if body_is_empty(&self.body) {
                    return Err(ExtentError::NoBodyToPass);
                }
                let reach = self.kept_reach(frame).ok_or(ExtentError::Unmeasured)?;
                Ok(ExtentSpan::TwoSided {
                    start: reach,
                    end: reach,
                })
            }
            ExtrudeExtent::UpToFace(reference) => {
                let face = self.end_face(reference)?;
                let plane = face.plane().ok_or(ExtentError::MissingEndFace)?;
                depth_to_plane(frame, plane, EndPlane::FACE)
            }
            ExtrudeExtent::UpToDatum(id) => {
                let datum = self
                    .datum_frames
                    .get(id)
                    .ok_or(ExtentError::MissingEndDatum)?;
                depth_to_plane(frame, (datum.origin, datum.normal), EndPlane::DATUM)
            }
            ExtrudeExtent::UpToNext | ExtrudeExtent::UpToNextBackward => {
                if body_is_empty(&self.body) {
                    return Err(ExtentError::NoBodyToReach);
                }
                // Farthest first-hit over the selected regions, so every
                // region reaches its next face.
                let depth = regions
                    .iter()
                    .filter_map(|region| self.first_hit_along_normal(frame, region))
                    .fold(f64::NAN, f64::max);
                if !depth.is_finite() || depth.abs() <= 1e-12 {
                    return Err(ExtentError::NoHit);
                }
                Ok(ExtentSpan::OneSided(depth))
            }
        }
    }

    /// Distance from a region's centroid to the first body triangle along
    /// the sketch normal (backward hits count negative).
    fn first_hit_along_normal(&self, frame: &ResolvedFrame, region: &SketchRegion) -> Option<f64> {
        let origin = point3(&region.face.centroid()?);
        let mesh = self.body.mesh().ok()?;
        let vertices = mesh.vertices();
        let indices = mesh.indices();
        let mut best: Option<f64> = None;
        for triangle in indices.as_chunks::<3>().0 {
            let corner = |i: usize| point3(&vertices[triangle[i]]);
            for direction in [1.0, -1.0] {
                let dir = frame.normal * direction;
                if let Some(t) = ray_triangle_f64(origin, dir, corner(0), corner(1), corner(2)) {
                    let signed = t * direction;
                    if best.is_none_or(|b: f64| t < b.abs()) {
                        best = Some(signed);
                    }
                }
            }
        }
        best
    }

    /// A distance guaranteed to span the whole body from the sketch plane, `None` when the
    /// body can't be meshed. On a very large round body it depends on which faces were meshed
    /// before, so only a tool that ends outside the body may take it. A tool that a pattern copies
    /// takes [`Self::kept_reach`], since a copy may end in the body and then cuts as far as the tool is long.
    pub(super) fn body_reach(&self, frame: &ResolvedFrame) -> Option<f64> {
        if self.patterned {
            return self.kept_reach(frame);
        }
        let coarse = self.body.triangulate_bounded(crate::VIEW_DEFLECTION).ok()?;
        self.coarse_reach.set(self.coarse_reach.get() || coarse);
        reach_of(&self.body, frame)
    }

    /// [`Self::body_reach`] from the triangles the kernel makes without a bound, for a tool
    /// whose length shows in the result. Where the body holds others it measures a copy. The body
    /// gets triangles either way, since the kernel cuts a body with and without them apart in places.
    fn kept_reach(&self, frame: &ResolvedFrame) -> Option<f64> {
        if self.body.triangulate_bounded(crate::VIEW_DEFLECTION).ok()? {
            return reach_of(&self.body.deep_copy().ok()?, frame);
        }
        reach_of(&self.body, frame)
    }

    /// Builds tool solids from the regions `selection` picks in a sketch and combines them with the body.
    pub(super) fn apply_region_feature<T: Into<RegionTools>, E: Into<WalkError>>(
        &mut self,
        step: Uuid,
        feature: ProfileFeature,
        sketch_id: Uuid,
        selection: &RegionSelection,
        (mode, turn): (ExtrudeMode, Option<Turn<'_>>),
        tools: impl FnOnce(&mut Self, &ResolvedFrame, &[SketchRegion]) -> Result<T, E>,
    ) {
        let Some(sketch) = self.sketch_outputs.get(&sketch_id) else {
            // Without a pick no sketch was read, and a part made of an imported file has none.
            if matches!(selection, RegionSelection::Regions(picked) if picked.is_empty()) {
                self.fail(step, ProfileError::NothingPicked(feature));
            } else {
                self.fail_without(step, sketch_id, ProfileError::MissingSketch(feature));
            }
            return;
        };
        if lacks_font(selection, &sketch.regions, &sketch.sketch, self.sources) {
            self.fail_without(step, sketch_id, ProfileError::MissingRegion(feature));
            return;
        }
        let ChosenRegions {
            chosen,
            missing,
            text_gone,
            lost,
            found_again,
        } = choose_regions(
            sketch_id,
            &sketch.regions,
            selection,
            &sketch.sketch,
            self.sources,
        );
        let picked: Vec<(RegionKey, RegionKey)> = chosen
            .iter()
            .map(|(region, stored)| (region.key.clone(), stored.clone()))
            .collect();
        // Adjacent picks union into one profile: no interior seams to
        // split faces and hinder later fillets/chamfers.
        let selected = merge_regions(sketch_id, &sketch.sketch, &sketch.frame, chosen);
        self.bodies.sweep(step, &selected, &picked, &sketch.regions);
        if let Some(now) = found_again {
            let regions = RegionSelection::Regions(now);
            let change = match feature {
                ProfileFeature::Extrude => {
                    Some(ModelingChange::Extrude(ExtrudeChange::SetRegions(regions)))
                }
                ProfileFeature::Revolve => {
                    Some(ModelingChange::Revolve(RevolveChange::SetRegions(regions)))
                }
                ProfileFeature::Sweep => {
                    Some(ModelingChange::Sweep(SweepChange::SetRegions(regions)))
                }
                ProfileFeature::Coil => Some(ModelingChange::Coil(CoilChange::SetProfile(Some(
                    CoilProfile { sketch_id, regions },
                )))),
                ProfileFeature::Loft
                | ProfileFeature::Thicken
                | ProfileFeature::ContourFlange
                | ProfileFeature::Gear => None,
            };
            let hidden = too_busy_for_regions(&sketch.sketch);
            let message = if hidden {
                "A picked region changed, so the shape may be wrong. Its regions can't be shown or picked while its sketch has this many crossing curves."
            } else {
                "A picked region changed, so the shape may be wrong. Check it, or pick the regions again."
            };
            self.warnings.push(StepWarning {
                step,
                message: message.into(),
                accept: change
                    .map(|change| ModelingTransaction::Edit {
                        step_id: step,
                        change,
                    })
                    .into_iter()
                    .collect(),
                pick_again: (!hidden).then(|| ProfileError::MissingRegion(feature).into()),
                only_here: false,
            });
        }
        let frame = sketch.frame.clone();
        let built = (!selected.is_empty()).then(|| tools(self, &frame, &selected));
        for region in lost {
            self.lose(step, ListPick::Region(Box::new(region)));
        }
        if text_gone {
            self.fail(step, ProfileError::MissingText(feature));
        } else if missing {
            self.fail(step, ProfileError::MissingRegion(feature));
        }
        match built {
            Some(Ok(tools)) => {
                let RegionTools { parts, samples } = tools.into();
                self.merge_feature_tool(step, parts, mode, feature, turn, samples);
            }
            Some(Err(e)) => self.fail(step, e),
            None if matches!(selection, RegionSelection::All) => {
                self.fail(step, ProfileError::NoRegions(feature));
            }
            None => {}
        }
    }
}

/// Extrudes one region and names its caps, side faces, cap edges, and spine edges.
fn extrude_region(
    region: &SketchRegion,
    step: Uuid,
    vector: &Vector,
) -> Result<(Shape, NameRegistry), OperationError> {
    let op = region.face.extrude_op(vector);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    name_prism_caps(&mut names, &op, step, region);
    name_prism_sides_and_spines(&mut names, &op, step, region);
    Ok((solid, names))
}

/// The shape a To next or curved To face extrude ends on.
pub(super) struct Target {
    shape: Shape,
    /// A length that carries a prism from the profile past the whole body.
    reach: f64,
    /// The error of a profile that misses part of `shape`.
    misses: ExtentError,
    /// The error of profiles that meet `shape` on neither side.
    unmet: ExtentError,
    /// Whether a profile starting outside `shape` runs through the first stretch of `shape` it
    /// meets and ends where it leaves `shape` again.
    through_wall: bool,
    /// Whether the profiles look for `shape` against the normal first.
    backward: bool,
    /// Whether profiles that miss part of `shape` on the first side land on the other one when
    /// they lie whole on it.
    turns_from_part: bool,
}

impl Target {
    /// How the prism `op` of an extrude meets this target.
    fn cut(
        &self,
        op: &ShapeOperation,
        names: NameRegistry,
        end: &TopoName,
    ) -> Result<Meeting, ProfileError> {
        let wall = self.through_wall.then_some(&self.shape);
        cut_at(op, names, &self.shape, wall, end).map_err(kernel_error)
    }
}

impl Target {
    /// This target with `shape` to end on.
    pub(super) const fn with_shape(&self, shape: Shape) -> Self {
        Self { shape, ..*self }
    }
}

/// What an extent resolved to.
pub(super) enum Reach {
    Span(ExtentSpan),
    Target(Target),
}

/// How a prism from a profile toward one side meets the shape it ends on.
#[allow(clippy::large_enum_variant)]
pub(super) enum Meeting {
    /// The pieces from the profile up to the target, named.
    Lands((Shape, NameRegistry)),
    /// Part of the profile passes the target.
    Partly,
    /// The target is not on this side.
    Not,
}

/// Each profile's piece up to `target`, along the normal when any profile meets `target`
/// there and else the other way, or the other way first for a `backward` target.
fn up_to_target<P>(
    profiles: &[P],
    target: &Target,
    build: impl Fn(&P, f64) -> Result<Meeting, ProfileError>,
) -> Result<UpTo, ProfileError> {
    let toward = |length: f64| -> Result<Vec<Meeting>, ProfileError> {
        profiles
            .iter()
            .map(|profile| build(profile, length))
            .collect()
    };
    let unmet = |meetings: &[Meeting]| meetings.iter().all(|m| matches!(m, Meeting::Not));
    let first = if target.backward {
        -target.reach
    } else {
        target.reach
    };
    let whole = |meetings: &[Meeting]| meetings.iter().all(|m| matches!(m, Meeting::Lands(_)));
    let mut meetings = toward(first)?;
    let mut turned = None;
    if unmet(&meetings) {
        meetings = toward(-first)?;
        if unmet(&meetings) {
            return Err(ProfileError::Extent(target.unmet));
        }
        turned = Some(Turned::NoBody);
    } else if target.turns_from_part && !whole(&meetings) {
        if let Some(other) = toward(-first).ok().filter(|other| whole(other)) {
            meetings = other;
            turned = Some(Turned::PartMisses);
        }
    }
    let parts = meetings
        .into_iter()
        .map(|meeting| match meeting {
            Meeting::Lands(part) => Ok(part),
            Meeting::Partly | Meeting::Not => Err(ProfileError::Extent(target.misses)),
        })
        .collect::<Result<_, _>>()?;
    Ok(UpTo {
        parts,
        backwards: turned.is_some() != target.backward,
        turned,
    })
}

fn kernel_error(_: OperationError) -> ProfileError {
    ProfileError::Kernel(ProfileFeature::Extrude)
}

/// Extrudes one region by `length` along `normal` up to where it meets `target`, named like a prism.
fn extrude_region_to(
    region: &SketchRegion,
    step: Uuid,
    normal: &Direction,
    length: f64,
    target: &Target,
) -> Result<Meeting, ProfileError> {
    let op = region.face.extrude_op(&scaled_vector(normal, length));
    let mut names = NameRegistry::default();
    name_prism_caps(&mut names, &op, step, region);
    name_prism_sides_and_spines(&mut names, &op, step, region);
    target.cut(&op, names, &cap_name(step, region, CapSide::End))
}

/// Extrudes one body face by `length` along its normal up to where it meets `target`, named like a prism.
fn extrude_face_profile_to(
    profile: &FaceProfile,
    step: Uuid,
    length: f64,
    target: &Target,
) -> Result<Meeting, ProfileError> {
    let normal = profile.frame.normal_dir();
    let op = profile.face.extrude_op(&scaled_vector(&normal, length));
    let mut names = NameRegistry::default();
    name_face_sides_and_spines(&mut names, &op, step, profile);
    let end = TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::FaceExtrudeCap { side: CapSide::End },
        parents: vec![profile.source.clone()],
    };
    target.cut(&op, names, &end)
}

/// How the prism `op` meets `target`, landing with its pieces from the start cap up to it. When
/// none of them reaches into `wall`, they go on through the next stretch to where the prism
/// meets `target` again. The faces they end on take the name `end`, and their edges on a side
/// face the cap edge name of that side.
pub(super) fn cut_at(
    op: &ShapeOperation,
    mut names: NameRegistry,
    target: &Shape,
    wall: Option<&Shape>,
    end: &TopoName,
) -> Result<Meeting, OperationError> {
    let prism = op.shape()?;
    let (Some(start), Some(far)) = (op.first_shape(), op.last_shape()) else {
        return Err(OperationError::Invalid);
    };
    let split = prism.split_op(std::slice::from_ref(target));
    let pieces = split.shape()?;
    let images = |history: &dyn ShapeHistory, subs: Vec<Shape>| -> Vec<Shape> {
        subs.into_iter()
            .flat_map(|sub| {
                let modified = history.modified(&sub);
                if modified.is_empty() {
                    vec![sub]
                } else {
                    modified
                }
            })
            .collect()
    };
    let holds = |solid: &Shape, faces: &[Shape]| {
        solid.faces().any(|face| {
            let face = Shape::from_face(&face);
            faces.iter().any(|f| f.is_same(&face))
        })
    };
    let mut starts = images(&split, vec![start]);
    let fars = images(&split, vec![far]);
    let mut near: Vec<Shape> = pieces
        .solids()
        .into_iter()
        .filter(|solid| holds(solid, &starts))
        .collect();
    if near.iter().any(|solid| holds(solid, &fars)) {
        return Ok(if pieces.solids().len() > 1 {
            Meeting::Partly
        } else {
            Meeting::Not
        });
    }
    if let Some(wall) = wall {
        let entries: Vec<Shape> = near
            .iter()
            .flat_map(|solid| solid.faces().map(|face| Shape::from_face(&face)))
            .collect();
        let next: Vec<Shape> = pieces
            .solids()
            .into_iter()
            .filter(|solid| !near.iter().any(|n| n.is_same(solid)) && holds(solid, &entries))
            .collect();
        let inside = |solid: &Shape| wall.solids().iter().any(|body| overlaps(body, solid));
        let bounded = !next.is_empty() && !next.iter().any(|solid| holds(solid, &fars));
        if bounded && !near.iter().any(inside) {
            near.extend(next);
        }
    }
    names.apply_history(&split, &pieces);
    let tool = match near.as_slice() {
        [] => return Err(OperationError::Invalid),
        [solid] => solid.clone(),
        [first, rest @ ..] => {
            let fuse = first.fuse_all_op(rest);
            let fused = fuse.shape()?;
            names.apply_history(&fuse, &fused);
            starts = images(&fuse, starts);
            fused
        }
    };
    names.retain_in(&tool);
    let ends: Vec<Face> = tool
        .faces()
        .filter(|face| {
            let face = Shape::from_face(face);
            names.name_of(&face).is_none() && !starts.iter().any(|s| s.is_same(&face))
        })
        .collect();
    let mut claims: Vec<(TopoName, (), Shape)> = ends
        .iter()
        .map(|face| (end.clone(), (), Shape::from_face(face)))
        .collect();
    let faces: Vec<Face> = tool.faces().collect();
    for face in &ends {
        for edge in face.edges() {
            let edge = Shape::from_edge(&edge);
            if names.name_of(&edge).is_some() || claims.iter().any(|(_, (), e)| e.is_same(&edge)) {
                continue;
            }
            let name = faces
                .iter()
                .filter(|side| face_has_edge(side, &edge))
                .find_map(|side| end_edge_name(names.name_of(&Shape::from_face(side))?));
            if let Some(name) = name {
                claims.push((name, (), edge));
            }
        }
    }
    insert_told_apart(&mut names, &claims);
    Ok(Meeting::Lands((tool, names)))
}

/// The name of an end edge on the side face named `side`: its cap edge name at the end.
fn end_edge_name(side: &TopoName) -> Option<TopoName> {
    let tag = match &side.tag {
        NameTag::Twin { index } => return Some(end_edge_name(side.parents.first()?)?.twin(*index)),
        NameTag::ExtrudeSide { boundary } => NameTag::ExtrudeCapEdge {
            boundary: *boundary,
            side: CapSide::End,
        },
        NameTag::FaceExtrudeSide { index } => NameTag::FaceExtrudeCapEdge {
            side: CapSide::End,
            index: *index,
        },
        _ => return None,
    };
    Some(TopoName {
        step: side.step,
        kind: SubshapeKind::Edge,
        tag,
        parents: side.parents.clone(),
    })
}

/// A planar body face as an extrude profile, its edges and vertices keyed
/// by their name parents plus an index among equal parents.
struct FaceProfile {
    source: TopoName,
    face: Face,
    /// Frame on the face with the normal pointing out of the body.
    frame: ResolvedFrame,
    edges: Vec<(Vec<TopoName>, u32, Edge)>,
    vertices: Vec<(Vec<TopoName>, u32, Shape)>,
}

impl FaceProfile {
    /// This profile moved `distance` against `normal`, its edges and vertices mapped through the move.
    fn moved_back(&self, normal: &Direction, distance: f64) -> Result<Self, OperationError> {
        let op = Shape::from_face(&self.face).transform_op(&Transformation::translation(
            &scaled_vector(normal, -distance),
        ));
        let image = |sub: &Shape| {
            op.modified(sub)
                .into_iter()
                .next()
                .ok_or(OperationError::Invalid)
        };
        let edges = self
            .edges
            .iter()
            .map(|(parents, index, edge)| {
                let moved = image(&Shape::from_edge(edge))?
                    .as_edge()
                    .ok_or(OperationError::Invalid)?;
                Ok((parents.clone(), *index, moved))
            })
            .collect::<Result<_, OperationError>>()?;
        let vertices = self
            .vertices
            .iter()
            .map(|(parents, index, vertex)| Ok((parents.clone(), *index, image(vertex)?)))
            .collect::<Result<_, OperationError>>()?;
        Ok(Self {
            source: self.source.clone(),
            face: op.shape()?.as_face().ok_or(OperationError::Invalid)?,
            frame: self.frame.offset(-distance),
            edges,
            vertices,
        })
    }
}

/// Pairs each item with its parents and its index among items whose parents untwine alike, keeping order.
fn with_indices<T>(
    items: Vec<T>,
    parents: impl Fn(&T) -> Vec<TopoName>,
) -> Vec<(Vec<TopoName>, u32, T)> {
    let mut out: Vec<(Vec<TopoName>, u32, T)> = Vec::new();
    let mut untwined: Vec<Vec<TopoName>> = Vec::new();
    for item in items {
        let key = parents(&item);
        let counted = untwined_parents(&key);
        let index = u32::try_from(untwined.iter().filter(|k| **k == counted).count())
            .expect("a face has fewer than u32::MAX subshapes");
        untwined.push(counted);
        out.push((key, index, item));
    }
    out
}

/// Extrudes one body face and names its caps, side faces, cap edges, and spine edges.
fn extrude_face_profile(
    profile: &FaceProfile,
    step: Uuid,
    normal: &Direction,
    span: ExtentSpan,
) -> Result<(Shape, NameRegistry), OperationError> {
    let (start, end) = match span {
        ExtentSpan::OneSided(depth) => (0.0, depth),
        ExtentSpan::TwoSided { start, end } => (start, end),
    };
    let moved;
    let profile = if start.abs() <= 1e-12 {
        profile
    } else {
        moved = profile.moved_back(normal, start)?;
        &moved
    };
    let op = profile.face.extrude_op(&scaled_vector(normal, start + end));
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    for (cap, side, depth) in [
        (op.first_shape(), CapSide::Start, start),
        (op.last_shape(), CapSide::End, end),
    ] {
        if let Some(cap) = cap.filter(|_| depth.abs() > 1e-12) {
            name_face_cap(&mut names, &op, step, profile, &cap, side);
        }
    }
    name_face_sides_and_spines(&mut names, &op, step, profile);
    Ok((solid, names))
}

/// Names the start cap of `solid` where it is still the face `profile` was picked on.
fn name_shared_start(names: &mut NameRegistry, step: Uuid, profile: &FaceProfile, solid: &Shape) {
    let face = Shape::from_face(&profile.face);
    if !solid.faces().any(|f| Shape::from_face(&f).is_same(&face)) {
        return;
    }
    let name = |kind, tag, parents| TopoName {
        step,
        kind,
        tag,
        parents,
    };
    let side = CapSide::Start;
    names.insert(
        name(
            SubshapeKind::Face,
            NameTag::FaceExtrudeCap { side },
            vec![profile.source.clone()],
        ),
        face,
    );
    for (parents, index, edge) in &profile.edges {
        let tag = NameTag::FaceExtrudeCapEdge {
            side,
            index: *index,
        };
        names.insert(
            name(SubshapeKind::Edge, tag, parents.clone()),
            Shape::from_edge(edge),
        );
    }
}

fn name_face_cap(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    profile: &FaceProfile,
    cap: &Shape,
    side: CapSide,
) {
    if cap.as_face().is_none() {
        return;
    }
    names.insert(
        TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::FaceExtrudeCap { side },
            parents: vec![profile.source.clone()],
        },
        cap.clone(),
    );
    for (parents, index, edge) in &profile.edges {
        for cap_edge in cap_edges_along(op, cap, edge) {
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: NameTag::FaceExtrudeCapEdge {
                        side,
                        index: *index,
                    },
                    parents: parents.clone(),
                },
                cap_edge,
            );
        }
    }
}

fn name_face_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    profile: &FaceProfile,
) {
    for (parents, index, edge) in &profile.edges {
        for face in op.generated(&Shape::from_edge(edge)) {
            if face.as_face().is_some() {
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Face,
                        tag: NameTag::FaceExtrudeSide { index: *index },
                        parents: parents.clone(),
                    },
                    face,
                );
            }
        }
    }
    for (parents, index, vertex) in &profile.vertices {
        for spine in op.generated(vertex) {
            if spine.as_edge().is_some() {
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Edge,
                        tag: NameTag::FaceExtrudeSpineEdge { index: *index },
                        parents: parents.clone(),
                    },
                    spine,
                );
            }
        }
    }
}

/// One prism from `start` behind to `end` in front of the sketch plane, its
/// region moved back to where the prism starts.
fn extrude_region_two_sided(
    region: &SketchRegion,
    step: Uuid,
    normal: &Direction,
    start: f64,
    end: f64,
) -> Result<(Shape, NameRegistry), OperationError> {
    let extent = scaled_vector(normal, start + end);
    if start.abs() <= 1e-12 {
        return extrude_region(region, step, &extent);
    }
    let moved = region.transformed(&Transformation::translation(&scaled_vector(normal, -start)))?;
    extrude_region(&moved, step, &extent)
}

/// Möller-Trumbore in f64, `None` on miss or grazing hits.
fn ray_triangle_f64(
    origin: Point3<f64>,
    dir: Vector3<f64>,
    v0: Point3<f64>,
    v1: Point3<f64>,
    v2: Point3<f64>,
) -> Option<f64> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pvec = dir.cross(&e2);
    let det = e1.dot(&pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let svec = origin - v0;
    let u = svec.dot(&pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = svec.cross(&e1);
    let v = dir.dot(&qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(&qvec) * inv_det;
    (t > 1e-9).then_some(t)
}

/// The farthest along the sketch normal, in mm, a profile runs to reach an end plane.
const PLANE_REACH: f64 = 1e6;

/// How far apart along the sketch normal a plane may lie from the points of a profile and
/// still count as parallel to it, in mm.
const PARALLEL_SPREAD: f64 = 1e-7;

/// The errors of an extent ending on the plane of a flat face or of a datum.
#[derive(Clone, Copy)]
struct EndPlane {
    on_sketch_plane: ExtentError,
    never_meets: ExtentError,
    crosses: ExtentError,
    too_far: ExtentError,
}

impl EndPlane {
    const FACE: Self = Self {
        on_sketch_plane: ExtentError::EndFaceOnSketchPlane,
        never_meets: ExtentError::NeverMeetsEndFace,
        crosses: ExtentError::EndFaceCrossesProfile,
        too_far: ExtentError::EndFaceTooFar,
    };
    const DATUM: Self = Self {
        on_sketch_plane: ExtentError::EndPlaneOnSketchPlane,
        never_meets: ExtentError::NeverMeetsEndPlane,
        crosses: ExtentError::EndPlaneCrossesProfile,
        too_far: ExtentError::EndPlaneTooFar,
    };
}

/// How far along the normal of `frame`, from its origin, the plane through `end.0` with normal
/// `end.1` lies.
fn depth_to_plane(
    frame: &ResolvedFrame,
    (on, normal): (Point3<f64>, Vector3<f64>),
    errors: EndPlane,
) -> Result<ExtentSpan, ExtentError> {
    let denom = frame.normal.dot(&normal);
    if denom.abs() < 1e-9 {
        return Err(errors.never_meets);
    }
    let depth = (on - frame.origin).dot(&normal) / denom;
    if depth.abs() <= 1e-12 {
        return Err(errors.on_sketch_plane);
    }
    Ok(ExtentSpan::OneSided(depth))
}

/// Where profiles covering `footprint` end on the plane `end`: one depth when the plane lies
/// as far from every point of them, else the plane itself, so each point of a profile reaches it.
fn plane_reach(
    frame: &ResolvedFrame,
    end: (Point3<f64>, Vector3<f64>),
    footprint: &[&Face],
    errors: EndPlane,
) -> Result<Reach, ExtentError> {
    let (on, normal) = end;
    let along = frame.normal.dot(&normal);
    if along.abs() < 1e-12 {
        return Err(errors.never_meets);
    }
    let corners: Vec<Point3<f64>> = footprint
        .iter()
        .filter_map(|face| Shape::from_face(face).bounding_box())
        .flat_map(|(low, high)| {
            (0..8).map(move |i| {
                let pick = |axis: usize| {
                    if i >> axis & 1 == 0 {
                        low[axis]
                    } else {
                        high[axis]
                    }
                };
                let corner = Point3::new(pick(0), pick(1), pick(2));
                corner - frame.normal * (corner - frame.origin).dot(&frame.normal)
            })
        })
        .collect();
    if corners.is_empty() {
        return depth_to_plane(frame, end, errors).map(Reach::Span);
    }
    let depths = corners
        .iter()
        .map(|corner| (on - corner).dot(&normal) / along);
    let (nearest, farthest) = depths.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), d| {
        (low.min(d), high.max(d))
    });
    let farthest_away = nearest.abs().max(farthest.abs());
    let parallel = farthest - nearest <= PARALLEL_SPREAD;
    if !parallel && straddles(footprint, end) {
        return Err(errors.crosses);
    }
    if !farthest_away.is_finite() || farthest_away > PLANE_REACH {
        return Err(errors.too_far);
    }
    if parallel {
        let depth = f64::midpoint(nearest, farthest);
        if depth.abs() <= PARALLEL_SPREAD {
            return Err(errors.on_sketch_plane);
        }
        return Ok(Reach::Span(ExtentSpan::OneSided(depth)));
    }
    let reach = farthest_away.mul_add(2.0, 1.0);
    let shape = plane_square(end, &corners, reach).ok_or(ExtentError::Unmeasured)?;
    Ok(Reach::Target(Target {
        shape,
        reach,
        misses: errors.crosses,
        unmet: errors.never_meets,
        through_wall: false,
        backward: false,
        turns_from_part: false,
    }))
}

/// Whether two vertices of `footprint` lie on opposite sides of the plane `end`.
fn straddles(footprint: &[&Face], (on, normal): (Point3<f64>, Vector3<f64>)) -> bool {
    let (below, above) = footprint
        .iter()
        .flat_map(|face| Shape::from_face(face).vertices())
        .map(|vertex| (point3(&vertex.point()) - on).dot(&normal))
        .fold((false, false), |(below, above), side| {
            (
                below || side < -PARALLEL_SPREAD,
                above || side > PARALLEL_SPREAD,
            )
        });
    below && above
}

/// A square face on the plane `end` covering every prism of length `reach` from `corners`.
pub(super) fn plane_square(
    (on, normal): (Point3<f64>, Vector3<f64>),
    corners: &[Point3<f64>],
    reach: f64,
) -> Option<Shape> {
    let normal = normal.try_normalize(1e-12)?;
    let middle = corners
        .iter()
        .fold(Vector3::zeros(), |sum, corner| sum + corner.coords)
        / f64::from(u32::try_from(corners.len()).ok()?);
    let center = Point3::from(middle) - normal * (Point3::from(middle) - on).dot(&normal);
    let half = corners
        .iter()
        .map(|corner| (corner - center).norm())
        .fold(0.0, f64::max)
        + reach;
    let least = (0..3).min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))?;
    let u = normal.cross(&Vector3::ith(least, 1.0)).normalize();
    let v = normal.cross(&u);
    let point = |a: f64, b: f64| kernel_point(&(center + u * (a * half) + v * (b * half)));
    let points = [
        point(1.0, -1.0),
        point(1.0, 1.0),
        point(-1.0, 1.0),
        point(-1.0, -1.0),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&points[i], &points[(i + 1) % 4]).ok())
        .collect::<Option<_>>()?;
    let wire: Vec<&dyn AddableToWire> = edges
        .iter()
        .map(|edge| edge as &dyn AddableToWire)
        .collect();
    let face = Face::from_wires(&Wire::new(&wire).ok()?, &[]).ok()?;
    Some(Shape::from_face(&face))
}

/// Twice how far the triangles of `body` reach from the sketch plane, `None` when it can't be meshed.
fn reach_of(body: &Shape, frame: &ResolvedFrame) -> Option<f64> {
    let mut reach: f64 = 1.0;
    for v in body.mesh().ok()?.vertices() {
        let along = (point3(&v) - frame.origin).dot(&frame.normal);
        reach = reach.max(along.abs() * 2.0);
    }
    Some(reach)
}
