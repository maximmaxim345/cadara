//! Reference image steps: picking the image file, its plane and its dialog's controls.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::numbers::{Field, Input, Number, Unit};
use crate::part::selection::PickField;

use modeling_module::operation::insert::Placement;
use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::{ResolvedFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_workspace::viewport::calibration::Calibration;
use modeling_workspace::viewport::manipulator::{Manipulator, PlaneAxes};
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

/// Width of a new image in a document without geometry, in millimeters.
const EMPTY_SCENE_WIDTH: f64 = 100.0;

#[derive(Debug, Clone)]
pub enum ImageMessage {
    /// Name and bytes of the image file picked in the browser.
    #[cfg(target_arch = "wasm32")]
    Picked(Option<(String, Vec<u8>)>),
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
}

/// Why a file can't be a reference image.
#[derive(Debug, thiserror::Error)]
enum ImageFileError {
    #[error("The file is not a PNG or JPEG image.")]
    Format,
    #[error("The image file can't be read. {0}")]
    Read(#[from] image::ImageError),
}

impl PartWorkspace {
    pub(crate) fn update_reference_image(&mut self, cx: &mut Cx<'_>, message: &ImageMessage) {
        match message {
            #[cfg(target_arch = "wasm32")]
            ImageMessage::Picked(picked) => {
                if let Some((name, bytes)) = picked {
                    self.add_reference_image(cx, name, bytes);
                }
            }
            ImageMessage::ToggleFlip => self.edit_draft(cx, |op| {
                if let ModelingOperation::ReferenceImage(image) = op {
                    image.flipped = !image.flipped;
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
            Self::draft(&cx.read()).and_then(|d| Self::image_frame(&cx.read(), d.step.id))
        else {
            return;
        };
        self.deactivate_field(cx);
        self.calibration = Some(CalibrationInput::default());
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Calibrate;
                s.calibration = Some(Calibration::new(frame));
            });
    }

    pub(crate) fn end_calibration(&mut self, cx: &ViewCx<'_>) {
        self.calibration = None;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.calibration = None;
                if s.pick_mode == PickMode::Calibrate {
                    s.pick_mode = PickMode::Off;
                }
            });
    }

    /// Fills the distance with the measured one once both points are clicked.
    pub(crate) fn sync_calibration(&mut self, cx: &ViewCx<'_>) {
        let drafting_image = Self::draft(cx)
            .is_some_and(|d| matches!(d.step.operation, ModelingOperation::ReferenceImage(_)));
        // Another tool took over the viewport picks.
        let view_calibrates = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.pick_mode == PickMode::Calibrate);
        if self.calibration.is_some() && !(drafting_image && view_calibrates) {
            self.end_calibration(cx);
        }
        if self
            .calibration
            .as_ref()
            .is_none_or(|c| c.distance.is_some())
        {
            return;
        }
        let measured = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.calibration.as_ref()?.measured());
        if let Some(measured) = measured {
            let text = Self::value_text(cx, Unit::Millimeter, measured);
            if let Some(calibration) = &mut self.calibration {
                calibration.distance = Some(text);
            }
        }
    }

    /// Scales the drafted image by the typed over the measured distance, about the first point.
    pub(crate) fn apply_calibration(&mut self, cx: &mut Cx<'_>) {
        let Some(typed) = self
            .calibration
            .as_ref()
            .and_then(|c| c.distance.as_deref())
            .and_then(|text| self.parse_field(&cx.read(), Field::Calibration, text))
        else {
            return;
        };
        let Some((first, measured)) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                let calibration = s.calibration.as_ref()?;
                Some((*calibration.points.first()?, calibration.measured()?))
            })
            .filter(|(_, measured)| *measured > 1e-9)
        else {
            return;
        };
        let scale = typed / measured;
        self.draft_batch = None;
        self.edit_draft(cx, |op| {
            if let ModelingOperation::ReferenceImage(image) = op {
                image.width *= scale;
                image.center = [0, 1].map(|i| {
                    let anchor = [first.x, first.y][i];
                    (image.center[i] - anchor).mul_add(scale, anchor)
                });
            }
        });
        if let Some(step) = Self::draft(&cx.read()).map(|d| d.step.id) {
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
                    .and_then(|d| Self::image_frame(cx, d.step.id))
                    .is_some())
            .then_some(Message::ReferenceImage(ImageMessage::Calibrate)),
        );
        let Some(calibration) = &self.calibration else {
            return button.into();
        };
        let body = calibration.distance.as_ref().map_or_else(
            || {
                icara::prompt_line(
                    "Click two points on the image a known distance apart.",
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
                    None,
                )
            },
        );
        iced::widget::column![body, button].spacing(4).into()
    }

    /// Asks for the image file of a new reference image.
    pub(crate) fn pick_reference_image(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if Self::draft(&cx.read()).is_some() {
            return iced::Task::none();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "jpg", "jpeg"])
                .pick_file()
            {
                self.add_reference_image_file(cx, &path);
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        iced::Task::perform(
            crate::ui::upload::pick(Some("image/png,image/jpeg")),
            |picked| Message::ReferenceImage(ImageMessage::Picked(picked)),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn add_reference_image_file(&mut self, cx: &mut Cx<'_>, path: &std::path::Path) {
        match std::fs::read(path) {
            Ok(bytes) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.add_reference_image(cx, &name, &bytes);
            }
            Err(e) => cx.request(workspace::Request::FileError(format!(
                "Opening the image failed. {}",
                crate::ui::files::LoadError::from(e)
            ))),
        }
    }

    /// Opens an Image draft of the file `name` with `bytes`, asking for its plane.
    pub(crate) fn add_reference_image(&mut self, cx: &mut Cx<'_>, name: &str, bytes: &[u8]) {
        let pixels = match image_size(bytes) {
            Ok(pixels) => pixels,
            Err(e) => {
                cx.request(workspace::Request::FileError(format!(
                    "Adding the image failed. {e}"
                )));
                return;
            }
        };
        let stem = std::path::Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Self::next_step_name(&cx.read(), "Image"));
        let image = project::AttachmentId::of(bytes);
        let stored = cx.view.attachment(image).is_some();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.picked_image = (!stored).then(|| (image, std::sync::Arc::from(bytes)));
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
        self.insert_picker = None;
        self.value_input.clear();
        let before = Self::new_step_position(&cx.read());
        let preselection = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| crate::part::selection::Preselection::of(&s, None))
            .unwrap_or_default();
        let filled = self.add_draft_step(
            cx,
            operation,
            uuid::Uuid::new_v4(),
            stem,
            before,
            &preselection,
        );
        if !filled {
            self.activate_field(cx, PickField::ImagePlane);
        }
    }

    /// The picked file of the drafted image, for storing it in the project with the step.
    pub(crate) fn picked_image_file(cx: &ViewCx<'_>) -> Option<Vec<u8>> {
        let ModelingOperation::ReferenceImage(image) = &Self::draft(cx)?.step.operation else {
            return None;
        };
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let (id, bytes) = state.picked_image.as_ref()?;
        (*id == image.image).then(|| bytes.to_vec())
    }

    /// Forgets the picked file once no draft shows it.
    pub(crate) fn sync_picked_image(cx: &ViewCx<'_>) {
        let drafted = Self::draft(cx).and_then(|d| match &d.step.operation {
            ModelingOperation::ReferenceImage(image) => Some(image.image),
            _ => None,
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.picked_image
                    .as_ref()
                    .is_some_and(|(id, _)| Some(*id) != drafted)
                {
                    s.picked_image = None;
                }
            });
    }

    /// Puts the drafted image on `plane` and stops offering planes.
    pub(crate) fn set_image_plane(&mut self, cx: &mut Cx<'_>, plane: SketchPlane) {
        self.edit_draft(cx, |op| {
            if let ModelingOperation::ReferenceImage(image) = op {
                image.plane = plane;
            }
        });
        self.deactivate_field(cx);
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
        })
    }

    /// The walked plane of image `step`, `None` while it has none.
    fn image_frame(cx: &ViewCx<'_>, step: uuid::Uuid) -> Option<ResolvedFrame> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let model = state.model.as_ref()?;
        let (_, placed) = model.0.images.iter().find(|(id, _)| *id == step)?;
        Some(placed.frame.clone())
    }

    /// The largest extent of the scene, so a new image shows at a sensible size.
    fn scene_width(cx: &ViewCx<'_>) -> f64 {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.scene_bounds)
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
    let (width, height) = reader.into_dimensions()?;
    Ok((width, height).into())
}
