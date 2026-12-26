//! The Flat pattern tool: a body made of bent sheet laid flat, its size, its bends and its DXF file.

mod dialog;
mod sheet;

#[cfg(debug_driver)]
pub use sheet::laying_flat;

use crate::{Cx, PartWorkspace, ViewCx};
use iced::time::{Duration, Instant};
use model_io::flat::unfold::Unfolded;
use modeling_module::body::{BodyId, PartId};
use modeling_module::flat_pattern::{BendAllowance, FlatPattern, KFactor};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use sheet::{Inputs, Job, Laid};
use std::sync::{Arc, Weak};
use workspace::Read;

/// How long typing into a number has to rest before the part is laid flat with it.
const TYPING_PAUSE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone)]
pub enum FlatMessage {
    /// Opens the dialog on the selected part or face, or closes it without saving.
    Toggle,
    /// Opens the dialog on a part from its row menu.
    Open(BodyId),
    /// Lets clicks in the view pick the base face, or stops that.
    PickBase,
    /// Goes back to the largest flat face.
    ClearBase,
    KFactor(String),
    /// The K factor field lost the focus.
    LeaveKFactor,
    /// Enter in the K factor field, which takes what was typed, else accepts.
    SubmitKFactor,
    /// `KFactor` and Enter in one.
    #[cfg(debug_driver)]
    SetKFactor(String),
    BendLines(bool),
    /// The pointer entered or left a line of the dialog.
    Hover(Option<Row>),
    /// A press on the row of a bend, which keeps it lit.
    Select(usize),
    Accept,
    Cancel,
    /// Writes the file, then saves the choices.
    Export,
    #[cfg(debug_driver)]
    ExportTo(std::path::PathBuf),
}

impl FlatMessage {
    /// Whether it writes nothing, so somebody who may only view the project can do it. Their
    /// `Export` saves no choices.
    pub const fn reads(&self) -> bool {
        match self {
            Self::Accept => false,
            Self::Toggle
            | Self::Open(_)
            | Self::PickBase
            | Self::ClearBase
            | Self::KFactor(_)
            | Self::LeaveKFactor
            | Self::SubmitKFactor
            | Self::BendLines(_)
            | Self::Hover(_)
            | Self::Select(_)
            | Self::Cancel
            | Self::Export => true,
            #[cfg(debug_driver)]
            Self::SetKFactor(_) | Self::ExportTo(_) => true,
        }
    }
}

/// A line of the dialog that names a place on the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Bend(usize),
    /// Into the problems of the last result.
    Problem(usize),
}

/// The open Flat pattern dialog.
#[derive(Debug)]
pub struct FlatTool {
    /// The part laid flat, `None` until a face of one of several is picked.
    body: Option<BodyId>,
    base: Option<TopoRef>,
    /// Clicks in the view pick the base face.
    picking: bool,
    k_text: String,
    /// When a K factor still being typed counts.
    typed_until: Option<Instant>,
    hovered: Option<Row>,
    selected: Option<usize>,
    job: Option<Job>,
    /// What the choices give, `None` until it landed.
    shown: Option<Arc<Laid>>,
    /// A result showed once, so the view frames it beside the dialog.
    framed: bool,
    /// The bends of the last result, whose rows keep their place until the next one.
    bends: usize,
    /// What the view draws was made for this result and line.
    drawn: Option<(Weak<Laid>, Option<Row>)>,
    /// Why the last export made no file.
    failed: Option<String>,
}

/// The K factor `text` stands for.
fn k_factor(text: &str) -> Option<KFactor> {
    KFactor::new(text.trim().replace(',', ".").parse().ok()?)
}

impl FlatTool {
    fn new(body: Option<BodyId>) -> Self {
        Self {
            picking: body.is_none(),
            body,
            base: None,
            k_text: BendAllowance::default().k_factor().to_string(),
            typed_until: None,
            hovered: None,
            selected: None,
            job: None,
            shown: None,
            framed: false,
            bends: 0,
            drawn: None,
            failed: None,
        }
    }

    /// Takes the choices `pattern` holds.
    fn load(&mut self, pattern: Option<&FlatPattern>) {
        let pattern = pattern.cloned().unwrap_or_default();
        self.k_text = pattern.bend.k_factor().to_string();
        self.typed_until = None;
        self.base = pattern.base;
    }

    /// The choices to save, `None` without a K factor.
    fn pattern(&self) -> Option<FlatPattern> {
        Some(FlatPattern {
            base: self.base.clone(),
            bend: BendAllowance::KFactor(k_factor(&self.k_text)?),
        })
    }

    /// The sheet that shows.
    fn sheet(&self) -> Option<&Unfolded> {
        self.shown.as_ref()?.sheet.as_ref().ok()
    }

    /// The bend or problem whose place lights up.
    fn lit(&self) -> Option<Row> {
        self.hovered.or_else(|| self.selected.map(Row::Bend))
    }
}

impl PartWorkspace {
    /// Whether the Flat pattern dialog is open, and has shown a result.
    pub(crate) fn laying_out(&self) -> Option<bool> {
        self.flat_pattern.as_ref().map(|tool| tool.framed)
    }

    /// Whether a typed K factor waits for a pause in typing.
    pub(crate) fn typing_k_factor(&self) -> bool {
        (self.flat_pattern.as_ref()).is_some_and(|tool| tool.typed_until.is_some())
    }

    pub(crate) fn update_flat_pattern(&mut self, cx: &mut Cx<'_>, message: FlatMessage) {
        let opens = matches!(message, FlatMessage::Toggle | FlatMessage::Open(_));
        if opens && cx.read_only == Some(workspace::ReadOnly::HISTORY) && cx.refuses(false) {
            return;
        }
        match message {
            FlatMessage::Toggle if self.flat_pattern.is_some() => {
                self.close_flat_pattern(&cx.read());
            }
            FlatMessage::Toggle => {
                let body = self.body_to_lay(&cx.read());
                let base = Self::selected_flat_face(&cx.read());
                self.open_flat_pattern(cx, body);
                if let Some(tool) = self.flat_pattern.as_mut().filter(|t| t.body.is_some()) {
                    tool.base = base.or_else(|| tool.base.take());
                }
            }
            FlatMessage::Open(body) => self.open_flat_pattern(cx, Some(body)),
            FlatMessage::BendLines(on) => {
                cx.shared.bend_lines = on;
                self.edit_flat_pattern(&cx.read(), message);
            }
            FlatMessage::SubmitKFactor if self.typing_k_factor() => {
                self.edit_flat_pattern(&cx.read(), FlatMessage::LeaveKFactor);
            }
            FlatMessage::Accept | FlatMessage::SubmitKFactor => {
                if !cx.refuses(false) && self.save_flat_pattern(cx) {
                    self.close_flat_pattern(&cx.read());
                }
            }
            FlatMessage::Cancel => {
                self.close_flat_pattern(&cx.read());
            }
            FlatMessage::Export => self.export_flat_pattern(cx, None),
            #[cfg(debug_driver)]
            FlatMessage::ExportTo(path) => self.export_flat_pattern(cx, Some(&path)),
            message => self.edit_flat_pattern(&cx.read(), message),
        }
    }

    fn edit_flat_pattern(&mut self, cx: &ViewCx<'_>, message: FlatMessage) {
        let Some(tool) = &mut self.flat_pattern else {
            return;
        };
        if !matches!(message, FlatMessage::Hover(_)) {
            tool.failed = None;
        }
        match message {
            FlatMessage::PickBase => {
                // Of several parts one has to be picked.
                tool.picking = !tool.picking || tool.body.is_none();
                pick_faces(cx, tool.picking);
            }
            FlatMessage::ClearBase => tool.base = None,
            FlatMessage::KFactor(text) => {
                tool.typed_until = k_factor(&text).map(|_| Instant::now() + TYPING_PAUSE);
                tool.k_text = text;
            }
            FlatMessage::LeaveKFactor => tool.typed_until = None,
            #[cfg(debug_driver)]
            FlatMessage::SetKFactor(text) => {
                tool.typed_until = None;
                tool.k_text = text;
            }
            FlatMessage::Hover(row) => tool.hovered = row,
            FlatMessage::Select(bend) => {
                tool.selected = (tool.selected != Some(bend)).then_some(bend);
            }
            _ => {}
        }
    }

    /// The part to lay flat: the selected one, that of the selected faces or edges, or the only one.
    fn body_to_lay(&self, cx: &ViewCx<'_>) -> Option<BodyId> {
        if let Some(body) = &self.body_selected {
            return Some(body.clone());
        }
        let model = Self::shown_model(cx)?;
        let mut picked = Self::picked_bodies(cx).into_iter();
        match (picked.next(), picked.next(), model.bodies.as_slice()) {
            (Some(body), None, _) => Some(body),
            (_, _, [only]) => Some(only.id.clone()),
            _ => None,
        }
    }

    /// The one face selected when it is flat, which becomes the base face.
    fn selected_flat_face(cx: &ViewCx<'_>) -> Option<TopoRef> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let mut selected = state.view.selected.iter();
        let (face, None) = (selected.next()?, selected.next()) else {
            return None;
        };
        (face.kind == SubshapeKind::Face && face.planar).then(|| face.reference())
    }

    fn open_flat_pattern(&mut self, cx: &mut Cx<'_>, body: Option<BodyId>) {
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        self.menu = None;
        self.keep_material(cx);
        self.export = None;
        self.selected_step = None;
        self.blur_tree();
        self.analysis.close_measure(cx.viewport);
        self.analysis.close_interference(cx.viewport);
        self.analysis.hide_section_panel(cx.viewport);
        self.release_fields(&cx.read());
        self.body_selected = None;
        let tool = FlatTool::new(body.clone());
        pick_faces(&cx.read(), tool.picking);
        self.flat_pattern = Some(tool);
        if let Some(body) = body {
            self.lay_out(&cx.read(), body);
        }
        cx.request(workspace::Request::ShowView);
    }

    /// Lays `body` flat with the choices saved for it.
    pub(crate) fn lay_out(&mut self, cx: &ViewCx<'_>, body: BodyId) {
        let model = Self::model_in_view(cx);
        let Some(tool) = &mut self.flat_pattern else {
            return;
        };
        if tool.body.as_ref() == Some(&body) && tool.job.is_some() {
            return;
        }
        let saved = Self::persistent(cx).flat_pattern_in(&model, &body);
        tool.load(saved.map(|(_, pattern)| pattern));
        tool.body = Some(body);
        tool.selected = None;
        tool.picking = false;
        pick_faces(cx, false);
    }

    /// Closes the dialog without saving, `false` when it was not open.
    pub(crate) fn close_flat_pattern(&mut self, cx: &ViewCx<'_>) -> bool {
        let open = self.drop_flat_pattern(cx);
        if open {
            self.release_fields(cx);
        }
        open
    }

    /// Closes the dialog and leaves what clicks in the view pick to what opened over it.
    fn drop_flat_pattern(&mut self, cx: &ViewCx<'_>) -> bool {
        if self.flat_pattern.take().is_none() {
            return false;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.flat_pattern = None);
        true
    }

    /// Esc: stops picking the base face, then closes the dialog without saving.
    pub(crate) fn escape_flat_pattern(&mut self, cx: &ViewCx<'_>) -> bool {
        match &mut self.flat_pattern {
            None => false,
            Some(tool) if tool.picking && tool.body.is_some() => {
                tool.picking = false;
                pick_faces(cx, false);
                true
            }
            Some(_) => self.close_flat_pattern(cx),
        }
    }

    /// The model of the part as it is now, `None` while an older one stands in for it.
    fn landed_model(&self, cx: &ViewCx<'_>) -> Option<model_cache::Shown> {
        (self.cache).shown_built(cx.view, cx.data, Self::placed(cx))
    }

    /// What the dialog's choices lay flat of the part as it is now, `None` while that builds or
    /// a choice is missing.
    fn wanted(&self, cx: &ViewCx<'_>) -> Option<(Inputs, Arc<BuiltModel>)> {
        let tool = self.flat_pattern.as_ref()?;
        let model = Arc::clone(self.landed_model(cx)?.model());
        let inputs = Inputs {
            model: Arc::downgrade(&model),
            body: tool.body.clone()?,
            base: tool.base.clone(),
            k_factor: k_factor(&tool.k_text)?.get(),
        };
        Some((inputs, model))
    }

    /// The sheet the dialog's choices give of the part as it is now, `None` until it landed.
    fn landed_sheet(&self, cx: &ViewCx<'_>) -> Option<&Unfolded> {
        let (wanted, _) = self.wanted(cx)?;
        let tool = self.flat_pattern.as_ref()?;
        let current = tool.job.as_ref().is_some_and(|job| job.inputs == wanted);
        tool.sheet().filter(|_| current)
    }

    /// The name of the DXF file: the document's, or the part's where there are several.
    fn flat_file_name(&self, cx: &ViewCx<'_>) -> Option<String> {
        let body = self.flat_pattern.as_ref()?.body.clone()?;
        let name = if Self::model_in_view(cx).bodies.len() > 1 {
            Self::part_title(cx, &PartId::Body(body))
        } else {
            Self::document_name(cx)
        };
        let name = workspace_kit::export::files::stem(&name);
        Some(format!("{name} flat pattern"))
    }

    /// Saves the base face and the K factor when they changed, `false` while no sheet landed.
    fn save_flat_pattern(&self, cx: &mut Cx<'_>) -> bool {
        if self.landed_sheet(&cx.read()).is_none() {
            return false;
        }
        let choices = (self.flat_pattern.as_ref())
            .and_then(|tool| Some((tool.pattern()?, tool.body.clone()?)));
        let Some((pattern, body)) = choices else {
            return false;
        };
        let model = Self::model_in_view(&cx.read());
        let saved = Self::persistent(&cx.read())
            .flat_pattern_in(&model, &body)
            .map(|(id, pattern)| (id.clone(), pattern.clone()));
        let unchanged = saved.as_ref().map_or_else(
            || pattern == FlatPattern::default(),
            |(_, saved)| *saved == pattern,
        );
        if !unchanged {
            // Under the id the body had when it was saved first, so it never has two.
            let body = saved.map_or(body, |(id, _)| id);
            let pattern = (pattern != FlatPattern::default()).then(|| Box::new(pattern));
            Self::commit_tx(cx, ModelingTransaction::SetFlatPattern { body, pattern });
        }
        true
    }

    /// Writes the file to `to` or where the user says, then saves the choices and closes the
    /// dialog. A closed file picker changes nothing.
    fn export_flat_pattern(&mut self, cx: &mut Cx<'_>, to: Option<&std::path::Path>) {
        let Some(sheet) = self.landed_sheet(&cx.read()) else {
            return;
        };
        let text = sheet.dxf(cx.shared.bend_lines);
        let Some(name) = self.flat_file_name(&cx.read()) else {
            return;
        };
        let saved = text
            .map_err(workspace_kit::export::ExportError::from)
            .and_then(|text| workspace_kit::export::save_dxf(&name, &text, to));
        match saved {
            Ok(Some(made)) => {
                if cx.read_only.is_none() {
                    self.save_flat_pattern(cx);
                }
                self.close_flat_pattern(&cx.read());
                cx.request(workspace::Request::Notice(made));
            }
            Ok(None) => {}
            Err(error) => {
                if let Some(tool) = &mut self.flat_pattern {
                    tool.failed = Some(format!("Export failed. {error}"));
                }
            }
        }
    }

    /// Takes a picked base face, lays the part flat again once the part or a choice changed, and
    /// hands the view its lines.
    pub(crate) fn sync_flat_pattern(&mut self, cx: &mut Cx<'_>) {
        if self.flat_pattern.is_none() {
            return;
        }
        let view = &cx.read();
        if Self::draft(view).is_some() || Self::session(view).active_sketch.is_some() {
            self.drop_flat_pattern(view);
            return;
        }
        if let Some(notice) = self.take_base_face(view) {
            cx.request(workspace::Request::Notice(notice.into()));
        }
        let view = &cx.read();
        let wanted = self.wanted(view);
        let Some(tool) = &mut self.flat_pattern else {
            return;
        };
        tool.typed_until.take_if(|until| Instant::now() >= *until);
        let current = |job: &Job| {
            let wanted = wanted.as_ref().map(|(inputs, _)| inputs);
            wanted == Some(&job.inputs)
        };
        if let Some((inputs, model)) = wanted.as_ref().filter(|_| tool.typed_until.is_none()) {
            if !tool.job.as_ref().is_some_and(current) {
                let shape = model.body(&inputs.body).map(|body| body.shape.clone());
                tool.job = shape.map(|shape| sheet::start(inputs.clone(), shape, model));
            }
        }
        let laid = (tool.job.as_ref())
            .filter(|job| current(job))
            .and_then(|job| job.laid.get());
        if tool.shown.as_ref().map(Arc::as_ptr) != laid.map(Arc::as_ptr) {
            tool.shown = laid.cloned();
            tool.hovered = None;
            if let Some(laid) = laid {
                tool.framed = true;
                let bends = laid.sheet.as_ref().map_or(0, |sheet| sheet.bends.len());
                tool.selected = tool.selected.filter(|bend| *bend < bends);
                tool.bends = bends;
            }
        }
        let row = tool.lit();
        let shown = tool.shown.as_ref().map(Arc::downgrade);
        let drawn = match (&tool.drawn, &shown) {
            (Some((laid, lit)), Some(shown)) => laid.ptr_eq(shown) && *lit == row,
            (None, None) => true,
            _ => false,
        };
        if drawn {
            return;
        }
        let lines = tool.shown.as_ref().map(|laid| Shared::new(laid.lines(row)));
        tool.drawn = shown.map(|shown| (shown, row));
        view.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.flat_pattern = lines);
    }

    /// Takes the face clicked in the view as the base face, with what to say of one it can't be.
    fn take_base_face(&mut self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let tool = self.flat_pattern.as_mut().filter(|tool| tool.picking)?;
        let picked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let face = s
                    .view
                    .selected
                    .iter()
                    .find(|pick| pick.kind == SubshapeKind::Face)
                    .cloned();
                if face.is_some() {
                    s.view.selected = Shared::default();
                }
                face
            })
            .flatten()?;
        if !picked.planar {
            return Some("The base face has to be flat. Pick a flat face.");
        }
        let model = Self::model_in_view(cx);
        let body = model.body_of_face(&picked.name)?.id.clone();
        if tool.body.as_ref() != Some(&body) {
            tool.body = None;
            self.lay_out(cx, body);
        }
        let tool = self.flat_pattern.as_mut()?;
        tool.base = Some(picked.reference());
        tool.picking = false;
        tool.failed = None;
        pick_faces(cx, false);
        None
    }
}

/// Lets clicks in the view pick faces, or nothing.
fn pick_faces(cx: &ViewCx<'_>, on: bool) {
    cx.viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.inbox.pick_mode = if on { PickMode::Faces } else { PickMode::Off };
            s.view.selected = Shared::default();
        });
}
