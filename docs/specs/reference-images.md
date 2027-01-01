# Reference images

Status: built (`ModelingOperation::ReferenceImage`).

Scope: a photo or drawing placed on a plane of the document so the user can
trace over it in a sketch (Fusion's Canvas). Placing it on an origin plane,
datum or planar face, scaling it by calibration, moving, rotating, flipping,
opacity, how it shows in the timeline and the viewport, and the first
textured drawing of the viewport.

Builds on: drafts and the timeline (design-panel.md), plane picking and
selection fields (sketch.md), the placement manipulator (assembly.md), and
project attachments (attachments-and-step-import.md) for the image bytes.

## Decisions

1. An image is a timeline step, `ModelingOperation::ReferenceImage`. It is
   saved, synced to collaborators, undoable, renamable, hidable and rolls
   back like any step, and its position in the timeline decides which face
   it resolves against. Rejected: a per-document list of images outside the
   steps (a second ordered list beside the steps, with its own undo, rename
   and hide code), and session-only images (lost on reload, never shared).
2. The step sits on a `SketchPlane`, the same type sketches and datums use:
   an origin plane, an offset origin plane, a datum or a planar face. A face
   resolves through `face_frame` at the step's position, so the image
   follows the face when earlier steps change, exactly like a sketch on that
   face. Rejected: a world placement with a separate face constraint.
3. Scale is stored as one number, the image's width in millimeters. The
   height follows the pixel aspect ratio. Calibration is a dialog tool that
   computes a new width (and center), it is not stored. Rejected: storing
   the two calibration points and the typed distance. They would be a second
   source of truth for the scale that the Width field contradicts, and
   Fusion does not keep them either.
4. The step stores the image's pixel size next to the attachment id. The
   walk then places the image without reading or decoding its bytes, and
   only the viewport decodes. The size never changes because attachments
   are immutable.
5. Decoding and the GPU texture live in the viewport's render pipeline,
   cached by attachment id, the way `MeshBuffers` are cached by mesh id. A
   texture is decoded and uploaded once, when its attachment first appears
   in a frame, and kept while any open document shows the image (the app
   tells the view which files those are), so switching tabs, hiding an
   image and rolling back never decode it again. The decoding itself runs
   away from the drawing thread (see Rendering). Rejected: decoding in a
   compute graph node, whose first output computes where it is asked, which
   is the one that takes long here, and which would keep the decoded image
   in each tab, and `Attachment::memo`, since the texture size depends on the device and a
   draft's picked file is no attachment yet. The pictures an assistant asks for share the
   decoding but not the texture, so `KeptImages` keeps what they decoded, at most 128 MiB
   for all projects.
6. Moving and rotating reuse the placement manipulator in a planar mode:
   arrows along the image's X and Y, the ring about the plane normal, and a
   center square that drags within the plane. Rejected: corner scale
   handles, since Width and calibration cover scaling and free scaling
   by eye fights calibration.
7. Decoding uses the `image` crate already in the tree (0.25, used for
   thumbnails), with its `jpeg` feature enabled next to `png`. That adds
   `zune-jpeg` and `zune-core` (MIT, Apache-2.0 or Zlib, all allowed by
   `deny.toml`).
8. The picked file becomes an attachment when the draft is accepted:
   `ChangeBuilder::add_attachment` goes into the commit that creates the
   step, so the file and the step arrive in one log entry, a cancelled draft
   stores nothing, and the attachment adds no undo step of its own. Until
   then the draft's bytes ride in `Inbox::picked_image`,
   which the renderer reads for an image the project does not hold.
   Rejected: adding the attachment when the file is picked, which logs an
   entry of its own for every pick, also for cancelled drafts.

## Data (in `modeling-module`)

```rust
pub struct ReferenceImage {
    /// Content hash of the image file in the project's attachments.
    pub image: AttachmentId,
    /// Width and height of the image in pixels.
    pub pixels: [u32; 2],
    pub plane: SketchPlane,
    /// Center of the image in the plane's frame, in millimeters.
    pub center: [f64; 2],
    /// Turn from the plane's X axis toward its Y axis.
    pub rotation_deg: f64,
    /// Width in millimeters, the height follows from `pixels`.
    pub width: f64,
    /// Mirrored left to right.
    pub flipped: bool,
    /// From 0 to 100, opaque at 100.
    pub opacity: f64,
}

pub enum ReferenceImageChange {
    SetPlane(Box<SketchPlane>),
    /// Center and rotation together, as builds before module version 73 wrote.
    SetPlacement { center: [f64; 2], rotation_deg: f64 },
    /// The numbers one manipulator drag step or typed value moved.
    MoveNumbers(MovedImage),
    SetWidth(f64),
    SetFlipped(bool),
    SetOpacity(f64),
}
```

`AttachmentId` is `project::AttachmentId`, the BLAKE3 hash of the file. One flip
is enough: flipping top to bottom is a left to right flip turned by 180
degrees.

Numbers (`modeling_module::number::Number`): `X` and `Y` (the center,
reused), and three new ones, `Rotation` (degrees, any value, unlike
`Angle` which refuses 0), `Width` (millimeters) and `Opacity` (a plain
number from 0 to 100, with a new unitless `Unit::Percent` that shows `%`).
All of them take expressions and parameters
the way every other step number does: the operation's fields hold the last
value, like `MoveBody::placement` or `DatumPlane::offset`, a typed expression
is stored in `Step::expressions` under `Input::Number(..)`, and
`PersistentData::resolved` writes its value into the operation before the
walk. `Number::of`, `get`, `set`, `accepts` and `hint` cover the five
inputs, so the dialog, the parameter uses and repairs work unchanged.

The walk resolves the plane like `apply_datum` does and records the image's
world corners in `BuiltModel`:

```rust
pub struct PlacedImage {
    pub image: AttachmentId,
    /// The resolved frame of the image's plane, for the manipulator and calibration.
    pub frame: ResolvedFrame,
    /// World corners in texture order: bottom left, bottom right, top right, top left.
    pub corners: [Point3<f64>; 4],
    pub opacity: f64,
}
// BuiltModel
pub images: Vec<(Uuid, PlacedImage)>,
```

`flipped` swaps the corner order, so the renderer never sees it. A plane
that no longer resolves (face gone, datum deleted) fails the step with the
existing `PlaneError`, and the image disappears until the plane is picked
again. The image adds nothing to the shape, the names or the bodies.

## Rendering (in `modeling-workspace`)

- A scene node `ReferenceImagesNode` takes the project and the built model
  and outputs `ImageDrawData`: per visible image step (not hidden in the
  session) its corners, opacity, attachment id and the attachment from
  `TrackedProjectView::attachment` (shared, not copied), so the scene
  rebuilds when a file arrives late. It feeds the render node next to the sketch overlay,
  and `SceneBoundsNode` includes the corners so Fit frames images.
- `overlay_layer/reference_images.rs` keeps the texture cache and builds one
  quad per image each frame (`ImageVertex { pos, uv, opacity }`).
  `image.wgsl` samples the texture and multiplies its alpha by the opacity,
  so transparent PNG pixels stay transparent.
- Textures: `Rgba8UnormSrgb` for an sRGB target and `Rgba8Unorm` otherwise,
  so texels reach the target unchanged. Downscaled on the CPU to the
  device's `max_texture_dimension_2d` (2048 on the WebGL2 fallback), with a
  mip chain built on the CPU so zoomed out photos do not shimmer. A linear,
  clamped sampler. Nothing in this needs more than WebGL2 offers.
- Pipeline (built in `ImageRenderer::new`): camera bind group 0, a texture
  and sampler bind group 1, alpha blending, no culling (the back side shows
  the image mirrored), depth test against the model with the same bias
  toward the camera as face highlights so an image on a face does not fight
  it, and no depth write so sketch curves and later images still draw over
  it. Images are not cut by the section plane.
- Draw order: model, ground grid, images, then idle sketches and datums. In
  sketch mode: model, the dimming layer, images, then regions and curves,
  so the image stays undimmed and the sketch always reads over it.
- A file decodes on a thread of its own, on the web in a Web Worker that
  ends with it, and the view draws the quad's outline until its texture is
  there. Orbit, picks and the dialog keep working meanwhile. Files decode one after
  another, since a sheet of A0 takes up to 0.7 GB more for about a second, and as a
  progressive JPEG in color 1.2 GB. Natively an image dropped while it decodes still
  holds up the next one until it is done.
- The texture uploads in strips of up to 16 MB, one for each frame, so no frame
  waits for a large image. Each strip leaves the app's memory once it is uploaded,
  and after the last one only the texture stays.
- In a browser the largest image of 8 bits per channel takes the worker up to
  1.3 GB, one of 16 bits up to 2.1 GB and a progressive JPEG, whose passes are all
  read before its first pixel, up to 2.2 GB, below the 4 GB a program can have there. A
  device that gives the page less, such as a phone, may fail to decode it, which
  shows as any other file that can't be read, or close the page. On a page whose
  worker does not start, the page decodes the file and stands still meanwhile.
- A file whose header claims more than 200 million pixels or more than 65535 on
  a side is refused before anything decodes, since a small file can claim a size
  that takes gigabytes. Picking such a file says so in the banner and adds
  nothing. An image that is already in the Part keeps its place and its outline,
  and its dialog and its row in the Design tree show the same sentence as a warning. A sheet of A0 scanned at 300
  dots per inch stays below the limit with 139 million pixels. The pictures an
  assistant asks for stop at 100 million, since it can ask for one after the other.
- Any image below the limit decodes, also with transparency or 16 bits per channel.
- A file that fails to decode, for example a damaged one, draws only the quad's
  outline. The dialog and the row in the Design tree warn that the file can't be
  read and say why. That shows once the view tried to draw the image, so not
  for an image that was hidden all along. The step itself stays valid.

An assistant gets its pictures from the software renderer of thumbnails instead
(`crates/workspace-kit/src/ui/thumbnail/pictures.rs`), which draws the images of a
Part by the same rules, except those the person hides. What it can ask for, and how it
places an image with `edit_reference_image`, is in `mcp.md` (Model images). It
never adds, replaces or reads out a file.

## UI (in `cadara`)

Creating:
1. Toolbar Create > `Image`, next to `Datum` (both are construction aids,
   while Assemble > Insert brings in documents). It opens the file picker
   (PNG and JPEG). In the browser it uses the existing hidden file input.
2. After a pick, the app reads the file and the pixel size in its header,
   keeps the bytes for the draft, and opens an Image draft at the timeline
   cursor, named after the file (`board.jpg` becomes `board`). A file that is
   not a readable PNG or JPEG opens nothing, and the file banner says "Adding
   board.jpg failed." and why. Natively a thread reads, hashes and compresses
   the file, so the app stays usable:
   - After 0.3 s a notice at the bottom says "Reading board.jpg" with
     `Cancel`. Esc cancels it too while no dialog is open.
   - A file read while another dialog is open waits: "board.jpg is ready. It
     opens once this dialog is closed." The same holds while an earlier state
     is open in History.
   - Picking another image takes the place of the first. Closing the Part
     drops the file without a message.

   In the browser the page reads the file, which holds the page for a moment.
3. The draft's Plane field is active and the view offers origin planes,
   datums and planar faces, as for a sketch's plane. Picking one shows the
   image centered on the plane's origin, or the face's centroid, as wide as
   the scene's largest extent (100 mm in an empty document), at 50 percent
   opacity.

Dialog (draft and later edits):

```
┌ Image ────────────────────────────┐
│ Plane     [ Face of Extrude 1  ×] │
│ X                       [ 0 mm  ] │
│ Y                       [ 0 mm  ] │
│ Rotation                [ 0 deg ] │
│ Width                   [ 120 mm] │
│ Opacity                 [ 50 %  ] │
│ ( Calibrate )                     │
│ [ Flip ]                          │
├─────────────────┬─────────────────┤
│     Cancel      │     Accept      │
└─────────────────┴─────────────────┘
```

- The planar manipulator sits on the image center while the dialog is open,
  outside sketch mode. `Manipulator` gains `plane: Option<PlaneAxes>`: with
  a plane it offers the two in-plane arrows, the ring about the normal and
  the center square, which drags within the plane, and its placement shifts
  along the plane's axes. Its drags snap to 1 mm and 15 degrees, Shift drags
  freely, and they update X, Y and Rotation live. Like the insert
  placement, a drag edits the draft in one batch (one draft undo step per
  drag, and the dragged value replaces an expression of X, Y or Rotation),
  and only Accept writes to the change log. Editing an existing image opens
  the same draft, so it is one undo entry too. When the image first shows
  under the dialog, the view frames the scene, as for a new insert.
- Calibrate: a prompt asks for two points, a click on the image's plane
  places the first, a line follows the cursor, and a second click ends it.
  The manipulator hides meanwhile, and the button reads Stop calibrating. A
  Distance field then opens in the dialog, filled with the measured length,
  which is selected and has the keyboard, so typing replaces it. After a tap
  the system keyboard opens. A sheet (`ux-core.md` section 5.2) shows only the
  prompt or the Distance field and Stop calibrating meanwhile, so they never
  lie below its visible part and the image shows, and opens when it was
  collapsed. A digit
  typed after a press elsewhere goes to the field too. Enter applies it: the
  width scales by typed over measured, about the first point, so that spot
  stays where the user clicked. Enter on the length as it was filled in ends
  the calibration too and says "The image keeps its size", and on text that
  is no distance the field stays open with the reason. Esc, also in the field,
  leaves calibration without a change. Calibration edits are
  part of the draft, so Accept makes the whole dialog one undo entry.
- Accept commits the step, Cancel removes a new image and leaves no history.

Design panel: one row per image with its own glyph, an eye toggle (saved per user like sketches and datums,
`SessionData::step_visibility`), Edit, Rename, Delete, Roll back,
Reorder. Edit reopens the dialog.

Picking: images never take viewport clicks outside calibration
(`PickMode::Calibrate`), where clicks land on the image's plane. A click on
an image picks the face or region behind it, so tracing and modeling work
through the image. An image is selected from its row.

## Debug driver

- `msg image:<path>` opens an Image draft with the file at `path`, without
  the file picker.
- `msg calibrate` starts calibration, then two clicks (`move`, `press`,
  `release`), then `msg value:distance=<mm>` or the digits as `key` lines,
  and `key Enter`.
- `msg flip`, `msg value:width=<mm>`, `msg value:opacity=<percent>`,
  `msg value:x=`, `msg value:y=`, `msg value:rotation=`, and
  `msg field:plane`.
- `dump` logs each image's step, corners and opacity, and the calibration's
  points and measured distance.

## Out of scope

- Selecting or dragging an image by clicking it in the view.
- Images of inserted documents in an assembly (they stay in their own
  document).
- Images in STEP, STL, 3MF and OBJ exports, in document thumbnails and in
  drawings. Exports and thumbnails leave them out.
- Cropping, brightness and contrast, and a "display on top of the model"
  option.
- Formats other than PNG and JPEG, and EXIF orientation (a phone photo
  stored rotated shows rotated, the Rotation field fixes it).
- Tracing aids such as edge detection or auto-sketching from the image.
