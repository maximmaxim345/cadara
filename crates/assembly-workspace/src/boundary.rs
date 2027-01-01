//! The Assembly workspace behind the shell's `Workspace` boundary.

use crate::animation::AnimationMessage;
use crate::dialogs::{Batch, Number};
use crate::explode::ExplodeMessage;
use crate::export::ExportMessage;
use crate::joints::SnapField;
use crate::panels::RowTarget;
use crate::part_menu::PartMenuMessage;
use crate::positions::PositionMessage;
use crate::slide::SlideMessage;
use crate::tool_help;
use crate::{AssemblyWorkspace, Cx, Shared, ViewCx};
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::joint::{JointAxis, JointKind};
use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, SessionChange};
use assembly_module::shared_data::{OthersDraft, SharedChange};
use assembly_module::tool::numbers::{moved_instance, turned_about};
use assembly_module::tool::parameters::ParameterTool;
use assembly_module::tool::pattern::{PatternField, PatternType};
use assembly_module::tool::ItemTool;
use assembly_module::user_data::UserChange;
use assembly_module::AssemblyModule;
use modeling_module::expression::{LengthUnit, Parameter, Units};
use modeling_module::occurrence::isometry;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::placement::Placement;
use modeling_module::tool::sizes::Rounding;
use modeling_workspace::viewport::manipulator::{Manipulator, Moved};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::{FitIfCovered, ModelingViewportState};
use nalgebra::Vector3;
use project::{ChangeBuilder, DataId, DataView, ProjectView};
use std::collections::BTreeSet;
use std::sync::Arc;
use storage::recovery::KEPT_CHECKPOINTS;
use uuid::Uuid;
use workspace::{Embedding, History, Panels, Read, RestoreError, Workspace};
use workspace_kit::analysis::{AnalysisMessage, Hold, InterferenceMessage, SectionEscape};
use workspace_kit::history::KEEPS_CHANGES;
use workspace_kit::look_up::LookUp;
use workspace_kit::parameters::ParamEdit;
use workspace_kit::pick_list::PickListMessage;
use workspace_kit::ui::recovery::preview_held;
use workspace_kit::view_frame::Framing;
use workspace_kit::views::open_dialog_tip;

/// What the draft of `item` does to `assembly`, like "Moving Bracket".
fn what_it_does(
    view: &ProjectView,
    assembly: &DataView<AssemblyModule>,
    (item, is_new): (&DraftItem, bool),
) -> String {
    let does = match item {
        _ if is_new => "Adding",
        DraftItem::Instance(instance)
            if assembly
                .persistent
                .instance(instance.id)
                .is_some_and(|before| before.overrides == instance.overrides) =>
        {
            "Moving"
        }
        _ => "Editing",
    };
    let name = match item {
        DraftItem::Instance(instance) => workspace_kit::documents::instance_name(
            view,
            std::slice::from_ref(instance),
            instance.id,
        ),
        DraftItem::Joint(joint) => joint.name.clone(),
        DraftItem::Pattern(pattern) => pattern.name.clone(),
        DraftItem::Explosion(explosion) => explosion.name.clone(),
        DraftItem::MotionLink(link) => link.name.clone(),
    };
    format!("{does} {name}")
}

/// Notice in the dialog of a kept draft whose edited item was deleted.
pub const ITEM_GONE: &str =
    "What this dialog edited was deleted since. Accept adds it again as a new one.";

#[derive(Debug, Clone)]
pub enum Message {
    /// A frame was drawn while the camera turns, or a menu row was hovered.
    Poll,
    Analysis(AnalysisMessage),
    Views(workspace_kit::views::ViewsMessage),
    Animation(AnimationMessage),
    Comment(workspace_kit::comments::CommentMessage),
    Export(ExportMessage),
    Picker(PickerMessage),
    Draft(DraftMessage),
    Row(RowMessage),
    OpenMenu(RowTarget, iced::Point),
    CloseMenu,
    PickList(PickListMessage),
    PartMenu(PartMenuMessage),
    /// Makes a new part of this assembly and opens it.
    NewPart,
    AddJoint,
    /// Opens the dialog of a new pattern of the selected parts.
    AddPattern,
    /// Opens a new motion link of a joint, else of what is selected.
    AddMotionLink(Option<Uuid>),
    /// Puts copies of the selected part into the other holes like the one it is joined in.
    FillHoles,
    /// Grounds or ungrounds the selected instance.
    Ground,
    /// Opens the Move dialog of the selected instance.
    Move,
    /// Opens the Explode dialog on the selected parts.
    Explode,
    /// Shows the parts of an exploded view together again.
    PutTogether,
    /// Slides or plays the exploded view shown.
    Slide(SlideMessage),
    Params(workspace_kit::parameters::ParamMessage),
    ParamMenu(String, iced::Point),
    TogglePartsPanel,
    TogglePartsList,
    ExportPartsList(std::sync::Weak<ProjectView>, DataId),
    /// Capture the very file handed to the native picker or browser without opening either.
    #[cfg(debug_driver)]
    CapturePartsList(
        std::sync::Weak<ProjectView>,
        DataId,
        Arc<std::sync::OnceLock<(String, Vec<u8>)>>,
    ),
    ToggleJointsPanel,
    /// Folds the Views or the Parameters panel to its title.
    FoldLookUp(LookUp),
    OpenLookUp(LookUp),
    DismissJointIntro,
    /// Shows the limits of the Joint dialog or folds them away.
    ToggleLimits,
    /// Enter outside text fields: inserts the picked document, else accepts the dialog.
    Confirm,
    /// Esc in one of the workspace's text fields.
    Escape,
    /// The dialog's size, with whether the Interference panel was drawn showing the first
    /// result of its opening.
    DialogResized(iced::Size, Option<bool>),
    /// Text typed into the Section Analysis offset.
    SectionOffset(String),
    SetUnits(Units),
    /// The `Select` button of the Assemble group: closes the picker, Measure and Section.
    Select,
}

#[derive(Debug, Clone)]
pub enum PickerMessage {
    Open(Option<DataId>),
    Select(DataId),
    Insert(DataId),
    /// Inserts a document dropped on the view at a window point.
    InsertAt(DataId, iced::Point),
    Filter(String),
    ToggleFolder(project::Path),
    /// Asks for a file to import and place instead.
    FromFile,
    Close,
}

#[derive(Debug, Clone)]
pub enum DraftMessage {
    Accept,
    Cancel,
    Number(Number, String),
    NumberFocused(Number),
    NumberBlurred(Number),
    /// Takes a completion offered under a number.
    Suggest(Number, workspace_kit::parameters::Suggestion),
    /// The `fx` of a number: lists the parameters for its text before the caret, `None` closes
    /// the list.
    Names(Number, Option<String>),
    /// Puts a listed name at the caret of the number being typed into.
    PutName(Number, String),
    /// Enter in a number field: keeps a typed value, else accepts the dialog.
    Submit,
    /// A click on the value box of a number beside its handle in the view.
    EditBox(Number),
    /// Enter or a press outside the box keeps what was typed.
    CommitBox,
    /// Esc in the box.
    CancelBox,
    /// Esc in the dialog field of a number.
    CancelTyping(Number),
    /// Tab outside widgets that take it, moving the ring that way.
    TabKey(icara::focus::Direction),
    /// Tab moved the ring to this number field, or to a control before it.
    RingAt(Option<iced::widget::Id>),
    /// A digit, `.` or `-` typed outside text fields.
    TypeKey(String),
    ToggleGrounded,
    /// Folds or unfolds the numbers that place a new part.
    TogglePosition,
    SetKind(JointKind),
    SetAxis(JointAxis),
    ToggleFlip,
    /// Links the angle or the offset of a joint of the motion link.
    SetLinked(SnapField, assembly_module::number::Number),
    /// Turns the direction of the motion link around.
    ToggleReverse,
    /// Gives the motion link the numbers of its gears' teeth.
    UseTeeth,
    /// Turns the second gear of the motion link until the teeth interlock.
    Interlock,
    /// Turns a joint limit on at the joint's current value, or off.
    ToggleLimit(Number),
    /// A press on the greyed box of a number.
    PressGreyed(Number),
    Activate(SnapField),
    Clear(SnapField),
    /// Puts an edge snap on the other face along its edge.
    OtherFace(SnapField),
    /// Ungrounds the first part of the joint, as an undo step of its own.
    UngroundFirst,
    SetPatternType(PatternType),
    /// Runs the drafted pattern along or about an axis of the assembly.
    SetPatternAxis(WorldAxis),
    /// Fills the holes like the one this joint is in.
    SetPatternJoint(Uuid),
    /// Fills the places the drafted pattern leaves out again.
    RestorePlaces,
    /// Leaves the drafted pattern to join its part to a hole.
    JoinPatternPart,
    ActivatePattern(PatternField),
    ClearPattern(PatternField),
    /// Text typed into the field of a part parameter, by its id.
    Override(Uuid, String),
    /// A part parameter field took the focus, by its parameter's id.
    OverrideFocused(Uuid),
    /// A part parameter field lost the focus, by its parameter's id.
    OverrideBlurred(Uuid),
    /// Enter in the field of a part parameter: keeps a typed value, else accepts the dialog.
    SubmitOverride(Uuid),
    ResetOverride(Uuid),
    Explode(ExplodeMessage),
    Position(PositionMessage),
}

#[derive(Debug, Clone)]
pub enum RowMessage {
    Select(Uuid),
    /// Opens the instance's source in its tab.
    Open(Uuid),
    /// Edits the part these instances lead to in place, inside this tab.
    EditInPlace(Vec<Uuid>),
    Move(Uuid),
    /// Opens the dialog setting the instance's part parameters.
    Parameters(Uuid),
    /// Makes the instance's joints move for this instance alone, or puts them back as in its document.
    ToggleFlexible(Uuid),
    /// Opens the dialog setting where the joints of a flexible instance stand.
    Positions(Uuid),
    ToggleGround(Uuid),
    ToggleHidden(Uuid),
    /// Hides what these instances down from the assembly place inside a placed one, or shows it.
    ToggleHiddenInside(Vec<Uuid>),
    Delete(Uuid),
    /// Moves the inline part the instance places into a document of its own.
    OwnDocument(Uuid),
    /// Opens the Insert draft of an inline part.
    Place(DataId),
    /// Selects a part or assembly inside a placed one, by the instances down to it.
    SelectInside(Vec<Uuid>),
    /// Shows or hides the rows of what a placed assembly holds.
    ToggleInside(Vec<Uuid>),
    /// Opens the document of a part or assembly inside a placed one.
    OpenInside(Vec<Uuid>),
    /// Opens the assembly placing a part inside a placed one, with that part selected.
    OpenAround(Vec<Uuid>),
    /// Opens an inline part in its tab.
    OpenPart(DataId),
    /// Opens a part or an assembly in its tab with all its comments.
    OpenComments(DataId),
    PartOwnDocument(DataId),
    /// Asks before deleting an inline part with its instances and joints.
    DeletePart(DataId),
    ConfirmDelete,
    CancelDelete,
    EditJoint(Uuid),
    /// Selects the row of a joint or motion link, or picks the joint into the open Motion link
    /// dialog.
    SelectJoint(Uuid),
    PressOutsideJoints(iced::Point),
    DeleteJoint(Uuid),
    EditLink(Uuid),
    /// Gives the motion link the numbers of its gears' new teeth.
    UpdateLink(Uuid),
    DeleteLink(Uuid),
    /// Moves an assembly saved before all joints were solved together over to that.
    SolveTogether,
    /// The pointer rests on the row of a joint or motion link.
    HoverJoint(Option<Uuid>),
    /// Selects every copy of a pattern.
    SelectPattern(Uuid),
    /// Shows or hides the rows of the copies of a pattern.
    TogglePattern(Uuid),
    /// Shows or hides every copy of a pattern in the view.
    ToggleCopies(Uuid),
    EditPattern(Uuid),
    DeletePattern(Uuid),
    /// Shows the parts apart in an exploded view, or together when it shows.
    ToggleExplosion(Uuid),
    EditExplosion(Uuid),
    DuplicateExplosion(Uuid),
    DeleteExplosion(Uuid),
    /// Leaves out the place of a copy, with everything its pattern copies there.
    LeaveOut(Uuid),
    /// Leaves out the places of the selected copies.
    LeaveOutSelected,
    /// Makes a copy, and what its pattern copies with it, parts of their own.
    TakeOut(Uuid),
    /// Makes every copy of a pattern a part of its own.
    BreakUp(Uuid),
    StartRename(RowTarget),
    RenameInput(String),
    CommitRename,
}

/// A draft kept in the recovery file, or by the tab after Cancel.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct KeptDraft {
    pub draft: AssemblyDraft,
    /// The parameters when the recovery file was written, to follow one renamed or deleted
    /// since. Empty when the draft names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    /// What the view showed apart when the Explode dialog opened, which the tab alone keeps.
    #[serde(skip)]
    pub before: Option<assembly_module::explosion::Exploded>,
    /// The item the draft edits, once it was deleted under the dialog. The recovery file leaves
    /// it out.
    #[serde(skip)]
    deleted: Option<DraftItem>,
}

impl KeptDraft {
    /// The open draft of `data` with its whole undo history.
    pub fn of(data: &DataView<AssemblyModule>) -> Option<Self> {
        data.session_data.draft.clone().map(|draft| Self {
            draft,
            before: None,
            parameters: Vec::new(),
            deleted: data.session_data.draft_deleted.clone(),
        })
    }

    fn with_parameters(mut self, scope: &[Parameter]) -> Self {
        let draft = &self.draft.draft;
        let checkpoints = draft.history.iter().chain(&draft.redo);
        let texts = checkpoints
            .map(|checkpoint| &checkpoint.snapshot)
            .chain([&draft.item])
            .flat_map(DraftItem::texts);
        self.parameters = workspace_kit::parameters::kept_with(texts, scope);
        self
    }

    /// The draft with only the newest checkpoints the recovery file keeps.
    fn capped(mut self) -> Self {
        for steps in [&mut self.draft.draft.history, &mut self.draft.draft.redo] {
            steps.drain(..steps.len().saturating_sub(KEPT_CHECKPOINTS));
        }
        self
    }

    /// Opens the draft in `data` again, with its preview off while `held`.
    pub fn reopen(self, data: &DataView<AssemblyModule>, held: bool, cb: &mut ChangeBuilder) {
        let deleted = self
            .deleted
            .filter(|item| item.committed(data.persistent).is_none());
        let (mut draft, fits) = self.draft.rebased(data.persistent, deleted.as_ref());
        draft.draft.preview = !held;
        let exploded = crate::explode::shown_with(&draft.draft.item);
        if exploded != data.session_data.exploded {
            data.apply_session(SessionChange::Explode(exploded), cb);
        }
        data.apply_session(SessionChange::OpenDraft(draft), cb);
        if deleted.is_some() {
            data.apply_session(SessionChange::SetDraftDeleted(deleted), cb);
        }
        let notice = match (fits, held) {
            (true, false) => None,
            (false, false) => Some(ITEM_GONE.to_string()),
            (true, true) => Some(preview_held().to_string()),
            (false, true) => Some(format!("{ITEM_GONE} {}", preview_held())),
        };
        if notice.is_some() {
            data.apply_session(SessionChange::NoteDraft(notice), cb);
        }
    }
}

impl AssemblyWorkspace {
    pub(crate) fn close_analysis(&mut self, cx: &ViewCx<'_>) {
        self.analysis.close_measure(cx.viewport);
        self.analysis.close_interference(cx.viewport);
        self.analysis.hide_section_panel(cx.viewport);
    }

    /// Keeps the dialog's height, unless the Interference panel was drawn before the first result
    /// of its opening landed, so the view frames beside the panel as that result shows it.
    fn dialog_resized(&mut self, size: iced::Size, framed: Option<bool>) {
        if framed.is_none() || self.analysis.interference_framed() == framed {
            self.dialog_height = size.height;
        }
    }

    fn update_analysis(&mut self, cx: &ViewCx<'_>, message: AnalysisMessage) {
        if self.analysis.opens(&message) {
            if Self::draft(cx).is_some() {
                return;
            }
            self.picker = None;
        }
        let selects = matches!(
            message,
            AnalysisMessage::Interference(InterferenceMessage::Select(_))
        );
        self.analysis.update(
            cx.viewport,
            &Self::user(cx).sections,
            Self::units(cx),
            message,
        );
        if selects {
            self.analysis
                .bring_pair_into_view(cx.viewport, &cx.layout, self.dialog_height);
        }
    }

    /// Whether `message` only looks at the data, moves the view, selects, shows and hides or gives
    /// up an edit, so it works while the tab only reads. It does so in History, and in a project
    /// whose host lets this user only view, where a dialog may be open since before.
    pub(crate) const fn reads(message: &Message) -> bool {
        use workspace_kit::parameters::ParamMessage as Param;
        use RowMessage as Row;
        match message {
            Message::Views(views) => views.reads(),
            Message::Row(row) => matches!(
                row,
                Row::Select(_)
                    | Row::Open(_)
                    | Row::OpenPart(_)
                    | Row::OpenComments(_)
                    | Row::ToggleHidden(_)
                    | Row::ToggleExplosion(_)
                    | Row::ToggleHiddenInside(_)
                    | Row::SelectInside(_)
                    | Row::ToggleInside(_)
                    | Row::OpenInside(_)
                    | Row::OpenAround(_)
                    | Row::SelectJoint(_)
                    | Row::PressOutsideJoints(_)
                    | Row::HoverJoint(_)
                    | Row::SelectPattern(_)
                    | Row::TogglePattern(_)
                    | Row::ToggleCopies(_)
                    | Row::CancelDelete
            ),
            Message::Params(param) => {
                matches!(
                    param,
                    Param::Select(_) | Param::ShowUses(_) | Param::CancelDelete
                )
            }
            Message::Draft(draft) => matches!(
                draft,
                DraftMessage::Cancel
                    | DraftMessage::CancelBox
                    | DraftMessage::CancelTyping(_)
                    // The focus moves through the fields of a dialog that is still open.
                    | DraftMessage::NumberFocused(_)
                    | DraftMessage::NumberBlurred(_)
                    | DraftMessage::OverrideFocused(_)
                    | DraftMessage::OverrideBlurred(_)
                    | DraftMessage::Position(PositionMessage::Focus(_) | PositionMessage::Blur(_))
                    | DraftMessage::TabKey(_)
                    | DraftMessage::RingAt(_)
            ),
            Message::Comment(comment) => comment.reads(),
            Message::Animation(animation) => {
                matches!(
                    animation,
                    AnimationMessage::Stop | AnimationMessage::Frame(_)
                )
            }
            Message::Picker(picker) => matches!(picker, PickerMessage::Close),
            #[cfg(debug_driver)]
            Message::CapturePartsList(..) => true,
            Message::Poll
            | Message::Analysis(_)
            | Message::Export(_)
            | Message::OpenMenu(..)
            | Message::CloseMenu
            | Message::PickList(_)
            | Message::PartMenu(_)
            | Message::ParamMenu(..)
            | Message::TogglePartsPanel
            | Message::TogglePartsList
            | Message::ExportPartsList(..)
            | Message::ToggleJointsPanel
            | Message::PutTogether
            // How far an exploded view is apart lives in the session.
            | Message::Slide(_)
            | Message::FoldLookUp(_)
            | Message::OpenLookUp(_)
            // The user's hint state in the library, not the project.
            | Message::DismissJointIntro
            | Message::ToggleLimits
            // Enter refuses itself where it would accept something.
            | Message::Confirm
            | Message::Escape
            | Message::DialogResized(..)
            | Message::SectionOffset(_)
            | Message::Select => true,
            Message::NewPart
            | Message::AddJoint
            | Message::AddPattern
            | Message::AddMotionLink(_)
            | Message::FillHoles
            | Message::Ground
            | Message::Move
            | Message::Explode
            | Message::SetUnits(_) => false,
        }
    }

    /// Shows the parts together before `message` opens Interference, which compares where they
    /// really stand.
    fn join_for_analysis(&self, cx: &mut Cx<'_>, message: &AnalysisMessage) {
        let opens = matches!(message, AnalysisMessage::ToggleInterference)
            && self.analysis.opens(message)
            && Self::draft(&cx.read()).is_none();
        if opens {
            Self::put_together(cx, "find overlaps");
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn handle(&mut self, cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        if stops_animation(&message) {
            self.stop_animation(cx);
        }
        if self.export_takes(&cx.read(), &message) {
            return iced::Task::none();
        }
        if self.confirm_delete.is_some()
            && !matches!(
                message,
                Message::Poll | Message::Row(RowMessage::ConfirmDelete | RowMessage::CancelDelete)
            )
        {
            if matches!(message, Message::Confirm) {
                return self.update_rows(cx, RowMessage::ConfirmDelete);
            }
            return iced::Task::none();
        }
        if let Some(task) = self.delete_question_takes(cx, &message) {
            return task;
        }
        match message {
            Message::Poll => {}
            Message::Analysis(AnalysisMessage::BoxSelect) => {
                let task = self.handle(cx, Message::Select);
                self.update_analysis(&cx.read(), AnalysisMessage::BoxSelect);
                return task;
            }
            Message::Analysis(AnalysisMessage::PutTogether) => {
                return self.handle(cx, Message::PutTogether);
            }
            Message::Analysis(message) => {
                self.join_for_analysis(cx, &message);
                self.update_analysis(&cx.read(), message);
            }
            Message::Views(message) => return self.update_views(cx, message),
            Message::Animation(message) => self.update_animation(cx, message),
            Message::Comment(message) => return self.update_comments(cx, message),
            Message::Slide(message) => self.update_slide(cx, message),
            Message::Export(message) => self.update_export(cx, message),
            Message::Picker(message) => return self.update_picker(cx, message),
            Message::Draft(message) => return self.update_draft(cx, message),
            Message::Row(message) => return self.update_rows(cx, message),
            Message::OpenMenu(target, at) => self.menu = Some((target, at)),
            Message::CloseMenu => {
                self.menu = None;
                self.params.menu = None;
            }
            Message::PickList(message) => workspace_kit::pick_list::update(cx.viewport, &message),
            Message::PartMenu(message) => self.update_part_menu(cx, message),
            Message::Params(message) => return self.update_parameters(cx, message),
            Message::ParamMenu(name, at) => self.params.menu = Some((name, at)),
            Message::FoldLookUp(panel) => cx.shared.look_ups.fold(panel),
            Message::OpenLookUp(panel) => cx.shared.look_ups.open(panel),
            Message::NewPart => self.new_part(cx),
            Message::AddJoint => self.add_joint(cx),
            Message::AddPattern => self.add_pattern(cx),
            Message::AddMotionLink(from) => self.add_link(cx, from),
            Message::FillHoles => self.fill_holes(cx),
            Message::Ground => self.ground_selected(cx),
            Message::Move => {
                if let Some(id) = Self::selected_part(&cx.read()) {
                    self.move_instance(cx, id);
                } else {
                    Self::refuse_inside(cx);
                }
            }
            Message::Explode => self.open_explode(cx, None),
            Message::PutTogether => Self::commit_session(cx, SessionChange::Explode(None)),
            Message::TogglePartsPanel => cx.shared.parts_collapsed = !cx.shared.parts_collapsed,
            Message::TogglePartsList => self.toggle_parts_list(cx),
            Message::ExportPartsList(view, data) => {
                self.save_parts_list(cx, &view, data, |stem, bytes| {
                    workspace_kit::save::save(stem, ("CSV", "csv"), bytes)
                });
            }
            #[cfg(debug_driver)]
            Message::CapturePartsList(view, data, file) => {
                self.save_parts_list(cx, &view, data, |stem, bytes| {
                    let _ = file.set((stem.to_owned(), bytes.to_vec()));
                    Ok(None)
                });
            }
            Message::ToggleJointsPanel => cx.shared.joints_collapsed = !cx.shared.joints_collapsed,
            Message::DismissJointIntro => Self::dismiss_joint_intro(cx),
            Message::ToggleLimits => {
                cx.shared.limits_open = !cx.shared.limits_open;
                if cx.shared.limits_open {
                    return icara::show_unfolded(crate::dialogs::LIMITS_OPEN);
                }
            }
            Message::Confirm => self.confirm(cx),
            Message::Escape => _ = self.escape_key(cx),
            Message::Select => {
                self.picker = None;
                if !self.analysis.disarm(cx.viewport) {
                    cx.request(workspace::Request::Notice(KEEPS_CHANGES.into()));
                }
            }
            Message::SetUnits(units) => self.set_units(cx, units),
            Message::DialogResized(size, framed) => self.dialog_resized(size, framed),
            Message::SectionOffset(text) => {
                let offset = self.section_offset(Self::units(&cx.read()), &text).ok();
                self.analysis.set_section_offset(text, offset);
            }
        }
        iced::Task::none()
    }

    /// Switches the units of the assembly, and of the texts being typed.
    fn set_units(&mut self, cx: &mut Cx<'_>, units: Units) {
        let changes = Self::assembly(&cx.read()).change_units(units);
        Self::commit_writes(cx, changes.into_iter().collect());
        self.follow_units(&cx.read());
    }

    /// Grounds the selected part or frees it, unless a dialog is open. A copy of a pattern says
    /// what places it.
    fn ground_selected(&self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let (Some(id), None) = (Self::selected_part(&read), Self::draft(&read)) else {
            Self::refuse_inside(cx);
            return;
        };
        if Self::assembly(&read).instance(id).is_some() {
            self.toggle_ground(cx, id);
        } else if let Some(placed_by) = self.move_blocker(&read, id) {
            cx.request(workspace::Request::Notice(placed_by));
        }
    }

    fn dismiss_joint_intro(cx: &mut Cx<'_>) {
        cx.shared.joint_intro_dismissed = true;
        let root = storage::layout::projects_root();
        if let Err(e) = workspace_kit::ui::library::dismiss_joint_intro(&root) {
            cx.request(workspace::Request::FileError(format!(
                "Saving the dismissed hint failed. {e}"
            )));
        }
    }

    /// Enter: inserts the document selected in the picker, else accepts the open dialog.
    fn confirm(&mut self, cx: &mut Cx<'_>) {
        if let Some(source) = self.chosen(&cx.read()) {
            self.insert(cx, source);
        } else if Self::draft(&cx.read()).is_some() && !self.overlay_open(&cx.read()) {
            self.accept_draft(cx);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn update_draft(&mut self, cx: &mut Cx<'_>, message: DraftMessage) -> iced::Task<Message> {
        match message {
            DraftMessage::Accept => self.accept_draft(cx),
            DraftMessage::Cancel => self.cancel_keeping(cx),
            DraftMessage::Number(number, text) => {
                self.note_typing(&cx.read(), number);
                self.type_number(cx, number, text);
            }
            DraftMessage::Suggest(number, suggestion) => {
                self.accept_suggestion(cx, number, suggestion);
                // A click on a suggestion ends the typing, as a click beside the field does.
                return iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
            }
            DraftMessage::Names(number, before) => {
                self.params.names = before.map(|before| (number, before));
            }
            DraftMessage::PutName(number, name) => {
                self.params.names = None;
                let put = icara::type_in_place(move |text, selection| {
                    workspace_kit::parameters::put_name(text, selection, &name)
                });
                return iced::advanced::widget::operate(put)
                    .map(move |text| Message::Draft(DraftMessage::Number(number, text)));
            }
            DraftMessage::NumberFocused(number) => {
                self.params.names = None;
                if self.params.typing != Some(number) {
                    self.params.typing = None;
                }
                self.focused_number = Some(number);
                self.number_target = Some(number);
                self.override_target = None;
                self.typed_number = self.typed_number.filter(|n| *n == number);
            }
            DraftMessage::NumberBlurred(number) => {
                self.params.names = None;
                if self.focused_number == Some(number) {
                    self.focused_number = None;
                }
                self.typed_number = self.typed_number.filter(|n| *n != number);
                self.apply_typed_numbers(cx);
            }
            DraftMessage::Submit => {
                if self.typed_number.take().is_some() {
                    self.focused_number = None;
                    return iced::advanced::widget::operate(
                        iced::advanced::widget::operation::focusable::unfocus(),
                    );
                }
                self.accept_draft(cx);
            }
            DraftMessage::EditBox(number) => return self.edit_box(cx, number, None),
            DraftMessage::CommitBox => {
                self.typed_box = None;
                self.typed_number = None;
                self.apply_typed_numbers(cx);
            }
            DraftMessage::CancelBox => self.cancel_box(cx),
            DraftMessage::CancelTyping(number) => self.cancel_typing(cx, number),
            DraftMessage::TabKey(direction) => {
                let forward = direction == icara::focus::Direction::Forward;
                if let Some(task) = self.tab_in_parameter().filter(|_| forward) {
                    return task;
                }
                if !(forward && self.complete_typing(cx)) {
                    self.apply_typed_numbers(cx);
                    return self.step_ring(&cx.read(), direction);
                }
            }
            DraftMessage::RingAt(field) => self.ring_at(&cx.read(), field.as_ref()),
            DraftMessage::TypeKey(text) => return self.type_key(cx, text),
            DraftMessage::TogglePosition => {
                let new = Self::draft_instance(&cx.read()).map(|instance| instance.id);
                self.position_open = new.filter(|_| self.position_open != new);
            }
            DraftMessage::ToggleGrounded => {
                let edits = Self::tool(&cx.read()).ground_toggled();
                self.edit_draft(cx, None, edits);
            }
            DraftMessage::SetKind(kind) => self.set_joint_kind(cx, kind),
            DraftMessage::SetAxis(axis) => self.set_joint_axis(cx, axis),
            DraftMessage::ToggleFlip if Self::draft_pattern(&cx.read()).is_some() => {
                self.toggle_pattern_flip(cx);
            }
            DraftMessage::ToggleFlip => self.toggle_joint_flip(cx),
            DraftMessage::SetPatternType(ty) => self.set_pattern_type(cx, ty),
            DraftMessage::SetPatternAxis(axis) => self.set_pattern_world_axis(cx, axis),
            DraftMessage::SetPatternJoint(joint) => self.set_pattern_joint(cx, joint),
            DraftMessage::JoinPatternPart => self.join_pattern_part(cx),
            DraftMessage::RestorePlaces => self.restore_places(cx),
            DraftMessage::ActivatePattern(field) => self.toggle_pattern_field(&cx.read(), field),
            DraftMessage::ClearPattern(field) => self.clear_pattern_field(cx, field),
            DraftMessage::SetLinked(field, number) => self.set_linked_number(cx, field, number),
            DraftMessage::ToggleReverse => self.toggle_link_reverse(cx),
            DraftMessage::UseTeeth => self.use_teeth(cx),
            DraftMessage::Interlock => self.interlock_teeth(cx),
            DraftMessage::ToggleLimit(number) => self.toggle_joint_limit(cx, number),
            DraftMessage::PressGreyed(number) => return self.press_greyed(cx, number),
            DraftMessage::Activate(field) if self.field == Some(field) => {
                self.deactivate_field(&cx.read());
            }
            DraftMessage::Activate(field) => self.activate_field(&cx.read(), field),
            DraftMessage::Clear(field) => self.clear_snap(cx, field),
            DraftMessage::OtherFace(field) => self.use_other_face(cx, field),
            DraftMessage::UngroundFirst => {
                if let Some(first) = Self::grounded_first(&cx.read()) {
                    self.toggle_ground(cx, first);
                }
            }
            DraftMessage::Override(id, text) => self.type_override(cx, id, text),
            DraftMessage::OverrideFocused(id) => {
                self.typed_override = None;
                self.override_target = Some(id);
                self.focused_override = Some(id);
            }
            DraftMessage::OverrideBlurred(id) => {
                if self.focused_override == Some(id) {
                    self.focused_override = None;
                }
            }
            DraftMessage::SubmitOverride(id) => {
                if self.typed_override.take() == Some(id) {
                    return iced::advanced::widget::operate(
                        iced::advanced::widget::operation::focusable::unfocus(),
                    );
                }
                self.accept_draft(cx);
            }
            DraftMessage::ResetOverride(id) => self.reset_override(cx, id),
            DraftMessage::Explode(message) => self.update_explode(cx, message),
            DraftMessage::Position(message) => return self.update_positions(cx, message),
        }
        iced::Task::none()
    }

    /// Whether a menu or the pick list is open over the draft.
    fn overlay_open(&self, cx: &ViewCx<'_>) -> bool {
        self.menu.is_some()
            || self.params.menu.is_some()
            || cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.tools.pick_list.is_some())
    }

    /// Esc backs out one level: the pick list, an animation, a part, handle or arrow drag, the Export dialog, a menu or rename, the
    /// picker, the Measure picks and panel, the Interference panel unless a draft hides it, the Section
    /// panel, the visible parts list, the selection, the pick field, then an unchanged dialog. Only Cancel discards a
    /// changed draft, which Esc says. `false` when there was none of them.
    fn escape_key(&mut self, cx: &mut Cx<'_>) -> bool {
        if workspace_kit::pick_list::close(cx.viewport)
            || self.stop_animation(cx)
            || Self::cancel_part_drag(cx)
            || self.cancel_pattern_drag(cx)
            || self.cancel_manipulator_drag(cx)
            || self.cancel_pull(cx)
            || workspace_kit::box_select::cancel_box(cx.viewport)
        {
            return true;
        }
        if (self.export.is_some() && self.analysis.close_view_menu())
            || crate::export::ExportDialog::escape(&mut self.export)
            || self.menu.take().is_some()
            || self.params.menu.take().is_some()
            || self.params.edit.take().is_some()
            || self.params.confirm_delete.take().is_some()
            || self.renaming.take().is_some()
            || self.confirm_delete.take().is_some()
            || self.picker.take().is_some()
            || self.escape_comment(&cx.read())
            || self.analysis.escape_measure(cx.viewport)
            || (Self::draft(&cx.read()).is_none() && self.analysis.escape_interference(cx.viewport))
        {
            return true;
        }
        if self.analysis.close_section_menu()
            || self.analysis.close_view_menu()
            || self.views.close_menu()
            || self.views.cancel_rename()
        {
            return true;
        }
        match self.analysis.escape_section(cx.viewport) {
            SectionEscape::KeptChanges => {
                cx.request(workspace::Request::Notice(KEEPS_CHANGES.into()));
                return true;
            }
            SectionEscape::BackedOut => return true,
            SectionEscape::NotOpen => {}
        }
        if workspace_kit::box_select::end_box_next(cx.viewport) {
            return true;
        }
        if cx.layout.panels_shown && !cx.shared.parts_collapsed && self.parts_list.take().is_some()
        {
            return true;
        }
        let drafting = Self::draft(&cx.read());
        let parts = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                !s.view.selected_parts.is_empty() || !s.view.selected_inside.is_empty()
            });
        if drafting.is_none() && (parts || Self::selected_part(&cx.read()).is_some()) {
            Self::select_instance(&cx.read(), None);
            return true;
        }
        if self.selected_joint(&cx.read()).is_some() {
            self.selected_joint = None;
            self.hovered_joint = None;
            return true;
        }
        if self.params.selected.take().is_some() {
            self.params.shown_uses.clear();
            return true;
        }
        if std::mem::take(&mut self.explode.along_picks) {
            return true;
        }
        if self.field.is_some() {
            self.deactivate_field(&cx.read());
        } else if self.pattern_field.is_some() {
            self.deactivate_pattern_field(&cx.read());
        } else if let Some(draft) = drafting {
            if draft.draft.has_changes() {
                cx.request(workspace::Request::Notice(KEEPS_CHANGES.into()));
            } else {
                self.cancel_keeping(cx);
            }
        } else {
            return false;
        }
        true
    }

    /// Shows the manipulator on the drafted instance unless it is grounded or only its parameters show,
    /// else on the selected part while it is free to move.
    fn sync_manipulator(&self, cx: &ViewCx<'_>) {
        let rounding = Rounding::of(Self::units(cx));
        let shown = Self::draft(cx)
            .filter(|d| !d.parameters_only)
            .and_then(|_| Self::draft_instance(cx))
            .filter(|i| !i.grounded)
            .or_else(|| {
                self.free_selection(cx)
                    .filter(|_| cx.read_only.is_none() && !self.comments.open())
            })
            .map(|instance| {
                let pivot =
                    isometry(&instance.placement).rotation * self.part_middle(cx, instance.id);
                Manipulator {
                    step: instance.id,
                    placement: instance.placement,
                    pivot: pivot.into(),
                    plane: None,
                    touch_sized: true,
                }
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if shown.is_none() {
                    s.tools.manipulator_drag = None;
                    s.tools.manipulator_hover = None;
                }
                s.inbox.rounding = rounding;
                if s.inbox.manipulator != shown {
                    s.inbox.manipulator = shown;
                }
            });
    }

    /// The middle of the box around what `id` places, in the part's own coordinates, its origin while it places nothing.
    pub(crate) fn part_middle(&self, cx: &ViewCx<'_>, id: Uuid) -> Vector3<f64> {
        self.built(cx)
            .and_then(|built| {
                let occurrence = built.model.occurrences.iter().find(|o| o.id == id)?;
                let (min, max) = occurrence.source.bounding_box()?;
                Some((Vector3::from(min) + Vector3::from(max)) / 2.0)
            })
            .unwrap_or_else(Vector3::zeros)
    }

    /// The placement `moved` sets, turned about the part's middle where the manipulator sits rather than its origin.
    fn about_middle(&self, cx: &ViewCx<'_>, moved: &Moved) -> Placement {
        turned_about(
            self.part_middle(cx, moved.step),
            &moved.start,
            moved.placement,
        )
    }

    /// The selected part while presses reach it, it shows and nothing holds it.
    fn free_selection<'v>(
        &self,
        cx: &ViewCx<'v>,
    ) -> Option<&'v assembly_module::assembly::Instance> {
        let id = Self::selected_instance(cx)?;
        let shows = !Self::session(cx).hidden.contains(&id);
        (shows && self.parts_take_presses(cx) && self.move_blocker(cx, id).is_none())
            .then(|| Self::assembly(cx).instance(id))
            .flatten()
    }

    /// Moves the drafted instance where the manipulator was dragged, one draft undo step per drag.
    /// Without a draft, the first travel of the selected part's manipulator opens its Move draft.
    fn apply_manipulator_moves(&mut self, cx: &mut Cx<'_>) {
        let Some(request) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::ManipulatorMoved(moved) => Some(Ok(*moved)),
                        ViewRequest::ManipulatorDropped(id) => Some(Err(*id)),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return;
        };
        let moved = match request {
            Ok(moved) => moved,
            Err(id) => {
                if Self::draft_instance(&cx.read()).is_some_and(|instance| instance.id == id) {
                    self.drop_manipulator_drag(cx);
                }
                return;
            }
        };
        if Self::draft(&cx.read()).is_none() {
            self.open_move_from_handle(cx, moved);
            return;
        }
        let Some(instance) = Self::draft_instance(&cx.read()).cloned() else {
            return;
        };
        if instance.id != moved.step {
            return;
        }
        if moved.first {
            self.batch.end();
            self.override_target = None;
        }
        self.numbers.clear();
        let placement = self.about_middle(&cx.read(), &moved);
        self.edit_draft(cx, Some(Batch::Drag), moved_instance(&instance, placement));
    }

    /// Opens the Move draft of the dragged part once its placement leaves the stored one, the drag's placement as its opening state.
    fn open_move_from_handle(&mut self, cx: &mut Cx<'_>, moved: Moved) {
        let Some(instance) = Self::assembly(&cx.read()).instance(moved.step).cloned() else {
            return;
        };
        let placement = self.about_middle(&cx.read(), &moved);
        if instance.placement == placement {
            return;
        }
        self.open_move(cx, instance.id, false);
        if Self::draft_instance(&cx.read()).map(|i| i.id) != Some(instance.id) {
            return;
        }
        self.handle_draft = Some(instance.id);
        self.batch.join(Batch::Drag);
        self.edit_draft(cx, Some(Batch::Drag), moved_instance(&instance, placement));
    }

    /// Drops a live manipulator drag: the draft it opened closes with the part selected again, else the part returns to where the drag found it.
    fn cancel_manipulator_drag(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(start) = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_manipulator_drag)
            .flatten()
        else {
            return false;
        };
        if let Some(id) = self.handle_draft.take() {
            self.cancel_draft(cx);
            Self::select_instance(&cx.read(), Some(id));
        } else {
            let restored = Self::tool(&cx.read()).drag_taken_back(start);
            self.edit_draft(cx, Some(Batch::Drag), restored);
        }
        true
    }

    /// Takes back a drag another finger ended: the draft it opened closes with the part selected
    /// again, else only what the drag changed goes, without a step of Undo.
    fn drop_manipulator_drag(&mut self, cx: &mut Cx<'_>) {
        if let Some(id) = self.handle_draft.take() {
            self.cancel_draft(cx);
            Self::select_instance(&cx.read(), Some(id));
        } else {
            Self::commit_writes(cx, ItemTool::take_back(&mut self.batch, Batch::Drag));
            self.end_preview_hold(cx);
        }
    }

    /// Ends the drag that opened a Move draft: back at the stored placement it drops the draft and keeps the selection.
    fn end_handle_drag(&mut self, cx: &mut Cx<'_>) {
        let Some(id) = self.handle_draft else {
            return;
        };
        let dragging = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.tools.manipulator_drag.is_some());
        if dragging {
            return;
        }
        self.handle_draft = None;
        let read = cx.read();
        let (Some(drafted), Some(stored)) = (
            Self::draft_instance(&read).filter(|i| i.id == id),
            Self::assembly(&read).instance(id),
        ) else {
            return;
        };
        if drafted.placement != stored.placement {
            // The held press kept the new dialog from framing the scene beside it.
            workspace_kit::view_frame::request_fit(
                cx.viewport,
                &cx.layout,
                Some(id),
                self.dialog_height,
            );
            return;
        }
        self.cancel_draft(cx);
        Self::select_instance(&cx.read(), Some(id));
    }

    /// The free part of the view, beside or below the dialog while one is open.
    fn sync_free_frame(&self, cx: &ViewCx<'_>) {
        let insets = if Self::draft(cx).is_some()
            || self.export.is_some()
            || self.analysis.section_shown()
            || self.analysis.measuring()
            || self.analysis.interfering()
            || self.comment_sheet_shown(cx)
        {
            workspace_kit::view_frame::dialog_insets(cx.viewport, &cx.layout, self.dialog_height)
        } else {
            let insets = workspace_kit::view_frame::column_insets(cx.viewport, &cx.layout);
            Some(if self.bar_shown(cx) {
                iced::Padding {
                    bottom: workspace_kit::view_frame::bottom_with_suggestion_bar(
                        &self.layout(cx),
                        insets.bottom,
                        false,
                    ),
                    ..insets
                }
            } else {
                insets
            })
        };
        workspace_kit::view_frame::sync_free_frame(cx.viewport, &cx.layout, insets);
    }

    /// Shows the saved camera of a newly shown assembly once its view exists.
    fn restore_view(&mut self, cx: &ViewCx<'_>) {
        if !self.restore_pending
            || cx
                .viewport
                .state
                .with_plugin_state_mut(|_: &mut ModelingViewportState| ())
                .is_none()
        {
            return;
        }
        self.restore_pending = false;
        if let Some(saved) = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .and_then(|d| d.persistent_user.view)
        {
            self.sync_free_frame(cx);
            workspace_kit::view_frame::restore_view(
                cx.viewport,
                &cx.layout,
                &saved,
                self.bar_shown(cx),
            );
        }
    }

    /// Saves the camera for this user when it moved since the assembly opened.
    fn save_view(cx: &mut Cx<'_>) {
        workspace_kit::view_frame::save_view::<AssemblyModule, _>(
            cx,
            |user| user.view,
            UserChange::SetView,
        );
    }

    #[allow(clippy::too_many_lines)]
    fn toolbar_groups(&self, cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        use icara::Tool;
        let free = Self::draft(cx).is_none();
        let busy_tip = (!free).then_some(open_dialog_tip());
        let instances = Self::assembly(cx).instances();
        let placed = self
            .built(cx)
            .map_or(instances.len(), |b| instances.len() + b.copies.len());
        let selected = Self::selected_part(cx);
        let link_refusal = Self::tool(cx).link_refusal();
        let several = Self::several_selected(cx);
        let instance = selected.and_then(|id| Self::assembly(cx).instance(id));
        let grounded = instance.is_some_and(|i| i.grounded);
        let move_blocker = selected.and_then(|id| self.move_blocker(cx, id));
        let inside = Self::selected_inside(cx).map(|path| Self::inside_blocker(cx, &path));
        let moving = Self::draft(cx).is_some_and(|d| {
            !d.parameters_only
                && matches!(
                    (&d.draft.origin, &d.draft.item),
                    (DraftOrigin::Edit { .. }, DraftItem::Instance(_))
                )
        });
        let delete = self.selection_delete(cx).filter(|_| free);
        let assemble = icara::ToolGroup::new(
            "Assemble",
            vec![
                workspace_kit::box_select::select_tool(
                    free && self.picker.is_none() && !self.analysis.armed(),
                    free.then_some(Message::Select),
                    free.then_some(Message::Analysis(AnalysisMessage::BoxSelect)),
                    workspace_kit::box_select::waiting(cx.viewport),
                )
                .tip(busy_tip),
                Tool::new(
                    icara::Icon::NewPart,
                    "New part",
                    false,
                    free.then_some(Message::NewPart),
                )
                .help(Some(tool_help::NEW_PART))
                .search_names(&["new component", "create part"])
                .tip(busy_tip),
                Tool::new(
                    icara::Icon::Insert,
                    "Insert",
                    self.picker.is_some(),
                    free.then_some(Message::Picker(PickerMessage::Open(None))),
                )
                .help(Some(tool_help::INSERT))
                .key("I")
                .search_names(&["insert component", "place", "add part", "instance"])
                .tip(busy_tip),
                Tool::new(
                    icara::Icon::Joint,
                    "Joint",
                    Self::draft_joint(cx).is_some(),
                    (free && instances.len() > 1).then_some(Message::AddJoint),
                )
                .help(Some(tool_help::JOINT))
                .key("J")
                .search_names(&["mate", "constraint", "connect"])
                .tip(if free {
                    (instances.len() < 2).then_some("Insert two parts to join them")
                } else if Self::draft_joint(cx).is_some() {
                    None
                } else {
                    busy_tip
                }),
                Tool::new(
                    icara::Icon::MotionLink,
                    "Motion link",
                    Self::draft_link(cx).is_some(),
                    (free && link_refusal.is_none()).then_some(Message::AddMotionLink(None)),
                )
                .help(Some(tool_help::MOTION_LINK))
                .search_names(&[
                    "gear",
                    "rack and pinion",
                    "belt",
                    "screw",
                    "relation",
                    "couple",
                ])
                .tip(if free {
                    link_refusal.map(|refusal| refusal.message())
                } else if Self::draft_link(cx).is_some() {
                    None
                } else {
                    busy_tip.map(String::from)
                }),
                Tool::new(
                    icara::Icon::Move,
                    "Move",
                    moving,
                    (free && selected.is_some() && move_blocker.is_none()).then_some(Message::Move),
                )
                .help(Some(tool_help::MOVE))
                .key("M")
                .search_names(&["transform", "translate", "rotate"])
                .tip(match (free, selected) {
                    (false, _) if moving => None,
                    (false, _) => busy_tip.map(String::from),
                    (true, None) if several => Some("Select one part to move it".into()),
                    (true, None) => inside
                        .clone()
                        .or_else(|| Some("Select a part to move it".into())),
                    (true, Some(_)) => move_blocker.clone(),
                })
                .fit(match (free, selected, &move_blocker) {
                    (true, Some(_), None) => icara::Fit::Complete,
                    (true, None, _) => icara::Fit::Partial,
                    _ => icara::Fit::Invalid,
                }),
                Tool::new(
                    icara::Icon::Ground,
                    "Ground",
                    false,
                    (free && instance.is_some()).then_some(Message::Ground),
                )
                .help(Some(tool_help::GROUND))
                .pressed(free && grounded)
                .key("G")
                .search_names(&["fix", "anchor", "lock"])
                .tip(if !free {
                    busy_tip.map(String::from)
                } else if several {
                    Some("Select one part to ground it".into())
                } else if selected.is_none() {
                    inside.or_else(|| Some("Select a part to ground it".into()))
                } else {
                    move_blocker.clone().filter(|_| instance.is_none())
                })
                .fit(if free {
                    icara::Fit::Partial
                } else {
                    icara::Fit::Invalid
                }),
                Tool::new(
                    icara::Icon::Pattern,
                    "Pattern",
                    Self::draft_pattern(cx).is_some(),
                    (free && !instances.is_empty()).then_some(Message::AddPattern),
                )
                .help(Some(tool_help::PATTERN))
                .search_names(&["replicate", "array", "duplicate", "copies", "fasteners"])
                .tip(if free {
                    instances.is_empty().then_some("Insert a part to copy it")
                } else if Self::draft_pattern(cx).is_some() {
                    None
                } else {
                    busy_tip
                }),
                Tool::new(
                    icara::Icon::Explode,
                    "Explode",
                    Self::draft_explosion(cx).is_some(),
                    (free && self.placed_parts(cx) > 1).then_some(Message::Explode),
                )
                .help(Some(tool_help::EXPLODE))
                .search_names(&["exploded view", "take apart"])
                .tip(if Self::draft_explosion(cx).is_some() {
                    None
                } else if free {
                    (self.placed_parts(cx) < 2).then_some("Insert two parts to take them apart")
                } else {
                    busy_tip
                }),
                Tool::new(
                    icara::Icon::Delete,
                    "Delete",
                    false,
                    delete.clone().map(Message::Row),
                )
                .help(Some(tool_help::DELETE))
                .search_names(&["remove"])
                .tip(if !free {
                    busy_tip
                } else if delete.is_some() {
                    None
                } else if several {
                    Some("Select one part to delete it")
                } else {
                    Some("Select a part or a joint to delete it")
                })
                .fit(if delete.is_some() {
                    icara::Fit::Complete
                } else {
                    icara::Fit::Invalid
                })
                .gallery_only(),
            ],
        );
        let inspect = icara::ToolGroup::new(
            "Inspect",
            self.analysis
                .tools(busy_tip)
                .into_iter()
                .chain([self.analysis.interference_tool(
                    placed,
                    "Insert two parts to check them",
                    busy_tip,
                )])
                .map(|tool| tool.map(Message::Analysis))
                .chain([self.comments.tool(busy_tip).map(Message::Comment)])
                .collect(),
        );
        vec![assemble, inspect]
    }

    #[allow(clippy::too_many_lines)]
    fn layers<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        use iced::widget::container;
        let units = Self::units(cx);
        let empty = Self::assembly(cx).instances().is_empty()
            && Self::assembly(cx).parts().is_empty()
            && Self::draft(cx).is_none()
            && self.picker.is_none()
            && self.export.is_none();
        let overlays: [Option<iced::Element<'a, Message>>; 4] = [
            self.comment_card(cx),
            self.insert_picker(cx),
            self.menu_layer(cx)
                .or_else(|| self.pick_list_layer(cx))
                .or_else(|| self.parameter_menu(cx))
                .or_else(|| self.delete_dialog(cx))
                .or_else(|| self.delete_parameter_dialog(cx))
                .or_else(|| {
                    self.analysis
                        .section_menu(&Self::user(cx).sections, cx.viewport.bounds())
                        .map(|menu| menu.map(Message::Analysis))
                        .or_else(|| self.views_menu(cx))
                        .or_else(|| {
                            self.analysis.view_menu(
                                cx.viewport,
                                &cx.layout,
                                false,
                                Self::views_menu_items(cx),
                                Message::Analysis,
                            )
                        })
                }),
            workspace_kit::view_frame::drag_label(cx.viewport, units)
                .or_else(|| self.part_drag_label(cx)),
        ];
        let dialog = self.export_dialog(cx).or_else(|| {
            self.draft_dialog(cx)
                .map(|dialog| (dialog, Self::draft(cx).map(|d| d.draft.item.id())))
                .or_else(|| {
                    let text = self.analysis.section_offset_input()?;
                    let field = icara::value_field("Offset", text, units.length.suffix())
                        .on_input(Message::SectionOffset)
                        .error(self.section_offset(units, text).err());
                    self.analysis
                        .section_dialog(plane_label, field.into(), Message::Analysis)
                        .map(|dialog| (dialog, self.analysis.section_edited()))
                })
                .map(|(content, key)| {
                    workspace::Dialog::measured(content, &key, |size| {
                        Message::DialogResized(size, None)
                    })
                })
                .or_else(|| {
                    self.analysis
                        .measure_panel(units, |part| match part {
                            workspace_kit::analysis::MeasuredPart::Placed(path) => {
                                Self::inside_name(cx, path)
                            }
                            workspace_kit::analysis::MeasuredPart::Body(_) => "Part".into(),
                        })
                        .map(|panel| {
                            workspace::Dialog::measured(
                                panel.map(Message::Analysis),
                                &"measure",
                                |size| Message::DialogResized(size, None),
                            )
                        })
                })
                .or_else(|| {
                    self.analysis
                        .interference_panel(&cx.layout, units, self.view_waits(cx), |piece| {
                            Self::piece_name(cx, piece)
                        })
                        .map(|panel| {
                            let framed = self.analysis.interference_framed() == Some(true);
                            workspace::Dialog::measured(
                                panel.map(Message::Analysis),
                                &(self.analysis.interference_layout(), framed),
                                move |size| Message::DialogResized(size, Some(framed)),
                            )
                        })
                })
                .or_else(|| self.comment_sheet(cx))
        });
        let pill = |label, message| icara::pill_button(label, message);
        let exporting = self.export.is_some();
        let waiting = |side: workspace::SidePanel<'a, Message>| {
            side.each(|panel| icara::waiting_panel(panel, exporting))
        };
        Panels {
            annotations: vec![
                container(self.comment_pins(cx)).into(),
                container(self.snap_overlay(cx)).into(),
                container(self.snap_label(cx)).into(),
                container(self.lock_mark(cx)).into(),
                container(self.offset_box_layer(cx)).into(),
                container(self.pattern_box_layer(cx)).into(),
                container(workspace_kit::box_select::overlay(cx.viewport)).into(),
                container(
                    self.analysis
                        .measure_overlay(cx.viewport, units)
                        .or_else(|| self.analysis.interference_overlay(cx.viewport, units))
                        .filter(|_| !exporting)
                        .map(|overlay| overlay.map(Message::Analysis)),
                )
                .into(),
            ],
            empty_state: (empty && cx.read_only.is_none()).then(|| {
                icara::empty_state_with(
                    "Start with a new part, or insert one from this project",
                    [
                        pill("New part", Some(Message::NewPart)).into(),
                        pill("Insert", Some(Message::Picker(PickerMessage::Open(None)))).into(),
                    ],
                )
            }),
            side: [
                Some(self.parts_panel(cx).into()),
                Some(waiting(self.joints_panel(cx).into())),
                self.comments_panel(cx).map(|panel| waiting(panel.into())),
                self.views_side(cx).map(waiting),
                Some(waiting(self.parameters_side(cx))),
            ]
            .into_iter()
            .flatten()
            .collect(),
            view_controls: Some(
                workspace_kit::analysis::Analysis::view_controls(&cx.layout).map(Message::Analysis),
            ),
            dialog,
            overlays: overlays
                .into_iter()
                .map(|layer| container(layer).into())
                .collect(),
            asks: self.confirm_delete.is_some() || self.params.confirm_delete.is_some(),
            title_menu: workspace_kit::units::menu_items(units, Message::SetUnits),
            bar: self.suggestion_bar(cx),
            strip: Vec::new(),
            controls: self.slide_controls(cx),
            notice: None,
        }
    }

    /// Brings the workspace up to the latest view, giving the focus change a part drop asks for.
    #[allow(clippy::too_many_lines)]
    fn catch_up(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        self.follow_units(&cx.read());
        self.apply_waiting_overrides(cx);
        self.cancelled.take_if(|c| !c.holds(cx.project));
        self.land_export(cx);
        Self::sync_draft_numbers(cx);
        self.sync_animation(cx);
        self.sync_fit_key(&cx.read());
        self.apply_manipulator_moves(cx);
        self.end_handle_drag(cx);
        self.apply_pattern_drag(cx);
        self.drop_stale_part_drag(cx);
        let typing = self.apply_offset_drop(cx);
        self.drop_typed_offset_under_drag(&cx.read());
        self.apply_explode(cx);
        self.apply_part_drag(cx);
        cx.viewport.update(cx.view.clone());
        self.cache.retain(cx.view);
        if std::mem::take(&mut self.joined_fit) {
            let read = cx.read();
            let draft = Self::draft(&read).map(|d| d.draft.item.id());
            let moved = draft.map_or_else(Vec::new, |id| {
                self.moved_corners(&read, id, |source| source.shape.bounding_box())
            });
            if !moved.is_empty() {
                workspace_kit::view_frame::request_moved_fit(
                    cx.viewport,
                    &cx.layout,
                    draft,
                    self.dialog_height,
                    moved,
                );
            }
        }
        self.frame_history_step(cx);
        self.sync_field(cx);
        self.sync_pattern_field(cx);
        self.sync_link_field(cx);
        self.sync_joint_draft(cx);
        self.sync_explode(cx);
        self.sync_trails(cx);
        self.sync_pattern_view(&cx.read());
        self.sync_pattern_handles(&cx.read());
        self.sync_holes(&cx.read());
        self.drop_gone_selection(&cx.read());
        self.sync_export(&cx.read());
        self.sync_parts_list(&cx.read());
        self.unfold_to_selection(&cx.read());
        let placed_menu = self.bar_shown(&cx.read());
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if !s.inbox.pick_list_offered || s.inbox.placed_menu != placed_menu {
                    s.inbox.pick_list_offered = true;
                    s.inbox.placed_menu = placed_menu;
                }
            });
        self.sync_manipulator(&cx.read());
        self.sync_part_motions(&cx.read());
        let dragging = !Self::session(&cx.read()).drag.is_empty()
            || cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| {
                    s.tools.part_drag.is_some()
                        || s.tools.manipulator_drag.is_some()
                        || s.tools.value_drag.is_some()
                });
        let apart = self.sync_drawn_apart(&cx.read());
        let hold = if Self::draft(&cx.read()).is_some() {
            Some(Hold::Drafting)
        } else if dragging {
            Some(Hold::Dragging)
        } else {
            apart.then_some(Hold::Apart)
        };
        self.analysis
            .sync_interference(cx.viewport, &BTreeSet::new(), hold);
        let key = (
            Self::draft(&cx.read()).map(|d| d.draft.item.id()),
            self.analysis.section_edited(),
            self.analysis.interference_framed(),
            self.export.is_some(),
            self.comment_sheet_shown(&cx.read())
                .then(|| self.comments.card_key()),
            self.analysis.measuring(),
        );
        let framing = if key.0.is_some() || key.1.is_some() || key.2 == Some(true) || key.3 {
            Framing::Scene
        } else if key.5 {
            Framing::KeepCloseUp
        } else {
            Framing::None
        };
        self.dialog_frame
            .show(key, &cx.layout, framing, &mut self.dialog_height);
        if key.2 == Some(false) && !key.3 {
            self.dialog_frame.shows_unframed();
        }
        self.sync_free_frame(&cx.read());
        self.restore_view(&cx.read());
        let bar = self.bar_shown(&cx.read());
        let layout = self.layout(&cx.read());
        self.dialog_frame
            .request(cx.viewport, &layout, key.0, self.dialog_height, bar);
        Self::frame_inserted(&cx.read());
        Self::sync_preview_guard(cx);
        let covered = Self::draft(&cx.read()).is_some();
        let units = Self::units(&cx.read());
        let cache = &self.cache;
        let apart = Self::session(&cx.read()).exploded.is_some();
        let built = |view: &_, data| cache.built_ready(view, data);
        // A section cuts what shows, so the plane on a face goes with a part shown apart.
        let shown = |view: &_, data| {
            if apart {
                let shown = cache.shown_ready(view, data);
                shown.map(|shown| Arc::clone(shown.model()))
            } else {
                built(view, data)
            }
        };
        self.analysis
            .sync_sections::<AssemblyModule, _>(cx, covered, units, built, shown);
        let built = self.built(&cx.read());
        self.analysis
            .sync_measure(cx.viewport, |part| built.as_ref()?.placement(part));
        self.sync_densities(&cx.read());
        if self
            .renaming
            .as_ref()
            .is_some_and(|(target, _)| !Self::row_exists(&cx.read(), target))
        {
            self.renaming = None;
        }
        let selected = self.selected_joint(&cx.read());
        if selected != self.selected_joint {
            // Only a mouse leaves the row, a tap or a key keeps the joint lit.
            self.hovered_joint = None;
        }
        self.selected_joint = selected;
        let selected = Self::selected_instance(&cx.read()).filter(|_| !covered);
        self.inserted = self.inserted.filter(|id| selected == Some(*id));
        iced::Task::batch([typing, self.sync_comments(cx)])
    }

    /// Once an undo, a redo or an exploded view built, brings the parts it shows elsewhere into view when they lie under a panel, the suggestion bar or out of the view, zooming out while the parts show apart.
    fn frame_history_step(&mut self, cx: &Cx<'_>) {
        if self.history_fit.is_none() {
            return;
        }
        let read = cx.read();
        let keep_view = |keep: bool| {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.body_from_history &= keep;
                });
        };
        if Self::draft(&read).is_some() {
            self.history_fit = None;
            keep_view(false);
            return;
        }
        let Some(built) = self.built(&read) else {
            return;
        };
        if self.cache.building(self.data) {
            return;
        }
        let Some(placed) = self.history_fit.take() else {
            return;
        };
        keep_view(
            built
                .model
                .occurrences
                .iter()
                .any(crate::export::shows_body),
        );
        let moved: Vec<glam::Vec3> = built
            .model
            .occurrences
            .iter()
            .filter(|o| o.shown && !placed.contains(&(o.id, o.placement)))
            .flat_map(|o| crate::joints::box_corners(o, |source| source.shape.bounding_box()))
            .collect();
        if moved.is_empty() {
            return;
        }
        let fit = FitIfCovered {
            covers: workspace_kit::view_frame::idle_covers(
                cx.viewport,
                &self.layout(&read),
                self.bar_shown(&read),
            ),
            pan_first: true,
            focus: moved,
            zoom_out: Self::session(&read).exploded.is_some(),
            ..FitIfCovered::default()
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.fit_if_covered = Some(fit);
            });
    }

    /// Lets the framing of a new Insert draft also bring its part and the arrows moving it into
    /// the view, zooming out when they don't fit at the user's zoom.
    fn frame_inserted(cx: &ViewCx<'_>) {
        let Some(draft) = Self::draft(cx) else {
            return;
        };
        if !matches!(
            (&draft.draft.item, &draft.draft.origin),
            (DraftItem::Instance(_), DraftOrigin::New(()))
        ) {
            return;
        }
        let id = draft.draft.item.id();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if let Some(fit) = s
                    .inbox
                    .fit_if_covered
                    .as_mut()
                    .filter(|f| f.draft == Some(id))
                {
                    fit.zoom_out = true;
                    fit.arrows = true;
                }
            });
    }

    fn row_exists(cx: &ViewCx<'_>, target: &RowTarget) -> bool {
        match target {
            RowTarget::Step(id) => Self::draft_explosion(cx)
                .is_some_and(|explosion| explosion.steps.iter().any(|step| step.id == *id)),
            _ => Self::row_in(Self::assembly(cx), target),
        }
    }

    /// Whether `assembly` holds what the row `target` names.
    pub(crate) fn row_in(assembly: &Assembly, target: &RowTarget) -> bool {
        match *target {
            RowTarget::Instance(id) => assembly.instance(id).is_some(),
            RowTarget::Joint(id) => assembly.joint(id).is_some(),
            RowTarget::MotionLink(id) => assembly.motion_link(id).is_some(),
            RowTarget::Pattern(id) => assembly.pattern(id).is_some(),
            RowTarget::Copy(_) | RowTarget::Inside(_) | RowTarget::Step(_) => false,
            RowTarget::Part(data) => assembly.parts().iter().any(|p| p.data == data),
            RowTarget::Explosion(id) => assembly.explosion(id).is_some(),
        }
    }
}

impl workspace_kit::kinds::KindWorkspace for AssemblyWorkspace {
    type Module = AssemblyModule;
    const LABEL: &'static str = "Assembly";
    const DETAIL: &'static str = "Parts placed and joined together";
    const ICON: icara::Icon = icara::Icon::Assembly;

    fn open(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self::new(data, cache)
    }

    fn shared(
        kinds: &workspace_kit::kinds::Kinds,
        library: &workspace_kit::ui::library::LibraryState,
        guards: &workspace_kit::ui::recovery::PreviewGuards,
    ) -> Shared {
        Shared {
            kinds: kinds.clone(),
            joint_intro_dismissed: library.joint_intro_dismissed,
            preview_guards: guards.clone(),
            ..Shared::default()
        }
    }

    fn take_export(&mut self, now: bool) -> Option<workspace_kit::export::Job> {
        crate::export::ExportDialog::take_export(&mut self.export, now)
    }

    fn show_all_comments(shared: &mut Shared) {
        shared.comments.show_all();
    }

    fn start_in(length: LengthUnit) -> Vec<AssemblyTransaction> {
        AssemblyTransaction::start_in(length).into_iter().collect()
    }

    fn user_changes(
        user: &assembly_module::user_data::AssemblyUserData,
    ) -> Vec<assembly_module::user_data::UserChange> {
        user.changes()
    }
}

impl Workspace for AssemblyWorkspace {
    type Message = Message;
    type Shared = Shared;

    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        vec![viewport::DynamicViewportPlugin::new(
            modeling_workspace::viewport::ModelingViewportPlugin {
                data_uuid: self.data,
                cache: modeling_workspace::viewport::SharedCache(Arc::clone(&self.cache)),
                embedding: embedding.clone(),
            }
            .into(),
        )
        .expect("the modeling plugin is a viewport plugin")]
    }

    fn toolbar(&self, cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        self.toolbar_groups(cx)
    }

    fn history(&self, cx: &ViewCx<'_>) -> History<Message> {
        let draft = Self::draft(cx);
        let reopens = self
            .reopenable(cx)
            .map(|d| workspace_kit::history::cancelling(&crate::document::draft_name(cx.view, d)));
        History {
            label: "Document",
            can_undo: draft.map_or_else(
                || reopens.is_some() || cx.project.can_undo_in(cx.data),
                |d| !d.draft.history.is_empty(),
            ),
            can_redo: draft.map_or_else(
                || cx.project.can_redo_in(cx.data),
                |d| !d.draft.redo.is_empty(),
            ),
            undo_tip: draft.is_some().then_some(open_dialog_tip().into()),
            redo_tip: (draft.is_some() && cx.project.can_redo_in(cx.data))
                .then_some(open_dialog_tip().into()),
            undo_name: reopens.or_else(|| {
                draft
                    .is_none()
                    .then(|| self.history_name(cx, false))
                    .flatten()
            }),
            redo_name: draft
                .is_none()
                .then(|| self.history_name(cx, true))
                .flatten(),
            export: Some(Message::Export(ExportMessage::Open)),
            export_tip: self.export_blocker(cx),
            print: Some(Message::Export(ExportMessage::Print)),
            // Both need a body.
            print_tip: self.export_blocker(cx),
            finish: None,
            can_finish: false,
        }
    }

    fn panels<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        self.layers(cx)
    }

    fn update(&mut self, cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        self.handle(cx, message)
    }

    fn refresh(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        self.follow_part_parameters(cx);
        let renamed = self.follow_parameters(cx);
        self.follow_edited_item(cx);
        if renamed {
            self.apply_typed_numbers(cx);
        }
        self.place_inserted(cx);
        let row = self.follow_edited_parameter(cx);
        self.open_double_clicked(cx);
        let run = self.follow_part_menu(cx);
        iced::Task::batch([row, run, self.catch_up(cx)])
    }

    fn shortcut(
        &self,
        cx: &ViewCx<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<Message> {
        use iced::keyboard::{key::Named, Key};
        let primary = icara::modifiers::primary_held(modifiers);
        let plain = !primary && !modifiers.alt() && !modifiers.shift();
        if let Some(text) = self.typed_into_number(cx, key, modifiers) {
            return Some(Message::Draft(DraftMessage::TypeKey(text)));
        }
        if let Some(message) = workspace_kit::analysis::shortcut(key, modifiers) {
            return Some(Message::Analysis(message));
        }
        match key.as_ref() {
            Key::Named(Named::Enter) => Some(Message::Confirm),
            Key::Named(Named::F2) if plain && self.views.selected() => Some(Message::Views(
                workspace_kit::views::ViewsMessage::RenameSelected,
            )),
            Key::Named(Named::Tab)
                if self.params.confirm_delete.is_none()
                    && (Self::draft(cx).is_some() || self.params.edit.is_some()) =>
            {
                icara::modifiers::tab_direction(modifiers)
                    .map(|direction| Message::Draft(DraftMessage::TabKey(direction)))
            }
            Key::Character(c)
                if !primary
                    && !modifiers.alt()
                    && workspace_kit::ui::numbers::starts_number(c)
                    && (self.typing_target(cx).is_some() || self.override_target(cx).is_some()) =>
            {
                Some(Message::Draft(DraftMessage::TypeKey(c.to_string())))
            }
            Key::Named(Named::Delete | Named::Backspace) if plain => {
                self.selection_delete(cx).map(Message::Row)
            }
            // A part selected in the view came after the parameter, which selects none.
            Key::Named(Named::F2) if plain && Self::selected_instance(cx).is_none() => {
                self.params.selected.clone().map(|name| {
                    Message::Params(workspace_kit::parameters::ParamMessage::Edit(name))
                })
            }
            Key::Character("i") if plain => Some(Message::Picker(PickerMessage::Open(None))),
            Key::Character("j") if plain => Some(Message::AddJoint),
            Key::Character("g") if plain => Some(Message::Ground),
            Key::Character("m") if plain => Some(Message::Move),
            _ => None,
        }
    }

    fn typed(&self, cx: &ViewCx<'_>) -> Vec<workspace::Typed> {
        let mut typed = workspace_kit::comments::Comments::typed(cx);
        typed.extend(self.typed_name(cx));
        typed.extend(self.views.typed(cx.view, cx.document));
        typed.extend(self.params.edit.as_ref().and_then(ParamEdit::typed));
        typed
    }

    fn facts(&self, cx: &ViewCx<'_>) -> workspace::Facts {
        self.lesson_facts(cx)
    }

    fn subscription(&self, cx: &ViewCx<'_>) -> iced::Subscription<Message> {
        let pins = if cx.shown && self.comments.unsettled() {
            iced::time::every(iced::time::Duration::from_millis(100)).map(|_| Message::Poll)
        } else {
            iced::Subscription::none()
        };
        let frames = if !cx.shown {
            iced::Subscription::none()
        } else if self.animation.is_some() {
            iced::window::frames().map(|now| Message::Animation(AnimationMessage::Frame(now)))
        } else if self.slides.playing() {
            iced::window::frames().map(|now| Message::Slide(SlideMessage::Frame(now)))
        } else if workspace_kit::view_frame::animating(cx.viewport) {
            iced::window::frames().map(|_| Message::Poll)
        } else {
            iced::Subscription::none()
        };
        iced::Subscription::batch([frames, pins])
    }

    fn pointer(
        &self,
        viewport: &viewport::Viewport,
        read: &mut dyn FnMut(viewport::gesture::Pointer<'_>),
    ) {
        workspace_kit::view_frame::pointer(viewport, read);
    }

    fn undo(&mut self, cx: &mut Cx<'_>, redo: bool) -> Option<String> {
        if self.asks() {
            return None;
        }
        self.stop_animation(cx);
        Self::cancel_part_drag(cx);
        self.cancel_pull(cx);
        self.cancel_pattern_drag(cx);
        let undone = self.undo_redo(cx, redo);
        Self::close_deleted_explosion(cx);
        undone
    }

    fn escape(&mut self, cx: &mut Cx<'_>) -> bool {
        self.escape_key(cx)
    }

    fn change_name(
        &self,
        cx: &ViewCx<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<workspace::ChangeName> {
        self.changes_name(cx, others, changes)
    }

    fn numbers_set(
        &self,
        before: &ProjectView,
        after: &ProjectView,
        data: DataId,
    ) -> Option<workspace::NumbersSet> {
        crate::numbers_set::numbers_set(before, after, data)
    }

    fn reads_only(&self, message: &Message) -> bool {
        Self::reads(message)
    }

    fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
            || self.params.menu.take().is_some()
            || self.analysis.close_section_menu()
            || self.views.close_menu()
            || self.views.cancel_rename()
    }

    fn asks(&self) -> bool {
        self.confirm_delete.is_some() || self.params.confirm_delete.is_some()
    }

    fn enter(&mut self, cx: &mut Cx<'_>) {
        if self.restore_pending {
            Self::restore_hidden(cx);
        }
        if Self::draft(&cx.read()).is_some_and(|d| d.draft.preview) {
            Self::arm_preview_guard(cx);
        }
        self.enter_parameters(cx);
    }

    fn point_changed(&mut self, cx: &mut Cx<'_>) {
        Self::restore_hidden(cx);
        // A selection the point doesn't have would take an Esc unseen.
        let read = cx.read();
        let assembly = Self::assembly(&read);
        self.params
            .selected
            .take_if(|name| assembly.parameters().iter().all(|row| row.name != *name));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view
                    .selected_parts
                    .retain(|part| assembly.instance(*part).is_some());
                s.view.selected_inside.retain(|path| {
                    path.first()
                        .is_some_and(|instance| assembly.instance(*instance).is_some())
                });
            });
    }

    fn select_object(&mut self, cx: &mut Cx<'_>, object: Option<&serde_json::Value>) -> bool {
        let found = self.select_named(&cx.read(), object);
        if let Some(notice) = Self::selection_notice(&cx.read(), object).filter(|_| found) {
            cx.request(workspace::Request::Notice(notice));
        }
        found
    }

    fn leave(&mut self, cx: &mut Cx<'_>) {
        // A tab closes after its document went, with nothing left to read or save.
        if cx.view.module_of(cx.data).is_none() {
            cx.shared.preview_guards.disarm(cx.path, cx.data);
            return;
        }
        // No blur reaches a focused field once the tab goes to the background.
        self.focused_number = None;
        self.focused_override = None;
        self.typed_number = None;
        self.params.typing = None;
        self.apply_typed_numbers(cx);
        self.stop_animation(cx);
        self.leave_parameters(cx);
        cx.shared.preview_guards.disarm(cx.path, cx.data);
        Self::save_view(cx);
        self.hovered_joint = None;
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::release_pointer);
    }

    fn has_draft(view: &ProjectView, data: DataId) -> bool {
        view.open_data_by_id::<AssemblyModule>(data)
            .is_some_and(|data| data.session_data.draft.is_some())
    }

    fn kept_draft(view: &ProjectView, data: DataId) -> Result<Option<String>, serde_json::Error> {
        view.open_data_by_id::<AssemblyModule>(data)
            .and_then(|data| {
                let parameters = data.persistent.parameters();
                Some(KeptDraft::of(&data)?.capped().with_parameters(parameters))
            })
            .map(|kept| storage::sorted_json::to_string(&kept))
            .transpose()
    }

    fn restore_draft(
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        held: bool,
        cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        let mut kept: KeptDraft = serde_json::from_value(draft)?;
        let data = view
            .open_data_by_id::<AssemblyModule>(data)
            .ok_or(RestoreError::Gone)?;
        let source = match &kept.draft.draft.item {
            DraftItem::Instance(instance) => Some(instance.source),
            DraftItem::Joint(_)
            | DraftItem::Pattern(_)
            | DraftItem::MotionLink(_)
            | DraftItem::Explosion(_) => None,
        };
        let (was, now) = (&kept.parameters, data.persistent.parameters());
        let tool = ParameterTool::new(view, data.persistent, None);
        // Before the draft is put on the item as it is now, which reads the new names already.
        for (from, to) in workspace_kit::parameters::recovered_replacements(was, now) {
            let overrides = source.is_some_and(|part| tool.overrides_read(part, &from));
            kept.draft.replace_parameter(&from, &to, overrides);
        }
        kept.reopen(&data, held, cb);
        Ok(())
    }

    fn shares_draft(view: &ProjectView, data: DataId) -> bool {
        view.open_data_by_id::<AssemblyModule>(data)
            .is_some_and(|data| {
                data.session_data.draft.is_some() || !data.session_data.drag.is_empty()
            })
    }

    fn shared_draft(view: &ProjectView, data: DataId) -> Option<serde_json::Value> {
        let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
        serde_json::to_value(OthersDraft::of(assembly.session_data)?).ok()
    }

    fn read_draft(draft: &serde_json::Value) -> Option<workspace::ReadDraft> {
        let draft = <OthersDraft as serde::Deserialize>::deserialize(draft).ok()?;
        Some(Arc::new(draft))
    }

    fn show_drafts(
        view: &ProjectView,
        data: DataId,
        drafts: &[workspace::OthersDraft],
        cb: &mut ChangeBuilder,
    ) -> Vec<(Uuid, String)> {
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
            return Vec::new();
        };
        let mut shown = std::collections::BTreeMap::new();
        let mut names = Vec::new();
        for one in drafts {
            let Some(draft) = one.draft.downcast_ref::<OthersDraft>() else {
                continue;
            };
            let Some(item) = draft.item().filter(|_| draft.fits(assembly.persistent)) else {
                continue;
            };
            names.push((one.id, what_it_does(view, &assembly, item)));
            if !one.hidden {
                shown.insert(one.id, draft.clone());
            }
        }
        if assembly.shared_data.drafts != shown {
            assembly.apply_shared(SharedChange::ShowDrafts(shown), cb);
        }
        names
    }

    #[cfg(debug_driver)]
    fn debug_message(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<Message>> {
        if name == "addparam" {
            if !cx.refuses(false) {
                self.debug_add_parameter(cx, arg);
            }
            return Some(iced::Task::none());
        }
        if name == "picklist" {
            workspace_kit::pick_list::open_at_cursor(cx.viewport);
            return Some(iced::Task::none());
        }
        let message = self.debug_assembly_message(&cx.read(), name, arg)?;
        if cx.refuses(Self::reads(&message)) {
            return Some(iced::Task::none());
        }
        Some(self.handle(cx, message))
    }

    #[cfg(debug_driver)]
    fn debug_dump(&self, cx: &ViewCx<'_>, command: &str) -> Vec<String> {
        self.debug_lines(cx, command)
    }
}

/// Whether `message` is an action that stops a playing animation, which camera moves and
/// hovers are not.
const fn stops_animation(message: &Message) -> bool {
    if let Message::Comment(comment) = message {
        return !comment.reads();
    }
    !matches!(
        message,
        Message::Poll
            | Message::Animation(_)
            | Message::Slide(_)
            | Message::Escape
            | Message::DialogResized(..)
            | Message::Row(RowMessage::HoverJoint(_))
            | Message::Views(_)
            | Message::Analysis(
                AnalysisMessage::FitView
                    | AnalysisMessage::LookAt
                    | AnalysisMessage::SetView(_)
                    | AnalysisMessage::ToggleProjection
                    | AnalysisMessage::SetOrthographic(_)
                    | AnalysisMessage::RayTraced(_)
                    | AnalysisMessage::Finish(_)
                    | AnalysisMessage::Studio(_)
                    | AnalysisMessage::Guides(_)
                    | AnalysisMessage::ToggleViewMenu
                    | AnalysisMessage::HoverViewMenu(_)
            )
    )
}

/// What the section dialog calls a plane of an assembly, which has no datums.
fn plane_label(plane: &modeling_module::section_view::SectionPlane) -> String {
    use modeling_module::section_view::SectionPlane;
    match plane {
        SectionPlane::World(plane) => format!("{plane:?} plane"),
        SectionPlane::Datum(_) | SectionPlane::Face(_) => "Face".into(),
    }
}
