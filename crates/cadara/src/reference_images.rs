//! Reference image steps: picking the image file, its plane and its dialog's controls.

use crate::selection::PickField;
use crate::{App, Message};
use modeling_module::operation::insert::Placement;
use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::{ResolvedFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_workspace::viewport::manipulator::{Manipulator, PlaneAxes};
use modeling_workspace::viewport::state::ModelingViewportState;

/// Width of a new image in a document without geometry, in millimeters.
const EMPTY_SCENE_WIDTH: f64 = 100.0;

#[derive(Debug, Clone)]
pub enum ImageMessage {
    /// Name and bytes of the image file picked in the browser.
    #[cfg(target_arch = "wasm32")]
    Picked(Option<(String, Vec<u8>)>),
    ToggleFlip,
}

/// Why a file can't be a reference image.
#[derive(Debug, thiserror::Error)]
enum ImageFileError {
    #[error("The file is not a PNG or JPEG image.")]
    Format,
    #[error("The image file can't be read. {0}")]
    Read(#[from] image::ImageError),
}

impl App {
    pub(crate) fn update_reference_image(&mut self, message: &ImageMessage) {
        match message {
            #[cfg(target_arch = "wasm32")]
            ImageMessage::Picked(picked) => {
                if let Some((name, bytes)) = picked {
                    self.add_reference_image(name, bytes);
                }
            }
            ImageMessage::ToggleFlip => self.edit_draft(|op| {
                if let ModelingOperation::ReferenceImage(image) = op {
                    image.flipped = !image.flipped;
                }
            }),
        }
    }

    /// Asks for the image file of a new reference image.
    pub(crate) fn pick_reference_image(&mut self) -> iced::Task<Message> {
        if self.draft().is_some() {
            return iced::Task::none();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "jpg", "jpeg"])
                .pick_file()
            {
                self.add_reference_image_file(&path);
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
    pub(crate) fn add_reference_image_file(&mut self, path: &std::path::Path) {
        match std::fs::read(path) {
            Ok(bytes) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.add_reference_image(&name, &bytes);
            }
            Err(e) => self.report_file_error(format!(
                "Opening the image failed. {}",
                crate::ui::files::LoadError::from(e)
            )),
        }
    }

    /// Opens an Image draft of the file `name` with `bytes`, asking for its plane.
    pub(crate) fn add_reference_image(&mut self, name: &str, bytes: &[u8]) {
        let pixels = match image_size(bytes) {
            Ok(pixels) => pixels,
            Err(e) => {
                self.report_file_error(format!("Adding the image failed. {e}"));
                return;
            }
        };
        let stem = std::path::Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.next_step_name("Image"));
        let image = project::AttachmentId::of(bytes);
        let stored = self.project_view.attachment(image).is_some();
        self.viewport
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
            width: self.scene_width(),
            flipped: false,
            opacity: ReferenceImage::DEFAULT_OPACITY,
        });
        self.insert_picker = None;
        self.value_input.clear();
        let before = self.new_step_position();
        self.add_draft_step(
            operation,
            uuid::Uuid::new_v4(),
            stem,
            before,
            &crate::draft::Preselection::default(),
        );
        self.activate_field(PickField::ImagePlane);
    }

    /// The picked file of the drafted image, for storing it in the project with the step.
    pub(crate) fn picked_image_file(&self) -> Option<Vec<u8>> {
        let ModelingOperation::ReferenceImage(image) = &self.draft()?.step.operation else {
            return None;
        };
        let state = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let (id, bytes) = state.picked_image.as_ref()?;
        (*id == image.image).then(|| bytes.to_vec())
    }

    /// Forgets the picked file once no draft shows it.
    pub(crate) fn sync_picked_image(&self) {
        let drafted = self.draft().and_then(|d| match &d.step.operation {
            ModelingOperation::ReferenceImage(image) => Some(image.image),
            _ => None,
        });
        self.viewport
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

    /// Tells the view which image files the open documents show, so switching tabs keeps them decoded.
    pub(crate) fn sync_retained_images(&self) {
        let retained: std::collections::BTreeSet<project::AttachmentId> = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let (_, view) = self.project_of(&tab.path)?;
                modeling_workspace::inserts::design_of(view, tab.document_id)
            })
            .flat_map(modeling_module::persistent_data::PersistentData::steps)
            .filter_map(|step| match &step.operation {
                ModelingOperation::ReferenceImage(image) => Some(image.image),
                _ => None,
            })
            .collect();
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.retained_images != retained {
                    s.retained_images = retained;
                }
            });
    }

    /// Puts the drafted image on `plane` and stops offering planes.
    pub(crate) fn set_image_plane(&mut self, plane: SketchPlane) {
        self.edit_draft(|op| {
            if let ModelingOperation::ReferenceImage(image) = op {
                image.plane = plane;
            }
        });
        self.deactivate_field();
    }

    /// The manipulator on image `step` in its walked plane, `None` while it has none.
    pub(crate) fn image_manipulator(
        &self,
        step: uuid::Uuid,
        image: &ReferenceImage,
    ) -> Option<Manipulator> {
        let frame = self.image_frame(step)?;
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
    fn image_frame(&self, step: uuid::Uuid) -> Option<ResolvedFrame> {
        let state = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let model = state.model.as_ref()?;
        let (_, placed) = model.0.images.iter().find(|(id, _)| *id == step)?;
        Some(placed.frame.clone())
    }

    /// The largest extent of the scene, so a new image shows at a sensible size.
    fn scene_width(&self) -> f64 {
        self.viewport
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
