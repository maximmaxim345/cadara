use super::contour_flange::rounded_up;
use super::edge_feature::resolve_edges;
use super::prism::prism;
use super::{compound_of, kernel_point, overlaps, Check, WalkState, FLUSH};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::flange::{Flange, FlangePosition, Relief};
use crate::step_error::{EdgeRefusal, FlangeError, MeetRefusal, PickedEdge, StepNote, StepWarning};
use crate::topo::name::{BendSide, CapSide, NameTag, ReliefWall, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Direction, Vector};
use occara::shape::{Edge, PointState, Shape};
use rim::{End, Rim};
use std::f64::consts::SQRT_2;
use uuid::Uuid;

mod rim;

/// How thick the sheet of `body` is at its rim along `edge`, `None` where no flange can be bent.
pub fn sheet_thickness(body: &Shape, edge: &Edge) -> Option<f64> {
    Rim::of(body, edge).ok().map(|rim| rim.thickness)
}

/// Shortest straight stretch kept of an edge, a leg or the sheet, in mm.
const LEAST: f64 = 1e-3;
/// How far the cuts pass the sheet, in mm, so what the kernel rounds off its faces isn't left there. Little
/// enough to stay out of what lies beside it.
const SPARE: f64 = 1e-2;
/// Material this close to the faces of the sheet still counts as the sheet, in mm.
const LEVEL: f64 = 2e-5;
pub(super) const SIDES: [CapSide; 2] = [CapSide::Start, CapSide::End];

impl WalkState<'_> {
    pub(super) fn apply_flange(&mut self, step: Uuid, flange: &Flange) {
        let (edges, picks, unresolved) = resolve_edges(&self.names, &flange.edges);
        if unresolved {
            self.report_lost_edges(
                step,
                &flange.edges,
                &picks,
                None,
                FlangeError::MissingEdge.into(),
            );
        }
        // An empty pick list is a flange still being set up, not an error.
        if edges.is_empty() {
            return;
        }
        let mut picked: Vec<(usize, Edge)> = Vec::new();
        for (edge, pick) in edges.into_iter().zip(picks) {
            let is_new = |(_, other): &(usize, Edge)| {
                !Shape::from_edge(other).is_same(&Shape::from_edge(&edge))
            };
            if let Some(pick) = pick.filter(|_| picked.iter().all(is_new)) {
                picked.push((pick, edge));
            }
        }
        // A step that fails after its cuts leaves the body as it was.
        let before = (
            self.body.clone(),
            self.names.clone(),
            self.preview.clone(),
            self.preview_model.clone(),
        );
        if let Err(error) = self.bend_flanges(step, flange, &picked) {
            // The handles stay, so a value that fails can be dragged back.
            let handle = self.preview.handle.take();
            let number_handles = std::mem::take(&mut self.preview.number_handles);
            (self.body, self.names, self.preview, self.preview_model) = before;
            self.preview.handle = handle;
            self.preview.number_handles = number_handles;
            self.fail(step, error);
        }
    }

    fn bend_flanges(
        &mut self,
        step: Uuid,
        flange: &Flange,
        picked: &[(usize, Edge)],
    ) -> Result<(), FlangeError> {
        let solids = self.body.solids();
        let numbers = flange.numbers();
        let mut bends = Vec::new();
        for (pick, edge) in picked {
            let refused = |why| FlangeError::Edge {
                edge: PickedEdge(Some(*pick)),
                why,
            };
            let bounds = |solid: &Shape| {
                let edge = Shape::from_edge(edge);
                solid.edges().any(|e| Shape::from_edge(&e).is_same(&edge))
            };
            let sheet = solids.iter().position(bounds);
            let sheet = sheet.ok_or_else(|| refused(EdgeRefusal::NoRim))?;
            let rim = Rim::of(&solids[sheet], edge).map_err(refused)?;
            let parent = flange.edges[*pick].name.clone();
            let parent = numbered(step, parent, numbers[*pick]);
            bends.push(Bend::new(step, flange, (*pick, parent), (sheet, rim)));
        }
        if let Some(first) = bends.first() {
            self.preview_flange(step, first);
        }
        meet_at_corners(&mut bends)?;
        ask_for_corners(&mut bends);
        keep_apart(&bends, true)?;
        for bend in &bends {
            bend.check()?;
        }
        keep_apart(&bends, false)?;

        let mut warnings = Vec::new();
        for (index, sheet) in solids.iter().enumerate() {
            let own: Vec<&Bend> = bends.iter().filter(|bend| bend.sheet == index).collect();
            if own.is_empty() {
                continue;
            }
            for message in self.bend_sheet(step, sheet, &own)? {
                if !warnings.contains(&message) {
                    warnings.push(message);
                }
            }
        }
        for message in warnings {
            self.warnings.push(StepWarning {
                step,
                message: message.into(),
                accept: vec![],
                pick_again: None,
                only_here: false,
            });
        }
        if flange.relief == Relief::None && flange.is_set_in() {
            self.notes.push(StepNote::new(
                step,
                "Without a relief the sheet tears where the flange ends beside it.",
            ));
        }
        Ok(())
    }

    /// Cuts and joins the flanges `bends` of one `sheet`, a solid of the body, and leaves every other solid
    /// alone. Returns what to warn about.
    fn bend_sheet(
        &mut self,
        step: Uuid,
        sheet: &Shape,
        bends: &[&Bend],
    ) -> Result<Vec<&'static str>, FlangeError> {
        let mut tools = Vec::new();
        let mut names = NameRegistry::default();
        for bend in bends {
            let (tool, own) = bend.solid().ok_or(FlangeError::Kernel)?;
            names.merge(own);
            tools.push(tool);
        }
        for (i, tool) in tools.iter().enumerate() {
            for (j, other) in tools.iter().enumerate().skip(i + 1) {
                if meets(tool, other) {
                    return Err(bends[i].against(bends[j], MeetRefusal::Crossing));
                }
            }
        }
        let cut = self.cut_for_flanges(step, sheet, bends)?;

        let mut warnings = Vec::new();
        if bends.iter().any(|bend| bend.fills_a_hole(sheet)) {
            warnings.push(
                "The sheet has a hole or a cut where the flange bends, which the bend closes. Pick Beyond edge, or move the hole.",
            );
        }
        let tool = compound_of(&tools);
        let volume = tool.volume();
        let samples = bends.iter().flat_map(|bend| bend.samples()).collect();
        let check = Check { volume, samples };
        let body = self.body.clone();
        let before = self.volume_of(&body);
        let own = |solid: &Shape| solid.is_same(&cut);
        let fused = self
            .fuse_into_solids(step, tool, names, Some(check), own)
            .map_err(|_| FlangeError::Kernel)?;
        if fused.solids().len() > body.solids().len() {
            return Err(FlangeError::Kernel);
        }
        let shared = before + volume - self.volume_of(&fused);
        if shared > 1e-6 * volume || bends.iter().any(|bend| bend.leg_meets(&cut)) {
            warnings.push(
                "The flange runs into the part and joins it there. Make it shorter, or set it in.",
            );
        }
        Ok(warnings)
    }

    /// Cuts the reliefs and the strips flush bends take out of the `sheet`, returning what is left of it.
    fn cut_for_flanges(
        &mut self,
        step: Uuid,
        sheet: &Shape,
        bends: &[&Bend],
    ) -> Result<Shape, FlangeError> {
        let mut cuts = Vec::new();
        let mut names = NameRegistry::default();
        for bend in bends {
            bend.check_thickness(sheet)?;
            for outline in bend.cuts() {
                let (cut, own) = outline.solid().ok_or(FlangeError::Kernel)?;
                names.merge(own);
                cuts.push(cut);
            }
        }
        if cuts.is_empty() {
            return Ok(sheet.clone());
        }
        let before = self.body.solids();
        let own = |solid: &Shape| solid.is_same(sheet);
        self.subtract_from_solids(step, &cuts, names, None, own)
            .map_err(|_| cut_apart(sheet, bends))?;
        let mut left = self.body.solids();
        if left.iter().any(own) {
            return Ok(sheet.clone());
        }
        left.retain(|solid| before.iter().all(|other| !other.is_same(solid)));
        let left = compound_of(&left);
        for bend in bends {
            if !bend.has_sheet_left(&left) {
                return Err(bend.refused(EdgeRefusal::FlushTooDeep(rounded_up(bend.setback))));
            }
        }
        match left.solids().as_slice() {
            [left] => Ok(left.clone()),
            _ => Err(cut_apart(sheet, bends)),
        }
    }

    /// Records the length and angle handles of the previewed flange, at the middle of its first one.
    fn preview_flange(&mut self, step: Uuid, bend: &Bend) {
        if self.preview_step != Some(step) {
            return;
        }
        let middle = f64::midpoint(bend.range[0], bend.range[1]);
        let tip = bend.on_leg(middle, bend.leg.max(0.0), 0.5);
        let direction = bend.leg_direction();
        let origin = tip - direction * bend.flange.length;
        self.preview.handle = Some(HandleAnchor::Arrow {
            origin: origin.into(),
            direction: direction.into(),
        });
        let center = bend.rim.at(middle, -bend.setback, bend.flange.bend_radius);
        let from = bend
            .rim
            .at(middle, bend.leg.max(0.0) / 2.0 - bend.setback, 0.0);
        self.preview.number_handles = vec![(
            Number::BendAngle,
            HandleAnchor::Arc {
                origin: center.into(),
                axis: (-bend.rim.along).into(),
                from: from.into(),
                both_ways: false,
                range: Flange::ANGLES,
            },
        )];
    }
}

/// The parent of the names of a flange: the picked edge's `name`, as piece `number` of it when picks share it.
pub(super) fn numbered(step: Uuid, name: TopoName, number: u32) -> TopoName {
    if number == 0 {
        return name;
    }
    TopoName {
        step,
        kind: SubshapeKind::Edge,
        tag: NameTag::SplitPiece { index: number },
        parents: vec![name],
    }
}

/// Whether two solids touch or overlap.
fn meets(a: &Shape, b: &Shape) -> bool {
    a.distance(b).is_none_or(|apart| apart.value <= FLUSH)
}

/// One flange along one edge.
struct Bend<'a> {
    step: Uuid,
    flange: &'a Flange,
    /// The place of its edge among the picked ones.
    pick: usize,
    /// What its faces are named after.
    parent: TopoName,
    /// The place of its sheet among the solids of the body.
    sheet: usize,
    rim: Rim,
    ends: [End; 2],
    /// Where along the edge it starts and ends. A flange another one meets there starts and ends on their corner's sharp bend lines.
    range: [f64; 2],
    /// Whether another flange of the step meets it at its start and end.
    met: [bool; 2],
    /// How far behind the edge it bends.
    setback: f64,
    /// Length of its flat part.
    leg: f64,
    /// The insets that keep it off the flanges beside it at its start and end, 0 without any.
    asked: [f64; 2],
}

/// Where the edges of two flanges of one sheet, or their lines past a corner that is cut off or rounded,
/// meet.
struct Corner {
    /// The end of each that lies there.
    ends: [usize; 2],
    /// How far each edge ends before it.
    past: [f64; 2],
    /// The cosine of its angle.
    cos: f64,
}

impl Corner {
    /// Whether both edges run up to it.
    fn is_sharp(&self) -> bool {
        self.past.iter().all(|past| *past < LEAST)
    }
}

/// A piece of the sheet, from and to along the edge and then out of the sheet.
type Rect = [[f64; 2]; 2];

/// What is cut out of the sheet, seen on it.
struct Outline<'a> {
    bend: &'a Bend<'a>,
    /// Along the edge and out of the sheet, each with the side that starts there. The last side closes it.
    corners: Vec<([f64; 2], Side)>,
}

/// A side of an [`Outline`].
#[derive(Clone, Copy, Default)]
struct Side {
    /// The wall it makes, `None` where nothing is left of it.
    wall: Option<(CapSide, ReliefWall)>,
    /// A point halfway along it when it is an arc.
    through: Option<[f64; 2]>,
}

impl<'a> Bend<'a> {
    fn new(
        step: Uuid,
        flange: &'a Flange,
        (pick, parent): (usize, TopoName),
        (sheet, rim): (usize, Rim),
    ) -> Self {
        let reach = flange.bend_reach(rim.thickness);
        let setback = match flange.position {
            FlangePosition::Beyond => 0.0,
            FlangePosition::Flush => reach,
        };
        let [start, end] = flange.inset;
        Self {
            step,
            flange,
            pick,
            parent,
            sheet,
            ends: [0, 1].map(|end| rim.end(end, setback)),
            range: [start, rim.length - end],
            met: [false; 2],
            setback,
            leg: flange.length - reach,
            asked: [0.0; 2],
            rim,
        }
    }

    const fn refused(&self, why: EdgeRefusal) -> FlangeError {
        FlangeError::Edge {
            edge: PickedEdge(Some(self.pick)),
            why,
        }
    }

    fn against(&self, other: &Self, why: MeetRefusal) -> FlangeError {
        let (edge, other) = (self.pick.min(other.pick), self.pick.max(other.pick));
        FlangeError::Meet {
            edge: PickedEdge(Some(edge)),
            other: PickedEdge(Some(other)),
            why,
        }
    }

    /// Width and depth of its reliefs, 0 without any.
    const fn relief_size(&self) -> [f64; 2] {
        match self.flange.relief {
            Relief::None => [0.0; 2],
            Relief::Square | Relief::Round => [self.flange.relief_width, self.flange.relief_depth],
        }
    }

    /// Width and depth of the relief at an end, 0 where it has none. At a square end nothing of the sheet
    /// is left to cut past the edge, and what lies there isn't its own.
    fn relief(&self, end: usize) -> [f64; 2] {
        let inset = self.flange.inset[end];
        let [width, depth] = self.relief_size();
        if inset <= 0.0 {
            [0.0; 2]
        } else if self.ends[end] == End::Square {
            [width.min(inset), depth]
        } else {
            [width, depth]
        }
    }

    /// The side of the square cut out of the sheet where another flange meets this one.
    const fn corner_relief(&self) -> f64 {
        self.rim.thickness
    }

    /// Where the bend itself starts and ends along the edge.
    fn bent(&self) -> [f64; 2] {
        let [mut from, mut to] = self.range;
        // A wide gap ends the leg before the relief does.
        if self.met[0] {
            from = (from + self.corner_relief()).max(self.leg_end(0, 0.0));
        }
        if self.met[1] {
            to = (to - self.corner_relief()).min(self.leg_end(1, 0.0));
        }
        [from, to]
    }

    /// Whether something of the edge is left for the bend.
    fn has_room(&self) -> bool {
        let [from, to] = self.bent();
        to - from >= LEAST
    }

    /// Where the flat part starts or ends along the edge, `up` along it from the bend. Legs that meet
    /// end on the bisector of their corner, half the gap from it each.
    fn leg_end(&self, end: usize, up: f64) -> f64 {
        let (sin, cos) = self.flange.angle.sin_cos();
        let past = if self.met[end] {
            up.mul_add(cos, self.flange.bend_radius * sin) - self.flange.gap / SQRT_2
        } else {
            0.0
        };
        if end == 0 {
            self.range[0] - past
        } else {
            self.range[1] + past
        }
    }

    /// The point on the bend `turned` radians around it, `deep` in the sheet from its inside.
    fn on_bend(&self, along: f64, turned: f64, deep: f64) -> Point3<f64> {
        let radius = self.flange.bend_radius + deep;
        let (sin, cos) = turned.sin_cos();
        self.rim.at(
            along,
            radius.mul_add(sin, -self.setback),
            radius.mul_add(-cos, self.flange.bend_radius),
        )
    }

    /// The direction of the flat part away from the bend.
    fn leg_direction(&self) -> Vector3<f64> {
        let (sin, cos) = self.flange.angle.sin_cos();
        self.rim.out * cos + self.rim.up * sin
    }

    /// The point on the flat part `up` from the bend, with `deep` the share of the thickness from its inside.
    fn on_leg(&self, along: f64, up: f64, deep: f64) -> Point3<f64> {
        self.on_bend(along, self.flange.angle, deep * self.rim.thickness)
            + self.leg_direction() * up
    }

    fn name(&self, tag: NameTag) -> TopoName {
        TopoName {
            step: self.step,
            kind: SubshapeKind::Face,
            tag,
            parents: vec![self.parent.clone()],
        }
    }

    /// Why this flange can't be bent on its own.
    fn check(&self) -> Result<(), FlangeError> {
        let reach = self.flange.length - self.leg;
        if self.leg < LEAST {
            return Err(FlangeError::TooShort(rounded_up(reach + LEAST)));
        }
        let [width, depth] = [self.flange.relief_width, self.flange.relief_depth];
        if self.flange.is_set_in() {
            match self.flange.relief {
                Relief::None if self.setback > 0.0 => return Err(FlangeError::FlushWithoutRelief),
                Relief::Round if depth < width / 2.0 - 1e-9 => {
                    return Err(FlangeError::ShallowRelief(rounded_up(width / 2.0)));
                }
                _ => {}
            }
        }
        if self.setback >= self.rim.width - LEAST {
            return Err(self.refused(EdgeRefusal::FlushTooDeep(rounded_up(self.setback))));
        }
        for i in 0..2 {
            self.check_end(i)?;
        }
        let [from, to] = self.bent();
        if !self.has_room() {
            let met: f64 = self.met.map(|met| f64::from(u8::from(met))).iter().sum();
            let why = if met > 0.0 && 2.0f64.mul_add(met * self.setback, to - from) >= LEAST {
                EdgeRefusal::NoRoomFlush
            } else if self.flange.is_set_in() {
                EdgeRefusal::NoRoom
            } else {
                EdgeRefusal::TooNarrow
            };
            return Err(self.refused(why));
        }
        if !self
            .rim
            .is_even(self.range[0].max(0.0), self.range[1].min(self.rim.length))
        {
            return Err(self.refused(EdgeRefusal::Uneven));
        }
        if self.leg_end(1, self.leg) - self.leg_end(0, self.leg) < LEAST {
            return Err(self.refused(EdgeRefusal::Pointed));
        }
        Ok(())
    }

    /// Why this flange can't end where it does.
    fn check_end(&self, end: usize) -> Result<(), FlangeError> {
        let inset = self.flange.inset[end];
        let [width, depth] = self.relief_size();
        // Beside its relief the sheet has to go on past what the relief and the bend take.
        let tip = self.rim.reaches_back(end, self.setback + depth);
        let kind = match self.ends[end] {
            // A relief stays off the bend an earlier flange has there.
            End::Slanted if self.rim.leaves[end] && self.relief(end)[0] > 0.0 => End::RunsOn,
            kind => kind,
        };
        match kind {
            End::Square => Ok(()),
            End::RunsOn => {
                let room = match self.flange.relief {
                    Relief::None => self.rim.thickness,
                    Relief::Square | Relief::Round => width,
                } + tip.max(0.0);
                if inset < room - 1e-9 {
                    return Err(self.refused(EdgeRefusal::RunsOn(rounded_up(room))));
                }
                Ok(())
            }
            End::Slanted | End::Narrows => {
                let behind = self.rim.reaches_back(end, self.setback);
                if self.setback + inset <= 0.0
                    || self.setback + depth <= 0.0
                    || (inset > 0.0 && inset >= behind - 1e-9)
                {
                    return Ok(());
                }
                Err(self.refused(self.corner_refusal(end)))
            }
        }
    }

    /// The refusal of this flange at a corner of its sheet, with the inset that keeps it and what hangs on
    /// beside its relief.
    fn corner_refusal(&self, end: usize) -> EdgeRefusal {
        let [width, depth] = self.relief_size();
        let tip = self.rim.reaches_back(end, self.setback + depth);
        let room = if tip > 0.0 {
            width + tip + LEAST
        } else {
            width
        };
        let behind = self.rim.reaches_back(end, self.setback);
        let room = rounded_up(room.max(behind).max(self.asked[end]));
        match self.ends[end] {
            End::Narrows => EdgeRefusal::Narrows(room),
            End::Slanted if self.setback > 0.0 => EdgeRefusal::FlushCorner(room),
            _ => EdgeRefusal::CutCorner(room),
        }
    }

    /// Why what this flange cuts out takes a piece of the sheet off: a corner beside a relief, or something
    /// that only a smaller relief or another place leaves.
    fn cuts_off(&self) -> FlangeError {
        let [width, depth] = self.relief_size();
        let corner = (0..2).find(|&end| {
            let tip = self.rim.reaches_back(end, self.setback + depth);
            let left = self.flange.inset[end] - width;
            tip > 0.0 && left > 0.0 && left < tip + LEAST && self.has_room_for(end, width + tip)
        });
        self.refused(corner.map_or(EdgeRefusal::CutOff, |end| self.corner_refusal(end)))
    }

    /// Whether an inset of `inset` at one end leaves something of the edge for the bend.
    fn has_room_for(&self, end: usize, inset: f64) -> bool {
        self.rim.length - self.flange.inset[1 - end] - inset > 0.1
    }

    /// Whether the part is only as thick as the sheet where this flange cuts it.
    fn check_thickness(&self, sheet: &Shape) -> Result<(), FlangeError> {
        // Right above and below what is cut.
        let slabs = |rect: &Rect| {
            let outline = Outline::of(self, rect);
            let (bottom, spare) = (-self.rim.thickness, self.spare());
            [[bottom - spare, bottom - LEVEL], [LEVEL, spare]]
                .into_iter()
                .filter_map(|[low, high]| Some(outline.between(low, high)?.0))
                .collect::<Vec<_>>()
        };
        let all: Vec<Shape> = self.taken().flat_map(|rect| slabs(&rect)).collect();
        // One boolean for the usual case that nothing is there.
        if all.is_empty() || !overlaps(sheet, &compound_of(&all)) {
            return Ok(());
        }
        let thicker = |rect: Option<Rect>| {
            rect.is_some_and(|rect| slabs(&rect).iter().any(|slab| overlaps(sheet, slab)))
        };
        if thicker(self.strip()) {
            return Err(self.refused(EdgeRefusal::ThickerBend(rounded_up(self.setback))));
        }
        for end in 0..2 {
            if thicker(self.beside(end)) {
                return Err(self.refused(if self.met[end] {
                    EdgeRefusal::ThickerCorner
                } else {
                    EdgeRefusal::ThickerRelief
                }));
            }
        }
        Ok(())
    }

    /// How far its cuts pass the sheet.
    fn spare(&self) -> f64 {
        SPARE.min(self.rim.thickness / 4.0)
    }

    /// What a flush bend takes of the sheet.
    fn strip(&self) -> Option<Rect> {
        (self.setback > 0.0).then_some([self.range, [-self.setback, 0.0]])
    }

    /// What is cut out of the sheet beside the bend at one end, by a relief or at a corner with another flange.
    fn beside(&self, end: usize) -> Option<Rect> {
        let (at, back) = (self.range[end], -self.setback);
        let away: f64 = if end == 0 { -1.0 } else { 1.0 };
        let [width, depth] = self.relief(end);
        let (other, deep) = if width > 0.0 {
            (away.mul_add(width, at), back - depth)
        } else if self.met[end] {
            let square = self.corner_relief();
            ((-away).mul_add(square, at), back - square)
        } else {
            return None;
        };
        Some([[at.min(other), at.max(other)], [deep, 0.0]])
    }

    /// The edge of the sheet the bend starts from.
    fn behind(&self) -> Rect {
        [self.bent(), [-self.setback - LEAST, -self.setback]]
    }

    /// Everything this flange cuts out of the sheet.
    fn taken(&self) -> impl Iterator<Item = Rect> + '_ {
        let beside = (0..2).filter_map(|end| self.beside(end));
        self.strip().into_iter().chain(beside)
    }

    /// Whether this flange and `other` bend from the two sides or the same side of one flat sheet.
    fn is_level_with(&self, other: &Self) -> bool {
        let deep = (self.rim.start - other.rim.start).dot(&self.rim.up);
        let sides = self.rim.up.dot(&other.rim.up);
        self.sheet == other.sheet
            && ((sides > 1.0 - 1e-4 && deep.abs() < LEAST)
                || (sides < 1e-4 - 1.0 && (deep - self.rim.thickness).abs() < LEAST))
    }

    /// Whether `own` of this flange and `rect` of `other` overlap on the sheet or come closer than `gap`.
    fn overlaps(&self, own: &Rect, other: &Self, rect: &Rect, gap: f64) -> bool {
        let points = |bend: &Self, [[from, to], [low, high]]: &Rect| {
            [[from, low], [to, low], [to, high], [from, high]].map(|[along, out]| {
                let point = bend.rim.at(*along, *out, 0.0) - self.rim.start;
                [point.dot(&self.rim.along), point.dot(&self.rim.out)]
            })
        };
        let (a, b) = (points(self, own), points(other, rect));
        let turned = |v: &Vector3<f64>| [v.dot(&self.rim.along), v.dot(&self.rim.out)];
        let axes = [
            [1.0, 0.0],
            [0.0, 1.0],
            turned(&other.rim.along),
            turned(&other.rim.out),
        ];
        // Two rectangles are apart where a line along a side of one of them runs between them.
        axes.iter().all(|axis| {
            let span = |points: &[[f64; 2]; 4]| {
                let along = points.map(|p| p[0].mul_add(axis[0], p[1] * axis[1]));
                along.iter().fold([f64::MAX, f64::MIN], |[low, high], v| {
                    [low.min(*v), high.max(*v)]
                })
            };
            let ([a_low, a_high], [b_low, b_high]) = (span(&a), span(&b));
            a_high.min(b_high) - a_low.max(b_low) > 1e-9 - gap
        })
    }

    /// The corner of the sheet between this flange's edge and that of `other`, `None` when they face each
    /// other or an inner corner lies between them.
    fn corner_with(&self, other: &Self) -> Option<Corner> {
        let seen = |v: Vector3<f64>| [v.dot(&self.rim.along), v.dot(&self.rim.out)];
        let start = seen(other.rim.start - self.rim.start);
        let along = seen(other.rim.along);
        if along[1].abs() < 1e-4 {
            return None;
        }
        let other_at = -start[1] / along[1];
        let own_at = other_at.mul_add(along[0], start[0]);
        let end = |at: f64, length: f64| {
            if at < LEAST {
                Some((0, (-at).max(0.0)))
            } else if at > length - LEAST {
                Some((1, (at - length).max(0.0)))
            } else {
                None
            }
        };
        let (own, own_past) = end(own_at, self.rim.length)?;
        let (theirs, their_past) = end(other_at, other.rim.length)?;
        // Each edge lies on the other one's side of the sheet.
        let far = if theirs == 0 { other.rim.length } else { 0.0 };
        if along[1].mul_add(far, start[1]) > 0.0 {
            return None;
        }
        Some(Corner {
            ends: [own, theirs],
            past: [own_past, their_past],
            cos: if own == theirs { along[0] } else { -along[0] },
        })
    }

    fn is_square_to(&self, other: &Self) -> bool {
        self.rim.along.dot(&other.rim.along).abs() <= 1e-4
    }

    /// The insets at `corner` that keep this flange with its relief and that of `other` each on their side
    /// of its bisector.
    fn least_insets(&self, corner: &Corner) -> [f64; 2] {
        // The inverse of the tangent of half the corner's angle.
        let slant = ((1.0 + corner.cos) / (1.0 - corner.cos)).max(0.0).sqrt();
        let [width, depth] = self.relief_size();
        let least = (self.setback + depth).mul_add(slant, width) + LEAST;
        corner.past.map(|past| least - past)
    }

    /// The inset that keeps this flange and `other` apart at the corner between them, when there is one
    /// that leaves something of both edges.
    fn apart_at_corner(&self, other: &Self) -> Option<(Corner, f64)> {
        let corner = self.corner_with(other)?;
        let [own, theirs] = self.least_insets(&corner);
        let inset = own.max(theirs);
        let fits =
            self.has_room_for(corner.ends[0], inset) && other.has_room_for(corner.ends[1], inset);
        fits.then_some((corner, inset))
    }

    /// The refusal of this flange and `other`, which take the sheet from each other.
    fn clash(&self, other: &Self) -> FlangeError {
        let why = match (self.apart_at_corner(other), self.flange.position) {
            (Some((corner, inset)), _) => {
                let whole = corner.is_sharp()
                    && self.is_square_to(other)
                    && self.rim.up.dot(&other.rim.up) > 0.0;
                let inset = rounded_up(inset);
                if whole {
                    MeetRefusal::SquareCorner(inset)
                } else {
                    MeetRefusal::Corner(inset)
                }
            }
            (None, FlangePosition::Beyond) => MeetRefusal::NarrowReliefs,
            (None, FlangePosition::Flush) => MeetRefusal::NarrowFlush,
        };
        self.against(other, why)
    }

    /// Whether what this flange cuts out of the sheet comes closer than `gap` to what `other` does.
    fn cuts_meet(&self, other: &Self, gap: f64) -> bool {
        self.taken().any(|own| {
            other
                .taken()
                .any(|cut| self.overlaps(&own, other, &cut, gap))
        })
    }

    /// Whether this flange cuts away what `other` bends from.
    fn undercuts(&self, other: &Self) -> bool {
        let behind = other.behind();
        let mut taken = self.taken();
        if !taken.any(|own| self.overlaps(&own, other, &behind, 0.0)) {
            return false;
        }
        if self.flange.relief != Relief::Round {
            return true;
        }
        // A round relief takes less than its rectangle.
        let strip = Outline::of(other, &behind).between(-other.rim.thickness, 0.0);
        strip.is_none_or(|(strip, _)| {
            let mut cuts = self.cuts().into_iter();
            cuts.any(|cut| cut.solid().is_none_or(|(cut, _)| overlaps(&cut, &strip)))
        })
    }

    /// The bend with its flat part, each face named.
    fn solid(&self) -> Option<(Shape, NameRegistry)> {
        let (angle, thickness) = (self.flange.angle, self.rim.thickness);
        let line =
            |a: Point3<f64>, b: Point3<f64>| Edge::line(&kernel_point(&a), &kernel_point(&b)).ok();
        let [from, to] = self.bent();
        // The bend turns from out to up, around the axis it is extruded along or its faces are no cylinders.
        let along = self.rim.along;
        let turn = along * self.rim.out.cross(&self.rim.up).dot(&along).signum();
        let center = kernel_point(&self.rim.at(from, -self.setback, self.flange.bend_radius));
        let arc = |a: Point3<f64>, b: Point3<f64>, normal: Vector3<f64>| {
            let normal = Direction::new(normal.x, normal.y, normal.z).ok()?;
            Edge::arc_around(&center, &normal, &kernel_point(&a), &kernel_point(&b))
        };
        let (inside, outside) = (
            |turned| self.on_bend(from, turned, 0.0),
            |turned| self.on_bend(from, turned, thickness),
        );
        let flank = |i: usize| {
            let side = SIDES[i];
            self.name(if self.met[i] {
                NameTag::FlangeBendFlank { side }
            } else {
                NameTag::FlangeFlank { side }
            })
        };
        let bend = prism(
            &[
                (
                    Some(self.name(NameTag::FlangeBend {
                        face: BendSide::Inside,
                    })),
                    arc(inside(0.0), inside(angle), turn)?,
                ),
                (None, line(inside(angle), outside(angle))?),
                (
                    Some(self.name(NameTag::FlangeBend {
                        face: BendSide::Outside,
                    })),
                    arc(outside(angle), outside(0.0), -turn)?,
                ),
                (None, line(outside(0.0), inside(0.0))?),
            ],
            &vector(&(self.rim.along * (to - from))),
            [Some(flank(0)), Some(flank(1))],
        )?;
        let at = |end: usize, up: f64| self.on_leg(self.leg_end(end, up), up, 0.0);
        let side = |i: usize| self.name(NameTag::FlangeFlank { side: SIDES[i] });
        let face = |face| self.name(NameTag::FlangeLeg { face });
        let through = self.on_leg(0.0, 0.0, 1.0) - self.on_leg(0.0, 0.0, 0.0);
        let leg = prism(
            &[
                (None, line(at(0, 0.0), at(1, 0.0))?),
                (Some(side(1)), line(at(1, 0.0), at(1, self.leg))?),
                (
                    Some(self.name(NameTag::FlangeTip)),
                    line(at(1, self.leg), at(0, self.leg))?,
                ),
                (Some(side(0)), line(at(0, self.leg), at(0, 0.0))?),
            ],
            &vector(&through),
            [Some(face(BendSide::Inside)), Some(face(BendSide::Outside))],
        )?;
        let op = bend.0.fuse_op(&leg.0);
        let solid = op.shape().ok()?;
        let mut names = bend.1;
        names.merge(leg.1);
        names.apply_history(&op, &solid);
        Some((solid, names))
    }

    /// Points spread through the flange, each with its weight in the volume.
    fn samples(&self) -> Vec<([f64; 3], f64)> {
        const COUNT: usize = 96;
        // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
        const STEPS: [f64; 3] = [
            0.819_172_513_396_164_4,
            0.671_043_606_703_789,
            0.549_700_477_901_970_1,
        ];
        let [from, to] = self.bent();
        let (angle, radius) = (self.flange.angle, self.flange.bend_radius);
        let thickness = self.rim.thickness;
        (1..=COUNT)
            .flat_map(|n| {
                #[allow(clippy::cast_precision_loss)]
                let [along, up, deep] = STEPS.map(|step| (n as f64).mul_add(step, 0.5).fract());
                let into = deep * thickness;
                let bend = self.on_bend(along.mul_add(to - from, from), up * angle, into);
                let up = up * self.leg;
                let ends = [self.leg_end(0, up), self.leg_end(1, up)];
                let width = ends[1] - ends[0];
                let leg = self.on_leg(along.mul_add(width, ends[0]), up, deep);
                [
                    (bend.into(), (to - from) * angle * (radius + into)),
                    (leg.into(), width * self.leg),
                ]
            })
            .collect()
    }

    /// The way from past the rim to where the bend starts at one end, around the relief there.
    /// The flange before this one cuts the relief at a corner they share.
    fn way_in(&self, end: usize) -> (Vec<[f64; 2]>, Vec<Side>) {
        let past = self.spare();
        let away: f64 = if end == 0 { -1.0 } else { 1.0 };
        let (at, back) = (self.range[end], -self.setback);
        let wall = |wall| Side {
            wall: Some((SIDES[end], wall)),
            through: None,
        };
        let [width, depth] = self.relief(end);
        if width > 0.0 {
            let (outer, deep) = (away.mul_add(width, at), back - depth);
            let mut bottom = wall(ReliefWall::Back);
            let (mut low, mut straight) = (deep, deep);
            if self.flange.relief == Relief::Round {
                // A half circle, or what of it lies before the end of the edge.
                let radius = self.flange.relief_width / 2.0;
                straight = deep + radius;
                let past_middle = radius - width;
                let rise = past_middle.mul_add(-past_middle, radius * radius);
                low = straight - rise.max(0.0).sqrt();
                let half = (past_middle / radius).clamp(-1.0, 1.0).acos() / 2.0;
                bottom.through = Some([
                    away.mul_add(radius * (1.0 - half.cos()), at),
                    radius.mul_add(-half.sin(), straight),
                ]);
            }
            let mut points = vec![[outer, past], [outer, low], [at, straight]];
            let mut sides = vec![wall(ReliefWall::Outer), bottom];
            // A half circle right from a flush bend on leaves no wall beside it.
            if self.setback <= 0.0 || (back - straight).abs() > LEVEL {
                points.push([at, back]);
                sides.push(wall(ReliefWall::Inner));
            }
            return (points, sides);
        }
        let square = self.corner_relief();
        let outer = if self.met[end] {
            // Past the neighbor's rim, a setback further out.
            away.mul_add(self.setback + past, at)
        } else if self.flange.inset[end] > 0.0 {
            at
        } else {
            away.mul_add(past, at)
        };
        if self.met[end] && end == 1 {
            let (inner, deep) = (at - square, back - square);
            return (
                vec![[outer, past], [outer, deep], [inner, deep], [inner, back]],
                vec![
                    Side::default(),
                    wall(ReliefWall::Back),
                    wall(ReliefWall::Inner),
                ],
            );
        }
        (vec![[outer, past], [outer, back]], vec![Side::default()])
    }

    /// What this flange cuts out of the sheet.
    fn cuts(&self) -> Vec<Outline<'_>> {
        let outline = |points: Vec<[f64; 2]>, mut sides: Vec<Side>| {
            sides.push(Side::default());
            Outline {
                bend: self,
                corners: points.into_iter().zip(sides).collect(),
            }
        };
        if self.setback > 0.0 {
            // One cut along the edge takes the strip with the reliefs.
            let ((mut points, mut sides), (mut out, mut out_sides)) =
                (self.way_in(0), self.way_in(1));
            out.reverse();
            out_sides.reverse();
            points.append(&mut out);
            sides.push(Side::default());
            sides.append(&mut out_sides);
            return vec![outline(points, sides)];
        }
        [0, 1]
            .into_iter()
            .map(|end| self.way_in(end))
            .filter(|(points, _)| points.len() > 2)
            .map(|(mut points, sides)| {
                if let Some(last) = points.last_mut() {
                    last[1] = self.spare();
                }
                outline(points, sides)
            })
            .collect()
    }

    /// Whether some of the sheet is still there right behind the bend.
    fn has_sheet_left(&self, body: &Shape) -> bool {
        let [from, to] = self.bent();
        let points: Vec<[f64; 3]> = (1..10)
            .map(|i| {
                let along = from + (to - from) * f64::from(i) / 10.0;
                let behind = self.rim.thickness * 1e-2;
                self.rim
                    .at(along, -self.setback - behind, -self.rim.thickness / 2.0)
                    .into()
            })
            .collect();
        body.classify_points(&points, 1e-7)
            .is_none_or(|states| states.contains(&PointState::Inside))
    }

    /// Whether the sheet of `body` has a hole where a flush bend takes its place.
    fn fills_a_hole(&self, body: &Shape) -> bool {
        if self.setback <= 0.0 {
            return false;
        }
        let [from, to] = [self.range[0].max(0.0), self.range[1].min(self.rim.length)];
        let back = self.rim.thickness.mul_add(-1e-2, -self.setback);
        let outline = Outline::of(self, &[[from, to], [back, 0.0]]);
        let Some((strip, _)) = outline.between(-self.rim.thickness, 0.0) else {
            return false;
        };
        let volume = strip.volume();
        body.common(&strip)
            .is_ok_and(|common| common.volume() < volume * (1.0 - 1e-6))
    }

    /// Whether the flat part reaches the part it is bent from.
    fn leg_meets(&self, body: &Shape) -> bool {
        let at = |end: usize, up: f64, deep: f64| self.on_leg(self.leg_end(end, up), up, deep);
        let line = |a: Point3<f64>, b: Point3<f64>| {
            Some((None, Edge::line(&kernel_point(&a), &kernel_point(&b)).ok()?))
        };
        let low = self.leg.min(LEAST);
        let ring = [
            at(0, low, 0.0),
            at(1, low, 0.0),
            at(1, self.leg, 0.0),
            at(0, self.leg, 0.0),
        ];
        let outline: Option<Vec<_>> = (0..4).map(|i| line(ring[i], ring[(i + 1) % 4])).collect();
        let through = at(0, 0.0, 1.0) - at(0, 0.0, 0.0);
        outline
            .and_then(|outline| prism(&outline, &vector(&through), [None, None]))
            .is_some_and(|(leg, _)| meets(&leg, body))
    }
}

impl<'a> Outline<'a> {
    fn of(bend: &'a Bend<'a>, [[from, to], [low, high]]: &Rect) -> Self {
        let corners = [[*from, *low], [*to, *low], [*to, *high], [*from, *high]];
        Self {
            bend,
            corners: corners.map(|corner| (corner, Side::default())).to_vec(),
        }
    }

    /// The cut through the whole sheet.
    fn solid(&self) -> Option<(Shape, NameRegistry)> {
        let spare = self.bend.spare();
        self.between(-self.bend.rim.thickness - spare, spare)
    }

    fn between(&self, low: f64, high: f64) -> Option<(Shape, NameRegistry)> {
        let at = |[along, out]: [f64; 2]| kernel_point(&self.bend.rim.at(along, out, low));
        let sides = self
            .corners
            .iter()
            .zip(self.corners.iter().cycle().skip(1))
            .map(|((from, side), (to, _))| {
                let (from, to) = (at(*from), at(*to));
                let edge = match side.through {
                    Some(through) => Edge::arc_of_circle(&from, &at(through), &to).ok()?,
                    None => Edge::line(&from, &to).ok()?,
                };
                let name = side
                    .wall
                    .map(|(side, wall)| self.bend.name(NameTag::FlangeRelief { side, wall }));
                Some((name, edge))
            })
            .collect::<Option<Vec<_>>>()?;
        prism(
            &sides,
            &vector(&(self.bend.rim.up * (high - low))),
            [None, None],
        )
    }
}

pub(super) fn vector(v: &Vector3<f64>) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

/// Finds the corners where two flanges meet, and refuses pairs that can't be bent together there.
fn meet_at_corners(bends: &mut [Bend]) -> Result<(), FlangeError> {
    for i in 0..bends.len() {
        for j in 0..bends.len() {
            let (a, b) = (&bends[i], &bends[j]);
            if i < j && a.rim.face.is_same(&b.rim.face) && a.rim.up.dot(&b.rim.up) < 0.0 {
                return Err(a.against(b, MeetRefusal::SameRim));
            }
            // The next edge starts where this one ends.
            let vertex = Shape::from_vertex(&a.rim.corners[1]);
            let shared = vertex.is_same(&Shape::from_vertex(&b.rim.corners[0]))
                && a.rim.up.dot(&b.rim.up) > 0.5;
            // An inner corner of the sheet is refused for each edge on its own.
            if i == j || !shared || a.ends[1] == End::RunsOn || b.ends[0] == End::RunsOn {
                continue;
            }
            if a.flange.inset[1] <= 0.0 && b.flange.inset[0] <= 0.0 {
                if !a.is_square_to(b) || a.ends[1] != End::Square {
                    let Some(corner) = a.corner_with(b) else {
                        continue;
                    };
                    let least = a.least_insets(&corner)[0];
                    return Err(a.against(b, MeetRefusal::SlantedCorner(rounded_up(least))));
                }
                let setback = a.setback;
                bends[i].met[1] = true;
                bends[i].range[1] -= setback;
                bends[j].met[0] = true;
                bends[j].range[0] += setback;
            }
        }
    }
    Ok(())
}

/// Tells each flange the inset the ones beside it at a corner ask for.
fn ask_for_corners(bends: &mut [Bend]) {
    for i in 0..bends.len() {
        for j in i + 1..bends.len() {
            let (a, b) = (&bends[i], &bends[j]);
            if !a.is_level_with(b) {
                continue;
            }
            if let Some((corner, inset)) = a.apart_at_corner(b) {
                for (bend, end) in [i, j].into_iter().zip(corner.ends) {
                    let asked = &mut bends[bend].asked[end];
                    *asked = asked.max(inset);
                }
            }
        }
    }
}

/// Refuses flanges that take the sheet the other one bends from, with `corners` only those an inset at the
/// corner between them helps.
fn keep_apart(bends: &[Bend], corners: bool) -> Result<(), FlangeError> {
    for (i, a) in bends.iter().enumerate() {
        for b in bends[i + 1..].iter().filter(|b| a.is_level_with(b)) {
            // One without room is refused on its own.
            let looked_at =
                !corners || (a.has_room() && b.has_room() && a.apart_at_corner(b).is_some());
            if looked_at && (a.undercuts(b) || b.undercuts(a)) {
                return Err(a.clash(b));
            }
        }
    }
    Ok(())
}

/// Why the cuts of `bends` leave more than one piece of the `sheet`: those of one flange alone, or else
/// those of two together.
fn cut_apart(sheet: &Shape, bends: &[&Bend]) -> FlangeError {
    let apart = |bends: &[&Bend]| {
        let cuts = bends.iter().flat_map(|bend| bend.cuts());
        let cuts: Vec<Shape> = cuts.filter_map(|cut| Some(cut.solid()?.0)).collect();
        let left = sheet.subtract_all_op(&cuts).shape();
        left.map_or(true, |left| left.solids().len() != 1)
    };
    if let Some(bend) = bends.iter().find(|bend| apart(&[bend])) {
        return bend.cuts_off();
    }
    for (i, a) in bends.iter().enumerate() {
        for b in &bends[i + 1..] {
            if a.is_level_with(b) && a.cuts_meet(b, LEAST) && apart(&[a, b]) {
                return a.clash(b);
            }
        }
    }
    match bends {
        [first, ..] if apart(bends) => first.refused(EdgeRefusal::CutOff),
        _ => FlangeError::Kernel,
    }
}
