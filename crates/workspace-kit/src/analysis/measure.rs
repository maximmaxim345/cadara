//! The Measure tool: pick one or two faces, edges, snap points or bodies and
//! read their sizes, distance and angle.

mod job;

#[cfg(debug_driver)]
pub use job::computing;

use crate::analysis::{Analysis, AnalysisMessage};

use job::Job;
use model_io::measure::{Answer, BodyProperties, Measurement, Quantity, Question, Target};
use model_mesh::mesh_cache::SharedModel;
use model_mesh::snap::SnapPoint;
use modeling_module::body::BodyId;
use modeling_module::expression::{AngleUnit, Units};
use modeling_module::number::Unit;
use modeling_module::occurrence::moved_between;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::cut_thread::CutThread;
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName, NOISE};
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, SelectedPick, SnapPick,
};
use nalgebra::{Isometry3, Vector3};
use occara::shape::Shape;
use std::collections::BTreeSet;

/// One pick of the Measure tool, in the order they were made.
#[derive(Debug, Clone, PartialEq)]
enum Pick {
    /// Boxed like `Point`, both are large.
    Entity(Box<SelectedPick>),
    Point(Box<SnapPick>),
    /// An instance selected as a whole part, or a part or assembly inside a placed one, as the
    /// instances from the shown assembly down to it.
    Part(Vec<uuid::Uuid>),
    /// A body of the part picked as a whole.
    Body(Box<BodyId>),
    /// A datum plane, by its step.
    Datum(uuid::Uuid),
}

/// What the Measure panel names a picked part by.
pub enum MeasuredPart<'a> {
    /// The instances from the shown assembly down to it.
    Placed(&'a [uuid::Uuid]),
    Body(&'a BodyId),
}

/// The density in kg/m³ of each solid of a measured body, or the sentence why its mass is not
/// known, empty for nothing to say.
pub type Densities = Result<Vec<f64>, String>;

/// The properties of the body measured alone.
#[derive(Debug, Clone)]
struct BodyJob {
    /// The body in its own frame, whose properties a pick of the same shape reuses.
    source: Shape,
    placement: Isometry3<f64>,
    job: Job,
}

impl BodyJob {
    /// The job for `source` placed by `placement`, reusing the properties of `last` when it measured the same shape.
    fn new(source: Shape, placement: Isometry3<f64>, last: Option<&Self>) -> Self {
        let job = match last {
            Some(last) if last.source.is_same(&source) => last.job.clone(),
            _ => Job::ask(Question::Body(source.clone())),
        };
        Self {
            source,
            placement,
            job,
        }
    }

    /// The properties in the body's own frame, `None` while they compute and a `None` in it when the kernel failed.
    fn properties(&self) -> Option<&Option<BodyProperties>> {
        match self.job.answer()? {
            Answer::Body(properties) => Some(properties),
            Answer::Targets(_) => None,
        }
    }

    /// The properties where the body is placed, `None` while they compute or when the kernel failed.
    fn placed(&self) -> Option<BodyProperties> {
        Some(self.properties()?.as_ref()?.placed(&self.placement))
    }
}

/// The open Measure panel.
#[derive(Debug, Clone, Default)]
pub struct MeasureTool {
    picks: Vec<Pick>,
    /// The measurement of the picks, `None` without any.
    targets: Option<Job>,
    /// The model `targets` was measured on, so edits and undo measure again.
    measured: Option<SharedModel>,
    body: Option<BodyJob>,
    /// The densities of the body measured alone.
    densities: Option<Densities>,
    /// From where the picks show back to where their parts stand in the assembly.
    back: Vector3<f64>,
    /// The two picks lie on parts an exploded view shows apart from each other, so nothing
    /// between them is measured.
    apart: bool,
}

impl MeasureTool {
    /// What the picks measure, `None` while it computes and without a pick.
    fn measurement(&self) -> Option<&Measurement> {
        match self.targets.as_ref()?.answer()? {
            Answer::Targets(measurement) => Some(measurement),
            Answer::Body(_) => None,
        }
    }

    /// Whether the measurement of the picks still computes.
    fn measures(&self) -> bool {
        self.targets
            .as_ref()
            .is_some_and(|job| job.answer().is_none())
    }

    /// The properties of the body measured alone, its center weighed by the densities of its solids.
    fn properties(&self) -> Option<BodyProperties> {
        let mut properties = self.body.as_ref()?.placed()?;
        let mass = self.densities.as_ref().and_then(|d| d.as_ref().ok());
        let mass = mass.filter(|densities| densities.len() > 1);
        if let Some((_, center)) = mass.and_then(|densities| properties.mass(densities)) {
            properties.solid = properties.solid.map(|(volume, _)| (volume, center));
        }
        Some(properties)
    }

    /// The measured quantities as far as they are computed.
    fn quantities(&self) -> Vec<Quantity> {
        let mut quantities = self
            .measurement()
            .map_or_default(|measurement| measurement.quantities.clone());
        quantities.extend(self.properties().map_or_default(|p| p.quantities()));
        for quantity in &mut quantities {
            if let Quantity::Position(at) | Quantity::CenterOfMass(at) = quantity {
                *at = (Vector3::from(*at) + self.back).into();
            }
        }
        quantities
    }

    /// The mass of the closed body measured alone as the panel shows it, or why it is not known.
    fn mass(&self) -> Option<Result<String, &str>> {
        let properties = self.properties().filter(|p| p.solid.is_some())?;
        match self.densities.as_ref()? {
            Ok(densities) => properties
                .mass(densities)
                .map(|(grams, _)| Ok(crate::materials::mass_text(grams))),
            Err(why) => (!why.is_empty()).then_some(Err(why)),
        }
    }

    /// Puts the picks where the parts they lie on went from the model last measured to `model`,
    /// and returns the old and new pick of each that moved.
    fn follow(&mut self, model: &BuiltModel) -> Vec<(Pick, Pick)> {
        let Some(before) = &self.measured else {
            return Vec::new();
        };
        let mut moved = Vec::new();
        for pick in &mut self.picks {
            if let Some(new) = pick.moved(&before.0, model).filter(|new| new != pick) {
                moved.push((std::mem::replace(pick, new.clone()), new));
            }
        }
        moved
    }
}

/// Where `built` shows the placed part `part`.
fn placement(built: &BuiltModel, part: uuid::Uuid) -> Option<Isometry3<f64>> {
    let mut placed = built.occurrences.iter();
    Some(placed.find(|o| o.id == part)?.placement)
}

/// The placed part `pick` lies on.
fn part_of(pick: &SelectedPick) -> Option<uuid::Uuid> {
    (pick.name.tag == NameTag::Inserted).then_some(pick.name.step)
}

/// `pick` on `model` once its part moved by `by`, `None` when nothing lies there.
fn moved_entity(
    pick: &SelectedPick,
    by: &Isometry3<f64>,
    model: &BuiltModel,
) -> Option<SelectedPick> {
    let expected = pick.fingerprint.transformed(by);
    let live = model.names.resolve(&pick.name).iter();
    let fingerprint = live
        .map(|live| live.fingerprint)
        .min_by(|a, b| a.distance(&expected).total_cmp(&b.distance(&expected)))
        .filter(|found| found.distance(&expected) < NOISE)?;
    Some(SelectedPick {
        fingerprint,
        ..pick.clone()
    })
}

impl Pick {
    /// The placed part the pick lies on or is.
    fn part(&self) -> Option<uuid::Uuid> {
        match self {
            Self::Entity(entity) => part_of(entity),
            Self::Point(snap) => part_of(&snap.pick),
            Self::Part(path) => path.first().copied(),
            Self::Body(_) | Self::Datum(_) => None,
        }
    }

    /// The pick in `after` when its part shows elsewhere there than in `before`.
    fn moved(&self, before: &BuiltModel, after: &BuiltModel) -> Option<Self> {
        let name = match self {
            Self::Entity(entity) => &entity.name,
            Self::Point(snap) => &snap.pick.name,
            Self::Part(_) | Self::Body(_) | Self::Datum(_) => return None,
        };
        let by = moved_between(name, before, after)?;
        match self {
            Self::Entity(entity) => Some(Self::Entity(Box::new(moved_entity(entity, &by, after)?))),
            Self::Point(snap) => {
                let at = by * nalgebra::Point3::from(snap.point.at.as_dvec3().to_array());
                let on = snap.on.as_ref();
                Some(Self::Point(Box::new(SnapPick {
                    pick: moved_entity(&snap.pick, &by, after)?,
                    point: SnapPoint {
                        at: glam::DVec3::new(at.x, at.y, at.z).as_vec3(),
                        ..snap.point
                    },
                    on: on.and_then(|on| moved_entity(on, &by, after)),
                })))
            }
            Self::Part(_) | Self::Body(_) | Self::Datum(_) => None,
        }
    }
}

impl Analysis {
    /// Whether the Measure panel is open.
    #[must_use]
    pub const fn measuring(&self) -> bool {
        self.measure.is_some()
    }

    /// Opens the Measure panel, or closes it when it is open.
    pub(crate) fn toggle_measure(&mut self, viewport: &viewport::Viewport) {
        if self.close_measure(viewport) {
            return;
        }
        self.hide_section_panel(viewport);
        self.close_interference(viewport);
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Measure;
            });
        self.measure = Some(MeasureTool::default());
    }

    /// Closes the Measure panel and drops its picks, `false` when it was not open.
    pub fn close_measure(&mut self, viewport: &viewport::Viewport) -> bool {
        if self.measure.take().is_none() {
            return false;
        }
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Normal;
                s.clear_measure_picks();
            });
        true
    }

    /// Esc drops the picks, then closes the panel, `false` when it was not open.
    pub fn escape_measure(&mut self, viewport: &viewport::Viewport) -> bool {
        let Some(tool) = &self.measure else {
            return false;
        };
        if tool.picks.is_empty() {
            self.close_measure(viewport);
        } else {
            viewport
                .state
                .with_plugin_state_mut(ModelingViewportState::clear_measure_picks);
        }
        true
    }

    /// Keeps the picks on parts that moved since they were last measured, in the view too.
    fn follow_moved_parts(&mut self, viewport: &viewport::Viewport) {
        let Some(tool) = &mut self.measure else {
            return;
        };
        let state = viewport.state.plugin_state::<ModelingViewportState>();
        let Some(model) = state.and_then(|s| s.view.model.clone()) else {
            return;
        };
        if tool.measured.as_ref() == Some(&model) {
            return;
        }
        let moved = tool.follow(&model.0);
        if moved.is_empty() {
            return;
        }
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                for (old, new) in moved {
                    match (old, new) {
                        (Pick::Entity(old), Pick::Entity(new)) => {
                            if s.view.selected.shift_remove(&*old) {
                                s.view.selected.insert(*new);
                            }
                        }
                        (Pick::Point(old), Pick::Point(new)) => {
                            let mut snaps = s.view.picked_snaps.iter_mut();
                            if let Some(snap) = snaps.find(|snap| **snap == *old) {
                                *snap = *new;
                            }
                        }
                        _ => {}
                    }
                }
            });
    }

    /// Follows the viewport picks, keeping the two newest, and measures them when they change.
    ///
    /// `stands` tells where a placed part stands when an exploded view shows it elsewhere.
    #[expect(
        clippy::too_many_lines,
        reason = "keeps the two newest picks of every kind Measure takes in one place"
    )]
    pub fn sync_measure(
        &mut self,
        viewport: &viewport::Viewport,
        stands: impl Fn(uuid::Uuid) -> Option<Isometry3<f64>>,
    ) {
        self.follow_moved_parts(viewport);
        let Some(tool) = &self.measure else {
            return;
        };
        let Some(state) = viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        // Another tool took over the viewport picks.
        if state.inbox.pick_mode != PickMode::Measure {
            self.measure = None;
            return;
        }
        let current: Vec<Pick> = state
            .view
            .selected
            .iter()
            .cloned()
            .map(|entity| Pick::Entity(Box::new(entity)))
            .chain(
                state
                    .view
                    .picked_snaps
                    .iter()
                    .cloned()
                    .map(|snap| Pick::Point(Box::new(snap))),
            )
            .chain(state.view.selected_datums.iter().copied().map(Pick::Datum))
            .chain(
                state
                    .view
                    .selected_parts
                    .iter()
                    .map(|part| Pick::Part(vec![*part])),
            )
            .chain(state.view.selected_inside.iter().cloned().map(Pick::Part))
            .chain(
                state
                    .view
                    .picked_bodies
                    .iter()
                    .cloned()
                    .map(|body| Pick::Body(Box::new(body))),
            )
            .collect();
        let mut picks: Vec<Pick> = tool
            .picks
            .iter()
            .filter(|p| current.contains(p))
            .cloned()
            .collect();
        picks.extend(current.into_iter().filter(|p| !tool.picks.contains(p)));
        let model = state.view.model.clone();
        let mut dropped: Vec<Pick> = picks.drain(..picks.len().saturating_sub(2)).collect();
        let unchanged = picks == tool.picks && model == tool.measured;
        let mut targets = Vec::new();
        if let (false, Some(model)) = (unchanged, &model) {
            picks.retain(|pick| {
                target(&model.0, pick).map_or_else(
                    || {
                        dropped.push(pick.clone());
                        false
                    },
                    |t| {
                        targets.push(t);
                        true
                    },
                )
            });
        }
        if !dropped.is_empty() {
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    for pick in &dropped {
                        match pick {
                            Pick::Entity(entity) => {
                                s.view.selected.shift_remove(entity.as_ref());
                            }
                            Pick::Point(point) => {
                                s.view.picked_snaps.retain(|p| p != point.as_ref());
                            }
                            Pick::Part(path) => {
                                s.view.selected_parts.retain(|p| path[..] != [*p]);
                                s.view.selected_inside.retain(|p| p != path);
                            }
                            Pick::Body(body) => s.view.picked_bodies.retain(|b| b != body.as_ref()),
                            Pick::Datum(datum) => s.view.selected_datums.retain(|d| d != datum),
                        }
                    }
                });
        }
        if unchanged {
            return;
        }
        let back = |pick: &Pick| {
            let part = pick.part()?;
            let shown = placement(&model.as_ref()?.0, part)?;
            Some(stands(part)?.translation.vector - shown.translation.vector)
        };
        let backs: Vec<Vector3<f64>> = picks
            .iter()
            .map(|pick| back(pick).unwrap_or_default())
            .collect();
        let apart = matches!(backs.as_slice(), [a, b] if (a - b).norm() > NOISE);
        let targets = (!apart && !targets.is_empty()).then(|| Job::ask(Question::Targets(targets)));
        let faces = model
            .as_ref()
            .map_or_default(|model| picked_body_faces(&model.0, &picks));
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.picked_body_faces = faces;
            });
        let body = match (picks.as_slice(), &model) {
            ([pick], Some(model)) => body_source(&model.0, pick)
                .map(|(source, placement)| BodyJob::new(source, placement, tool.body.as_ref())),
            _ => None,
        };
        self.measure = Some(MeasureTool {
            picks,
            targets,
            measured: model,
            body,
            densities: None,
            back: backs.first().copied().unwrap_or_default(),
            apart,
        });
    }

    /// Reads the densities of the body measured alone, which follow a change of its material.
    pub fn sync_densities(&mut self, densities: impl Fn(MeasuredPart<'_>) -> Densities) {
        let Some(tool) = &mut self.measure else {
            return;
        };
        tool.densities = match tool.picks.as_slice() {
            [Pick::Part(path)] => Some(densities(MeasuredPart::Placed(path))),
            [Pick::Body(body)] => Some(densities(MeasuredPart::Body(body))),
            _ => None,
        };
    }
}

/// The names of the faces of the bodies among `picks`.
fn picked_body_faces(built: &BuiltModel, picks: &[Pick]) -> BTreeSet<TopoName> {
    picks
        .iter()
        .filter_map(|pick| match pick {
            Pick::Body(body) => built.body(body),
            _ => None,
        })
        .flat_map(|body| body.shape.faces())
        .filter_map(|face| built.names.name_of(&Shape::from_face(&face)).cloned())
        .collect()
}

/// The shape of a body or part `pick` in its own frame and where `built` places it.
fn body_source(built: &BuiltModel, pick: &Pick) -> Option<(Shape, Isometry3<f64>)> {
    match pick {
        Pick::Body(body) => Some((built.body(body)?.shape.clone(), Isometry3::identity())),
        Pick::Part(path) => {
            let placed = built.placed_at(path).filter(|p| p.shown)?;
            let source = placed.occurrence().shown_source().shape.clone();
            Some((source, placed.placement))
        }
        Pick::Entity(_) | Pick::Point(_) | Pick::Datum(_) => None,
    }
}

impl Analysis {
    /// The open Measure panel's picks and the quantities it lists, for `dump`.
    #[cfg(debug_driver)]
    #[must_use]
    pub fn measure_dump(&self) -> Option<String> {
        let tool = self.measure.as_ref()?;
        // Read first, since the properties can land while the line is put together.
        let computing =
            tool.measures() || (tool.body.as_ref()).is_some_and(|body| body.properties().is_none());
        Some(format!(
            "debug dump measure: picks={} quantities={:?} mass={:?} computing={computing} apart={}",
            tool.picks.len(),
            tool.quantities(),
            tool.mass(),
            tool.apart,
        ))
    }
}

/// The geometry of `pick` in `built`, `None` when the picked face or edge is gone.
fn target(built: &BuiltModel, pick: &Pick) -> Option<Target> {
    let is_pick = |sub: &Shape, pick: &SelectedPick| {
        built.names.beside(&pick.name).live_of(sub) == Some((&pick.name, pick.fingerprint))
    };
    match pick {
        Pick::Point(snap) => {
            // A rigid move has already updated both the point and its source fingerprint.
            let source = &snap.pick;
            built
                .names
                .beside(&source.name)
                .resolve(&source.name)
                .iter()
                .any(|live| live.fingerprint == source.fingerprint)
                .then(|| Target::Point(snap.point.at.as_dvec3().into()))
        }
        Pick::Part(path) => built
            .placed_at(path)
            .filter(|p| p.shown)?
            .in_model()
            .placed_shape()
            .map(Target::Part),
        Pick::Body(body) => Some(Target::Part(built.body(body)?.shape.clone())),
        Pick::Datum(datum) => built
            .datum_frames
            .iter()
            .find(|(id, _)| id == datum)
            .map(|(_, frame)| Target::Plane(frame.clone())),
        Pick::Entity(entity) if entity.kind == SubshapeKind::Face => built
            .shape
            .faces()
            .find(|f| is_pick(&Shape::from_face(f), entity))
            .map(|face| {
                let strip = Shape::from_face(&face);
                let threads = entity
                    .thread
                    .map(|_| CutThread::all(&built.names, &built.shape));
                let mut threads = threads.into_iter().flatten();
                let own = threads.find(|thread| thread.holds(&strip));
                own.filter(|thread| !thread.strips.is_empty())
                    .map_or(Target::Face(face), |thread| Target::Thread(thread.strips))
            }),
        Pick::Entity(entity) => built
            .shape
            .edges()
            .find(|e| is_pick(&Shape::from_edge(e), entity))
            .map(Target::Edge),
    }
}

impl Analysis {
    /// The Measure panel, naming picked parts with `part_name`.
    #[allow(clippy::too_many_lines)]
    pub fn measure_panel(
        &self,
        units: Units,
        part_name: impl Fn(MeasuredPart<'_>) -> String,
    ) -> Option<icara::Dialog<'_, AnalysisMessage>> {
        use iced::widget::{column, text};
        let tool = self.measure.as_ref()?;
        let mut body = column![text(match tool.picks.len() {
            0 => "Pick a face, edge, point or part.",
            1 => "Pick a second one to measure between them.",
            _ => "Pick another to start a new measurement.",
        })
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DIMMED_INK)]
        .spacing(6);
        if !tool.picks.is_empty() {
            let names: Vec<String> = tool
                .picks
                .iter()
                .map(|pick| match pick {
                    Pick::Entity(e) if e.thread.is_some() => "Thread".into(),
                    Pick::Entity(e) if e.kind == SubshapeKind::Face => "Face".into(),
                    Pick::Entity(_) => "Edge".into(),
                    Pick::Point(_) => "Point".into(),
                    Pick::Datum(_) => "Plane".into(),
                    Pick::Part(path) => part_name(MeasuredPart::Placed(path)),
                    Pick::Body(body) => part_name(MeasuredPart::Body(body)),
                })
                .collect();
            body = body.push(result_row("Selection", names.join(", ")));
        }
        if tool.apart {
            body = body
                .push(text("These parts are apart.").size(icara::theme::TEXT_SMALL))
                .push(icara::pill_button(
                    "Put together",
                    Some(AnalysisMessage::PutTogether),
                ));
        }
        let length = |v: f64| crate::ui::numbers::value_text(units, Unit::Millimeter, v);
        let suffix = units.length.suffix();
        let position =
            |[x, y, z]: [f64; 3]| format!("{}, {}, {} {suffix}", length(x), length(y), length(z));
        let per_unit = units.length.millimeters();
        let area = |v: f64| format!("{} {suffix}\u{b2}", significant(v / per_unit.powi(2)));
        let quantities = tool.quantities();
        let distance = quantities.iter().find_map(|q| match q {
            Quantity::Distance(v) => Some(length(*v)),
            _ => None,
        });
        let mass = tool.mass();
        for quantity in quantities {
            let weighs = matches!(quantity, Quantity::Volume(_));
            let (label, value) = match quantity {
                Quantity::Distance(v) => ("Distance", format!("{} {suffix}", length(v))),
                Quantity::Components(_) if distance == Some(length(0.0)) => continue,
                Quantity::Components(along) => ("\u{394}X, \u{394}Y, \u{394}Z", position(along)),
                Quantity::PlaneDistance(v) if distance == Some(length(v)) => continue,
                Quantity::PlaneDistance(v) => ("Plane distance", format!("{} {suffix}", length(v))),
                Quantity::AxisDistance(v) => ("Axis distance", format!("{} {suffix}", length(v))),
                Quantity::Angle(v) => {
                    let space = if units.angle == AngleUnit::Degree {
                        ""
                    } else {
                        " "
                    };
                    let value = crate::ui::numbers::value_text(units, Unit::Degree, v);
                    ("Angle", format!("{value}{space}{}", units.angle.suffix()))
                }
                Quantity::Length(v) => ("Length", format!("{} {suffix}", length(v))),
                Quantity::Area(v) => ("Area", area(v)),
                Quantity::Radius(v) => ("Radius", format!("{} {suffix}", length(v))),
                Quantity::Diameter(v) => ("Diameter", format!("{} {suffix}", length(v))),
                Quantity::Position(at) => ("Position", position(at)),
                Quantity::Volume(v) => (
                    "Volume",
                    format!("{} {suffix}\u{b3}", significant(v / per_unit.powi(3))),
                ),
                Quantity::SurfaceArea(v) => ("Surface area", area(v)),
                Quantity::CenterOfMass(at) => ("Center of mass", position(at)),
            };
            body = body.push(result_row(label, value));
            if let Some(Ok(mass)) = mass.as_ref().filter(|_| weighs) {
                body = body.push(result_row("Mass", mass.clone()));
            }
        }
        let notice = if tool.measures() {
            Some(match tool.picks.len() {
                1 => "Computing its size.",
                _ => "Computing the distance.",
            })
        } else if tool.measurement().is_some_and(|m| m.failed) {
            Some("This distance can't be measured.")
        } else {
            tool.body.as_ref().and_then(|body| match body.properties() {
                None => Some("Computing the volume."),
                Some(None) => Some("This body can't be measured."),
                Some(Some(p)) if p.solid.is_none() => {
                    Some("Not a closed solid, so it has no volume or mass.")
                }
                Some(Some(_)) => None,
            })
        };
        let notice = notice.or_else(|| mass?.err());
        if let Some(notice) = notice {
            body = body.push(
                text(notice)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK),
            );
        }
        Some(
            icara::Dialog::new("Measure", body).footer(icara::lone_footer(icara::pill_button(
                "Close",
                Some(AnalysisMessage::ToggleMeasure),
            ))),
        )
    }

    /// The minimum distance line with its value, or the center of mass of a body measured alone.
    #[must_use]
    pub fn measure_overlay<'a>(
        &'a self,
        viewport: &viewport::Viewport,
        units: Units,
    ) -> Option<iced::Element<'a, AnalysisMessage>> {
        let tool = self.measure.as_ref()?;
        let center = tool.properties().and_then(|p| p.solid);
        if let Some((_, center)) = center {
            return center_mark(viewport, center);
        }
        let measurement = tool.measurement()?;
        let (from, to) = measurement.line?;
        let distance = measurement.quantities.iter().find_map(|q| match q {
            Quantity::Distance(d) => Some(*d),
            _ => None,
        })?;
        if distance < 1e-9 {
            return None;
        }
        let state = viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = viewport.bounds();
        let from = state.view.camera.world_to_screen(from, bounds)?;
        let to = state.view.camera.world_to_screen(to, bounds)?;
        let middle = iced::Point::new(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y));
        let label = format!(
            "{} {}",
            crate::ui::numbers::value_text(units, Unit::Millimeter, distance),
            units.length.suffix()
        );
        let label = iced::widget::container(icara::tip(label)).padding(iced::Padding {
            top: (middle.y + 8.0).max(0.0),
            left: (middle.x + 8.0).max(0.0),
            right: 0.0,
            bottom: 0.0,
        });
        Some(iced::widget::stack![icara::dimension_line(from, to), label].into())
    }
}

/// A dot at the center of mass, named beside it.
fn center_mark<'a>(
    viewport: &viewport::Viewport,
    center: [f64; 3],
) -> Option<iced::Element<'a, AnalysisMessage>> {
    use iced::widget::{container, stack};
    const RADIUS: f32 = 5.0;
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let at = state
        .view
        .camera
        .world_to_screen(center, viewport.bounds())?;
    let dot = container(iced::widget::Space::new())
        .width(2.0 * RADIUS)
        .height(2.0 * RADIUS)
        .style(|_theme| container::Style {
            background: Some(icara::theme::INK.into()),
            border: iced::Border {
                color: icara::theme::PANEL,
                width: 1.5,
                radius: RADIUS.into(),
            },
            ..container::Style::default()
        });
    let place = |element: iced::Element<'a, AnalysisMessage>, offset: f32| {
        container(element).padding(iced::Padding {
            top: (at.y + offset).max(0.0),
            left: (at.x + offset).max(0.0),
            right: 0.0,
            bottom: 0.0,
        })
    };
    Some(
        stack![
            place(dot.into(), -RADIUS),
            place(icara::tip("Center of mass").into(), 8.0),
        ]
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .into(),
    )
}

/// A volume or area with six significant digits, so a small one in large units never reads 0.
fn significant(value: f64) -> String {
    crate::ui::numbers::format_significant(value, 6)
}

fn result_row(label: &str, value: String) -> iced::Element<'_, AnalysisMessage> {
    use iced::widget::{row, text};
    row![
        text(label)
            .size(icara::theme::TEXT_BODY)
            .width(iced::Length::Fixed(120.0)),
        text(value).size(icara::theme::TEXT_BODY),
    ]
    .into()
}
