//! Reference image steps: picking the image file, its plane and its dialog's controls.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::numbers::{Field, Input, Number, Unit};
use crate::toolbar::words;

use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::{ResolvedFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::placement::Placement;
use modeling_module::tool::kind::Kind;
use modeling_module::tool::reference_image::ReferenceImageSwitch;
use modeling_workspace::viewport::calibration::Calibration;
use modeling_workspace::viewport::manipulator::{Manipulator, PlaneAxes};
use modeling_workspace::viewport::reference_images::decodable;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use project::Attachment;
use std::sync::Arc;
use workspace_kit::picked_file::{Outcome, PickedFile};
#[cfg(not(target_arch = "wasm32"))]
use {
    iced::time::Instant,
    workspace_kit::picked_file::{Reading, SHOW_AFTER},
};

/// The Distance field of a calibration.
const DISTANCE_FIELD: &str = "calibration-distance";
/// Width of a new image in a document without geometry, in millimeters.
const EMPTY_SCENE_WIDTH: f64 = 100.0;

#[derive(Debug, Clone)]
pub enum ImageMessage {
    /// Name and bytes of the image file picked in the browser for the Part.
    #[cfg(target_arch = "wasm32")]
    Picked(project::DataId, Option<(String, Vec<u8>)>),
    /// Lets go of the picked file before its dialog opens.
    CancelPicked,
    ToggleFlip,
    /// Starts or stops clicking two points on the image.
    Calibrate,
    /// Scales the image so the clicked points are the typed distance apart.
    ApplyCalibration,
}

/// A calibration of the drafted image in progress.
#[derive(Debug, Clone, Default)]
pub struct CalibrationInput {
    /// Typed distance between the points, `None` until both are clicked.
    pub distance: Option<String>,
    /// The Distance field has the focus or is about to get it.
    pub focused: bool,
}

/// An image file picked for a new reference image, until its dialog opens.
pub struct PickedImage {
    name: String,
    state: PickedState,
}

enum PickedState {
    #[cfg(not(target_arch = "wasm32"))]
    Reading(Reading<PickedFile<[u32; 2]>>, Instant),
    /// Waits until no other dialog is open.
    Read(PickedFile<[u32; 2]>),
}

/// Why a file can't be a reference image.
#[derive(Debug, thiserror::Error)]
enum ImageFileError {
    #[error("The file is not a PNG or JPEG image.")]
    Format,
    #[error("{0}")]
    TooLarge(String),
    #[error("The image file can't be read. {0}")]
    Read(#[from] image::ImageError),
}

impl PartWorkspace {
    pub(crate) fn update_reference_image(&mut self, cx: &mut Cx<'_>, message: &ImageMessage) {
        match message {
            #[cfg(target_arch = "wasm32")]
            ImageMessage::Picked(data, picked) => {
                if let Some((name, bytes)) = picked.as_ref().filter(|_| *data == cx.data) {
                    let contents = Arc::new(Attachment::new(bytes.clone()));
                    let read = image_size(&contents)
                        .map(|found| PickedFile { contents, found })
                        .map_err(|e| e.to_string());
                    self.take_image(cx, name.clone(), read);
                }
            }
            ImageMessage::CancelPicked => self.picked_image = None,
            ImageMessage::ToggleFlip => self.edit_draft(cx, |op| {
                if let ModelingOperation::ReferenceImage(image) = op {
                    image.switch(ReferenceImageSwitch::Flipped(!image.flipped));
                }
            }),
            ImageMessage::Calibrate if self.calibration.is_some() => {
                self.end_calibration(&cx.read());
            }
            ImageMessage::Calibrate => self.start_calibration(cx),
            ImageMessage::ApplyCalibration => self.apply_calibration(cx),
        }
    }

    /// Offers the drafted image's plane for two clicks.
    fn start_calibration(&mut self, cx: &mut Cx<'_>) {
        let Some(frame) =
            Self::draft(&cx.read()).and_then(|d| Self::image_frame(&cx.read(), d.item.id))
        else {
            return;
        };
        self.deactivate_field(cx);
        self.calibration = Some(CalibrationInput::default());
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Calibrate;
                s.tools.calibration = Some(Calibration::new(frame));
            });
    }

    pub(crate) fn end_calibration(&mut self, cx: &ViewCx<'_>) {
        self.calibration = None;
        if self.params.typing == Some(Field::Calibration) {
            self.params.typing = None;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.calibration = None;
                if s.inbox.pick_mode == PickMode::Calibrate {
                    s.inbox.pick_mode = PickMode::Off;
                }
            });
    }

    /// The distance of the two points clicked to calibrate.
    pub(crate) fn calibration_measured(cx: &ViewCx<'_>) -> Option<f64> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        state.tools.calibration.as_ref()?.measured()
    }

    /// Opens the Distance field with the measured distance selected once both points are clicked.
    pub(crate) fn sync_calibration(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let drafting_image = Self::draft(&cx.read())
            .is_some_and(|d| matches!(d.item.operation, ModelingOperation::ReferenceImage(_)));
        // Another tool took over the viewport picks.
        let view_calibrates = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.inbox.pick_mode == PickMode::Calibrate);
        if self.calibration.is_some() && !(drafting_image && view_calibrates) {
            self.end_calibration(&cx.read());
        }
        if self
            .calibration
            .as_ref()
            .is_none_or(|c| c.distance.is_some())
        {
            return iced::Task::none();
        }
        let Some(measured) = Self::calibration_measured(&cx.read()) else {
            return iced::Task::none();
        };
        self.calibration = Some(CalibrationInput {
            distance: Some(Self::value_text(&cx.read(), Unit::Millimeter, measured)),
            focused: true,
        });
        cx.request(workspace::Request::ShowDialogInputs);
        icara::system_keyboard::focus(DISTANCE_FIELD)
            .chain(iced::widget::operation::select_all(DISTANCE_FIELD))
    }

    /// A digit no field takes while the points are a distance apart: replaces that distance or
    /// adds to what is typed into it, `None` while no distance shows.
    pub(crate) fn type_calibration(
        &mut self,
        cx: &mut Cx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        let calibration = self.calibration.as_mut()?;
        let distance = calibration.distance.as_deref()?;
        let typed = if self.params.typing == Some(Field::Calibration) {
            format!("{distance}{text}")
        } else {
            text.to_string()
        };
        calibration.focused = true;
        self.update_number_text(cx, Field::Calibration, typed);
        cx.request(workspace::Request::ShowDialogInputs);
        Some(
            icara::system_keyboard::focus(DISTANCE_FIELD)
                .chain(iced::widget::operation::move_cursor_to_end(DISTANCE_FIELD)),
        )
    }

    /// Scales the drafted image by the typed over the measured distance, about the first point.
    /// The distance as it was filled in keeps the size, which a notice says.
    pub(crate) fn apply_calibration(&mut self, cx: &mut Cx<'_>) {
        let Some((text, typed)) = self
            .calibration
            .as_ref()
            .and_then(|c| c.distance.clone())
            .and_then(|text| {
                let typed = self.parse_field(&cx.read(), Field::Calibration, &text)?;
                Some((text, typed))
            })
        else {
            return;
        };
        let Some((first, measured)) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                let calibration = s.tools.calibration.as_ref()?;
                Some((*calibration.points.first()?, calibration.measured()?))
            })
            .filter(|(_, measured)| *measured > 1e-9)
        else {
            return;
        };
        if text == Self::value_text(&cx.read(), Unit::Millimeter, measured) {
            self.end_calibration(&cx.read());
            self.notify("The image keeps its size".into());
            return;
        }
        let scale = typed / measured;
        self.dialog.batch.end();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::ReferenceImage(image) = op {
                image.scale_about([first.x, first.y], scale);
            }
        });
        if let Some(step) = Self::draft(&cx.read()).map(|d| d.item.id) {
            for number in [Number::Width, Number::X, Number::Y] {
                Self::set_step_expression(cx, step, Input::Number(number), None);
            }
        }
        self.load_numbers();
        self.end_calibration(&cx.read());
    }

    /// The Calibrate button, with the clicked distance once both points are picked.
    pub(crate) fn calibration_controls<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> iced::Element<'a, Message> {
        let button = icara::pill_button(
            if self.calibration.is_some() {
                "Stop calibrating"
            } else {
                "Calibrate"
            },
            (self.calibration.is_some()
                || Self::draft(cx)
                    .and_then(|d| Self::image_frame(cx, d.item.id))
                    .is_some())
            .then_some(Message::ReferenceImage(ImageMessage::Calibrate)),
        );
        let Some(calibration) = &self.calibration else {
            return button.into();
        };
        let body = calibration.distance.as_ref().map_or_else(
            || {
                icara::prompt_line(
                    icara::pointer::tap_word(
                        "Click two points on the image a known distance apart.",
                    ),
                    false,
                )
                .into()
            },
            |text| {
                self.number_field(
                    cx,
                    Field::Calibration,
                    "Distance",
                    text.as_str(),
                    Some(Message::ReferenceImage(ImageMessage::ApplyCalibration)),
                    Some(DISTANCE_FIELD.into()),
                )
            },
        );
        iced::widget::column![body, button].spacing(4).into()
    }

    /// Asks for the image file of a new reference image.
    pub(crate) fn pick_reference_image(&mut self, cx: &Cx<'_>) -> iced::Task<Message> {
        if Self::draft(&cx.read()).is_some() {
            return iced::Task::none();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "jpg", "jpeg", "PNG", "JPG", "JPEG"])
                .pick_file()
            {
                self.read_reference_image(&path);
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let data = cx.data;
            iced::Task::perform(
                workspace_kit::ui::upload::pick(Some("image/png,image/jpeg")),
                move |picked| Message::ReferenceImage(ImageMessage::Picked(data, picked)),
            )
        }
    }

    /// Reads the image file at `path` for a new reference image, in place of one still read.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_reference_image(&mut self, path: &std::path::Path) {
        let name = path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let reading = Reading::start(path.to_path_buf(), |file, _| {
            Some(image_size(file).map_err(|e| e.to_string()))
        });
        self.picked_image = Some(PickedImage {
            name,
            state: PickedState::Reading(reading, Instant::now()),
        });
    }

    /// Opens the dialog of a picked image once its file is read and no other dialog is open.
    pub(crate) fn poll_picked_image(&mut self, cx: &mut Cx<'_>) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(PickedImage {
            name,
            state: PickedState::Reading(reading, _),
        }) = &self.picked_image
        {
            if let Some(read) = reading.take_outcome() {
                let name = name.clone();
                self.take_image(cx, name, read);
            }
        }
        let free = cx.read_only.is_none() && Self::draft(&cx.read()).is_none();
        let ready = self
            .picked_image
            .take_if(|picked| free && matches!(picked.state, PickedState::Read(_)));
        if let Some(PickedImage {
            name,
            state: PickedState::Read(file),
        }) = ready
        {
            self.add_reference_image(cx, &name, file);
        }
    }

    fn take_image(&mut self, cx: &mut Cx<'_>, name: String, read: Outcome<[u32; 2]>) {
        self.picked_image = None;
        match read {
            Ok(file) => {
                self.picked_image = Some(PickedImage {
                    name,
                    state: PickedState::Read(file),
                });
            }
            Err(e) => cx.request(workspace::Request::FileError(format!(
                "Adding {name} failed. {e}"
            ))),
        }
    }

    /// What the page tells of a picked image before its dialog opens.
    pub(crate) fn picked_image_notice(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<workspace::Notice<Message>> {
        let PickedImage { name, state } = self.picked_image.as_ref()?;
        let text = match state {
            #[cfg(not(target_arch = "wasm32"))]
            PickedState::Reading(_, since) if since.elapsed() < SHOW_AFTER => return None,
            #[cfg(not(target_arch = "wasm32"))]
            PickedState::Reading(..) => format!("Reading {name}"),
            PickedState::Read(_) => match cx.read_only {
                Some(why) if *why == workspace::ReadOnly::HISTORY => {
                    format!("{name} is ready. It opens once you leave History.")
                }
                Some(why) => format!("{name} is ready. {}", why.text),
                None => format!("{name} is ready. It opens once this dialog is closed."),
            },
        };
        Some(workspace::Notice {
            text,
            buttons: vec![(
                "Cancel",
                Message::ReferenceImage(ImageMessage::CancelPicked),
            )],
        })
    }

    /// Opens an Image draft of the file `name`, asking for its plane.
    fn add_reference_image(&mut self, cx: &mut Cx<'_>, name: &str, file: PickedFile<[u32; 2]>) {
        let PickedFile {
            contents,
            found: pixels,
        } = file;
        cx.request(workspace::Request::FileOpened);
        let stem = std::path::Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Self::next_step_name(&cx.read(), "Image"));
        let image = contents.id();
        let stored = cx.view.attachment(image).is_some();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.picked_image = (!stored).then_some(contents);
            });
        let operation = ModelingOperation::ReferenceImage(ReferenceImage {
            image,
            pixels,
            plane: SketchPlane::default(),
            center: [0.0, 0.0],
            rotation_deg: 0.0,
            width: Self::scene_width(&cx.read()),
            flipped: false,
            opacity: ReferenceImage::DEFAULT_OPACITY,
        });
        self.value_input.clear();
        let before = Self::new_step_position(&cx.read());
        let preselection = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| crate::selection::Preselection::of(&s, None));
        self.add_draft_step(
            cx,
            operation,
            uuid::Uuid::new_v4(),
            stem,
            before,
            &preselection,
            None,
        );
    }

    /// The picked file of the drafted image, for storing it in the project with the step.
    pub(crate) fn picked_image_file(cx: &ViewCx<'_>) -> Option<Arc<Attachment>> {
        let ModelingOperation::ReferenceImage(image) = &Self::draft(cx)?.item.operation else {
            return None;
        };
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let picked = state.inbox.picked_image.as_ref()?;
        (picked.id() == image.image).then(|| Arc::clone(picked))
    }

    /// Forgets the picked file once no draft shows it.
    pub(crate) fn sync_picked_image(cx: &ViewCx<'_>) {
        let drafted = Self::draft(cx).and_then(|d| match &d.item.operation {
            ModelingOperation::ReferenceImage(image) => Some(image.image),
            _ => None,
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox
                    .picked_image
                    .as_ref()
                    .is_some_and(|picked| Some(picked.id()) != drafted)
                {
                    s.inbox.picked_image = None;
                }
            });
    }

    /// The manipulator on image `step` in its walked plane, `None` while it has none.
    pub(crate) fn image_manipulator(
        cx: &ViewCx<'_>,
        step: uuid::Uuid,
        image: &ReferenceImage,
    ) -> Option<Manipulator> {
        let frame = Self::image_frame(cx, step)?;
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let axis = |v: [f64; 3]| glam::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
        Some(Manipulator {
            step,
            placement: Placement {
                translation: [image.center[0], image.center[1], 0.0],
                rotation_deg: [0.0, 0.0, image.rotation_deg],
            },
            pivot: frame.origin.into(),
            plane: Some(PlaneAxes {
                x: axis(frame.x_axis.into()),
                y: axis(frame.y_axis.into()),
            }),
            touch_sized: false,
        })
    }

    /// The walked plane of image `step`, `None` while it has none.
    fn image_frame(cx: &ViewCx<'_>, step: uuid::Uuid) -> Option<ResolvedFrame> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let model = state.view.model.as_ref()?;
        let (_, placed) = model.0.images.iter().find(|(id, _)| *id == step)?;
        Some(placed.frame.clone())
    }

    /// The largest extent of the scene, so a new image shows at a sensible size.
    fn scene_width(cx: &ViewCx<'_>) -> f64 {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.view.scene_bounds)
            .map(|(min, max)| f64::from((max - min).max_element()))
            .filter(|width| *width > 1e-6)
            .unwrap_or(EMPTY_SCENE_WIDTH)
    }
}

/// Width and height in pixels of a PNG or JPEG file.
fn image_size(bytes: &[u8]) -> Result<[u32; 2], ImageFileError> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(image::ImageError::IoError)?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Err(ImageFileError::Format);
    }
    let size = reader.into_dimensions()?.into();
    too_large(size).map_or(Ok(size), |why| Err(ImageFileError::TooLarge(why)))
}

/// Why the view shows only the outline of `image`, `None` when nothing keeps it from drawing it.
pub fn outline_only(
    state: Option<&ModelingViewportState>,
    image: &ReferenceImage,
) -> Option<String> {
    let unread = || state?.outbox.unread_images.reason(image.image);
    too_large(image.pixels).or_else(|| Some(words::tools_image_unreadable(&unread()?)))
}

/// Why an image of `size` pixels never shows, `None` when it does.
fn too_large(size: [u32; 2]) -> Option<String> {
    let [width, height] = size.map(|side| side.to_string());
    (!decodable(size)).then(|| words::tools_image_too_large(&width, &height))
}
