# Named views and the render setup

Status: decided (step 37 of the foundations plan, the picks of section 8
taken on 2026-12-20). Built in step 43: the data in `crates/render-setup`,
saving and recalling in the Part and Assembly workspaces.

Scope: views a user saves under a name in a document, shares with
everyone who opens the project and recalls later, and the render setup
data of a document that holds them. Later the same data holds the
environment, lights, exposure and output of offline renders, and drawings
can reuse the views. Materials are in `materials.md`.

Builds on: the per user camera, sections and visibility
(`saved-format.md` section 6, `section-measure.md`), framing and the free
area (`framing.md`), the view cube and its `View ▾` menu (`ux-core.md`
section 4), the camera convention of the compatibility promise
(`saved-format.md` section 11).

## Before named views

- Each user has one camera per document, `PersistentUserData::view`, a
  `SavedView` (`crates/render-setup/src/saved_view.rs`):
  orbit target, yaw, pitch, roll, a distance defined at a 60 degree
  vertical lens, orthographic or not, the logical size of the view it was
  saved in (`window`) and whether it was a view cube face view
  (`face_view`). An Assembly has the same field
  (`crates/assembly-module/src/user_data.rs`).
- Per user too: the sections (`SectionView`,
  `crates/modeling-module/src/section_view.rs`), the steps shown or
  hidden and the hidden parts of a Part, the hidden instances of an
  Assembly. All of it is written as `UserState` entries, never undone.
- The view draws at a fixed 35 degree vertical lens
  (`FOV` in `crates/modeling-workspace/src/viewport/camera.rs`), the saved
  distance is converted from 60 degrees (`SAVED_FOV`).

## 1. What the user sees

### Saving

- The `View ▾` menu under the view cube has `Save view`. It saves what the
  user sees now as "View 1" (then 2 and on) and opens its name for typing
  in the Views panel, opening the drawer on Compact and Phone and scrolling
  a long list to its row so the name shows. Esc ends the typing and leaves
  the drawer open. A number is not taken again after its view is deleted or
  renamed, only Undo of a save frees it. Two users saving offline may take
  the same number (Two users below).
- A view holds the camera (where it looks from, the projection, the lens),
  the shape and free area of the view it was saved in, which steps and
  parts or instances show, the sections that cut, and in an Assembly the
  exploded view shown and how far apart (`assembly.md` section 12). The view
  names the exploded view, so editing its steps changes what the view shows.
  The open Explode dialog counts as all its steps, and a view saved there
  before the exploded view was ever accepted shows the parts together.
  While the Section panel is open, that is the section as the panel has it,
  before Accept, for `Update to this view` too.
- Saving is a change of the document: one undo step, "Undo saving View 1".

### The Views panel

- A panel `Views` in the left column, before Parameters, lists an
  Assembly's exploded views (`assembly.md` section 12), the user's sections
  (`section-measure.md`) and below them the document's views. It shows once
  there is one of them and folds as in `ux-core.md` section 5.1.

```
 Views
   Section 1
   Front assembly
   Hinge detail
   Print bed
```

- A click on a row recalls the view. A double click or F2 renames it.
- Holding another row opens its menu and saves the name being typed.
  Scrolling the list leaves the name open for typing.
- The row menu: `Recall`, `Update to this view`, `Rename`, `Delete`.
  `Update to this view` saves what the user sees now into the view.
  Update, rename and delete are each one undo step ("Undo updating Front
  assembly").
- The panel is the only list of the views: the `View ▾` menu doesn't grow
  with them. A recall from the drawer closes it, so the view shows, two
  taps on Phone.
- A name too long for its row ends in an ellipsis, and its tip shows it
  whole.

### Recalling

- Recalling sets the user's own view to the view's: the camera animates
  to it, the projection and the steps and parts shown become the view's,
  and the view's sections cut.
- It changes only the user's own state of the document, written as
  `UserState` like a camera move, a section or an eye: never in undo,
  never seen by other users.
- It never changes the model, the timeline position, materials, the
  selection beyond picks a hiding drops, an open dialog, other users'
  views, or the named view itself. After a recall the user's own orbits,
  eyes and sections change nothing of the view until `Update to this
  view`.
- Sections: every section of the view is put in the user's list as a
  section of its own, under an id derived from the view's id and the
  section's id (a UUID v5 of the two), and shown with the view's plane and
  offset. Every other section of the user, also the one a view section was
  saved from, is hidden, never deleted or changed.
  Recalling the view again resets these copies to the view's, so recalls
  never pile up sections.
- A view saved or updated while such copies show stores the sections they
  copy, with their own names and ids and the offset the copy has now, also
  when another user updated the view meanwhile, the user's own section was
  deleted or changed, or the copies are of another view. So recalling and
  updating a view over and over adds no section either. Only a section
  shown beside a copy of it counts as one more section of the view.
- A copy is named after the view, so its row never repeats the name of
  the section it was saved from: one section of the view `Cut` shows as
  `Cut`, several as `Cut (Section 1)` and `Cut (Section 2)`, after the
  view and the section's own name.
- An exploded view of the view shows as far apart as it was saved, and a
  view saved together puts the parts together. An open dialog keeps the
  parts as they show, Interference closes when the parts go apart, and the
  slider and Play go on from there. When the exploded view was deleted the
  parts show together and a notice says so.
- Hidden parts are found again after a reorder as the eye is
  (`design-panel.md` Parts panel), parts and instances that no longer
  exist are ignored, and a section whose plane is lost shows lost as a
  user section does.
- While a sketch is open, recalling is greyed with "Finish the sketch
  first", since sketch mode holds its own camera.
- The view follows the live design: it shows the model as it is now, not
  as it was when saved (plan open question 13). Pinning a view to a
  history point comes later (section 4).
- In History (`history.md`) the Views panel lists the views the document
  had at the shown point. Recalling one changes only the temporary view,
  and what writes a view is greyed.

### The same window and another screen shape

- A view keeps the size of the view it was saved in and its free area,
  the part of it the panels, the dialog and the suggestion bar left free.
  When the point the camera looks at was not in the middle of the free
  area, since a dialog, a sheet or a panel had panned the picture, it keeps
  where that point was too.
- Recalled in a window of the same size where that area is still free, the
  view shows the same picture at the same place, in perspective and
  orthographic.
- Where a panel or the suggestion bar covers part of that area now, the
  view keeps its size and moves to the middle of the free area. So does a
  view saved with a dialog open and recalled after it closed, since the
  suggestion bar comes back.
- Recalled on another shape (a phone held upright, a narrow window, a
  wider screen), what the saved free area showed is fitted into the free
  area now: zoomed out until it shows as much across and down, never
  zoomed in, and centered there, like the restored camera of
  `saved-format.md` section 6 and the framing of `framing.md`. The view
  direction and the projection never change. Zooming out changes the
  perspective, so it goes on until every corner of the box around the
  model that showed in the saved free area lies in the free area now: a
  model saved whole shows whole.

### Two users

- Everyone who opens the project sees the same list of views with the same
  content.
- Recalling changes only the recaller's view. Another user's eyes,
  sections and camera stay as they were.
- With view only access (`sessions.md`) every saved view can still be
  recalled. Saving, updating, renaming and deleting a view change nothing
  and show "You have view only access to this project.".
- A user's own hiding and showing after a recall stays theirs. The shared
  view changes only on an explicit `Update to this view`, a rename or a
  delete.
- Merges follow the log rules:

| Both sides did | Result | Shown in the review |
| --- | --- | --- |
| A and B each save a view | Both stay. Same names show as "Front" and "Front (2)", the "(2)" on the higher log key | No |
| A and B each save a view offline and both take "View 3" | Both stay as "View 3" and "View 3 (2)". The next save takes "View 4" on both | No |
| A and B update one view, neither having seen the other | The update with the higher log key wins whole, never a mix of the two | Yes |
| A and B rename one view | The rename with the higher log key wins | Yes |
| A renames a view, B updates it | Both land | No |
| A deletes a view B updated | The delete wins, in either key order. The review keeps it deleted or brings it back with B's content | Yes |
| A deletes a view B renamed | The delete wins, in either key order. The review keeps it deleted or brings it back under B's name | Yes |
| A and B save the first view of a document | One render setup, since its id comes from the document | No |

- An update or a rename of a deleted view leaves it deleted, so a delete
  wins whichever log key is higher. The render setup still takes the new
  content or name, so a view the review brings back holds the newest of
  both. It comes back in its old place in the list, and Undo of the choice
  deletes it again. Only a choice in the review brings a view back, and
  only one made where the view was deleted: a choice between two updates
  loses to a delete its user had not seen, which opens a new item.
- The review learns of these writes from the module's field hook
  (`saved-format.md` section 14.17): a view's content and name are fields,
  and a delete writes both, as `null`. A view both renamed and updated beside
  a delete gives two items, one per field, each settled on its own.

## 2. Data

### Module and data

| Module | Crate | Data | Owner | Version |
| --- | --- | --- | --- | --- |
| Render setup (new, `36946b0c-3443-4d5d-8558-afb3613a8cfa`, fixed by `saved-format.md` section 14.6) | `render-setup` (core layer) | one per document | the document, never its primary data | 1 |

- Created on the first saved view, and again on the first one after a merge
  that made it (`history-semantics.md` section 14), in an entry of its own scoped to the
  render setup data, which no tab's Undo reaches, the way `materials.md`
  section 2 creates the library. The `AddView` follows in the tab's entry.
  Undoing that save removes the view and keeps the data, as the plan says
  of data created on first use (plan Concept, "History, branches and
  merge"). Undo can therefore never drop another user's view saved into
  the data after it: replay skips a transaction on missing data
  (`transact` in `crates/project/src/replay.rs`).
- Its `DataId` is fixed by purpose and owner (plan step 21): the UUID
  version 5 of the root of the project's fixed ids, the document's id and
  the purpose `render setup` (`saved-format.md` section 14.6,
  `history-semantics.md` section 14), created with `EnsureData`, so two
  peers saving the first view offline create one data. Readers find it as
  the data of the Render setup module in the document's `data`.
- Shared and undoable (plan decision 36): view changes are entries scoped
  to the document's primary data, so the tab's Undo takes them, while the
  changes themselves are transactions on the render setup data.
- Nothing reads it to build: a change rebuilds, walks and meshes nothing.
- It is not an inline part and opens no tab. An Assembly lists its inline
  parts from its own `parts()` (`crates/assembly-workspace/src/inline.rs`),
  so it never sees it. The code that walks a document's `data` already
  passes over data of a module without a workspace: `has_draft`
  and `kept_draft` of the kinds (`crates/workspace-kit/src/kinds.rs`), which
  the recovery file asks, answer no for such a module,
  and `DeleteDocument` in replay removes it with the document. The debug
  `opendata` index counts it, after the primary data, and opens no tab for
  it ("This document holds no design to open.",
  `crates/cadara/src/tabs.rs`).
- The per user camera stays as it is (plan decision 36).
- An inline part has no views in this version, since it is a data of an
  Assembly's document, not a document of its own: its tab's Views
  panel lists only sections and its `View ▾` menu has no `Save view`.

### Shapes

```rust
#[derive(Default)]
pub struct RenderSetup {
    /// Every view ever saved, the deleted ones too.
    views: Vec<NamedView>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    deleted: BTreeSet<Uuid>,
    /// The highest number a default name "View N" has taken.
    #[serde(default)]
    last_number: u32,
}

pub struct NamedView {
    pub id: Uuid,
    pub name: String,
    pub content: ViewContent,
}

pub struct ViewContent {
    /// The camera in the convention of the compatibility promise.
    pub camera: SavedView,
    /// Vertical field of view in radians of a perspective camera.
    #[serde(default = "ViewContent::default_lens")]
    pub lens: f32,
    /// The free area at save time, which a recall shows again: x, y, width, height in logical
    /// pixels of `camera.window`, `None` for the whole of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<[f32; 4]>,
    /// Where the point the camera looks at shows: x, y in logical pixels of `camera.window`,
    /// `None` for the center of `frame`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<[f32; 2]>,
    /// What shows and what cuts, in the terms of the document's kind.
    pub shown: KindView,
}

/// The view state of a document kind, written and read only by the module of
/// the document's primary data through its `ViewKind`.
pub struct KindView {
    /// The module that wrote `state`.
    pub module: Uuid,
    /// That module's version when it wrote `state`.
    pub version: u32,
    /// The module's own JSON.
    pub state: KindState,
}

/// A `serde_json::Value` that hashes its text, as transaction args must hash.
/// `serde_json` keeps object keys sorted in this workspace (no
/// `preserve_order`), so equal states hash alike.
#[serde(transparent)]
pub struct KindState(pub serde_json::Value);

pub enum RenderSetupChange {
    /// `number` is the N of the default name "View N" the save took.
    /// Applying sets `last_number` to the larger of the two.
    AddView { view: NamedView, number: u32 },
    /// Replaces the whole content, so two updates never mix. Does nothing
    /// when no view has this id.
    SetContent { id: Uuid, content: ViewContent },
    /// Does nothing when no view has this id.
    Rename { id: Uuid, name: String },
    /// Removes the view. `last_number` stays.
    Delete(Uuid),
    /// Brings a deleted view back with `field`. Only a choice in the review writes it.
    Restore { id: Uuid, field: ViewField },
}

pub enum ViewField {
    Content(ViewContent),
    Name(String),
}
```

| Field | Type | Unit | Range | Default |
| --- | --- | --- | --- | --- |
| `id` | `Uuid` | | | fresh |
| `name` | `String` | | not empty | "View N" |
| `camera.target` | `[f32; 3]` | mm, document space, +Z up | | |
| `camera.yaw`, `pitch`, `roll` | `f32` | radians, as `Camera::front` turns | | |
| `camera.distance` | `f32` | mm, the perspective distance at a 60 degree vertical lens that shows as much at the target as the view did | above 0 | |
| `camera.orthographic` | `bool` | | | |
| `camera.window` | `Option<[f32; 2]>` | logical pixels | above 0 | the view's size, always set by a save |
| `camera.face_view` | `bool` | | | false |
| `lens` | `f32` | radians, vertical | above 0, below π | 35 degrees, the modeling view's lens |
| `frame` | `Option<[f32; 4]>` | logical pixels of `window` | inside `window` | the free area. `None` means the whole view |
| `aim` | `Option<[f32; 2]>` | logical pixels of `window` | | where the target shows. `None` means the center of `frame`, else of the whole view |
| `shown` | `KindView` | | written by the module of the document's primary data | as the user saw it |
| `last_number` | `u32` | | | 0, no view saved yet |
| `deleted` | `BTreeSet<Uuid>` | | ids in `views` | empty |

- A number that is not finite is refused when a view is written, since JSON
  keeps it as `null`. A file that holds a `null` there all the same opens:
  its save adds no view and its update changes nothing.
- `render-setup` knows no kind (plan decision 8). Each kind's module
  implements `ViewKind` (`crates/render-setup/src/kind.rs`): `view_state`
  writes `state` from the document's data, the user's own data of it, the
  session and the states views were ever saved with, which tell a recall's
  copies,
  `recall` gives the changes of both that apply a `state`, and `migrate_view_state`
  steps a `state` from an older `version` first, as a draft is
  (`Module::migrate_draft`). A newer `version` refuses to recall. A third
  kind implements it in its own crate and edits nothing here
  (`crates/render-setup/tests/common/mod.rs` has one).
- The two kinds of this version write the types their user data already
  uses, so a view and the user's own state read and write alike:

| Kind | `state` holds | Types |
| --- | --- | --- |
| Part (`modeling-module`) | the steps shown or hidden, the hidden parts, the sections that cut | `step_visibility: BTreeMap<Uuid, bool>`, `hidden_parts: BTreeSet<PartId>`, `sections: Vec<SectionView>` |
| Assembly (`assembly-module`) | the hidden instances, the sections that cut, the exploded view shown | `hidden: BTreeSet<Uuid>`, `sections: Vec<SectionView>`, `exploded: Option<ViewExploded>` (its id and an amount up to 1000) |

- Sections in a view are copies of the shown sections with their ids, at
  most six, as many as cut at once (`CUTTING_SECTIONS`). A recall gives
  each copy the id `section_copy_id(view, section)`, the UUID version 5 of
  the section's id in the namespace of the view's id, and the view's name
  (`<view> (<section>)` when the view holds several). Hidden steps and parts are stored the
  way the user's data stores them, found again after a reorder the same
  way.
- `SavedView` moves from `modeling-module` into `render-setup` unchanged
  (same fields, same JSON), and both kind modules use it from there, since
  the camera convention belongs to no kind.
- Numbering: a save takes `last_number + 1`. `last_number` only grows, and
  the larger of two numbers wins whichever is applied first, so two peers
  end with the same counter in either merge order. Two peers saving
  offline may both take the same number, which the "(2)" suffix shows
  apart (section 1). Undo of a save cancels its `AddView` and with it the
  number it took.
- `lens` is stored for renders. The modeling view keeps drawing at its own
  lens: a recall shows as much at the target as the saved view did, by the
  distance convention.

### Saved format and compatibility

- Additive: a new module and its data. No saved type changes: `SavedView`
  moves crates with the same JSON.
- Versions (plan decision 12): an additive change to `SavedView` raises the
  render setup's version together with both kind modules', which store it
  too. An additive change to a kind's view state raises that kind's module
  version, and its migrate step covers views as it covers drafts.
- The new module joins `every_change.rs` and the replay check.
- Part of the compatibility promise: every stored value and its meaning,
  the camera convention of `saved-format.md` section 11 and the lens in
  radians. Not part of it: the recall animation, how framing fits it on
  another screen, how the view draws.
- Additive later: a pinned history point on a view (section 4), the
  exploded state of an Assembly, and in `RenderSetup` the environment (an
  HDR image as an attachment by hash, its rotation and intensity), lights,
  a ground, exposure and tone mapping, output size, samples and file
  format, each a field with a default that changes nothing drawn today.
  Drawings may reference a view by its id.

## 3. What a view does on every change

| Change | The view |
| --- | --- |
| A step edited, the model rebuilt | Shows the new model. |
| Steps reordered | Hidden parts are found again as the eye is. |
| A hidden part disappears (deleted step, cut away) | Its entry stays and is ignored. It hides the part again if the part comes back. |
| A section's face or datum is lost | The section shows lost after a recall, as a user section does. |
| An instance removed from an Assembly | Its hidden entry stays and is ignored. |
| The document renamed or moved | Nothing, the render setup belongs to the document. |
| A document copied into another project | The copy gets its own render setup with the views that aren't deleted (`copy-to-project.md`). |
| A document duplicated | The copy gets its own render setup with copies of the views. |
| A project copied, exported or opened elsewhere | The views travel in the log. |
| Undo of a save, update, rename or delete | As any undo step of the tab. |
| Undo of a recall | Not possible: a recall is the user's own state, like a camera move. |

## 4. Pinning

- The plan's Concept says a view follows the live design unless it is
  pinned, its open question 13 picks live with pinning later, and step 43
  builds no pin. No pin in the first version (decision 4 of section 8).
- When frozen history exists (plan step 21) and an old state opens read
  only (plan step 18), `pinned` comes as an additive field of
  `ViewContent`: the history the view was saved on, per session the last
  entry taken. Recalling a pinned view opens that state read only, as the
  history view does. `Update to this view` on a pinned view asks whether
  to pin it to now or let it follow the live design.

## 5. For the renderer

Two readers with two contracts: an offline render from a stored view, and
the [live ray traced view](ray-traced-view.md), which carries the overlay
layer (plan decision 37).

### Offline render from a named view

What a renderer may rely on from a named view, read through the scene
description:

- Camera orientation, from `Camera::front` and `Camera::right`
  (`crates/modeling-workspace/src/viewport/camera.rs`), +Z up,
  right handed:
  - `front = (cos yaw cos pitch, sin yaw cos pitch, sin pitch)`, the
    direction the camera looks.
  - `right` is `(sin yaw, -cos yaw, 0)` turned about `front` by `roll`
    radians by the right hand rule (`Quat::from_axis_angle(front, roll)`):
    a positive `roll` turns `right` clockwise as seen from the eye. At yaw,
    pitch and roll 0 the camera looks along +X, `right` is -Y and `up` is
    +Z.
  - `up = normalize(right × front)`.
  - The view matrix is glam's `rh::view::look_to_mat4(eye, front, up)`:
    the camera looks down its own -Z, +X is `right`, +Y is `up`.
- Camera position: the eye is at `target - front * distance'`, where
  `distance'` is `distance` turned from a 60 degree lens to `lens`,
  `distance * tan(30°) / tan(lens / 2)` (`SAVED_FOV`, `saved_distance`
  and `set_distance` in `camera.rs`).
- Orthographic: the view height at the target equals what the perspective
  view at `distance` and a 60 degree lens shows there,
  `2 * distance * tan(30°)`, the width that height times the aspect.
- Aspect ratio: the `frame`'s, else the `window`'s. The image of a render
  covers the frame, with the target at `aim`, else at its center. Beside the
  center that is a shift of the lens, not a turn of the camera: `front` and
  the eye stay as above, and the projection moves in clip x and y.
- Units: millimeters, radians, logical pixels for `window`, `frame` and
  `aim`.
- The bodies, occurrences and their materials of the shown model, the
  sections that cut and what is hidden come from the scene description
  built with the view's `shown`.
- Promised: these values and their meaning. Not promised for an offline
  render: the near and far planes and the lens shift the modeling view
  adds to show the frame in its free area, since a render frames `frame`
  directly, and anything about light and exposure until the render setup has those
  fields.

### Live ray traced view

The live view reads the live camera from the scene description, not a
named view, and writes a depth the overlay layer draws against
(`scene::depth::DepthImage`, whose docs in `crates/scene/src/depth.rs` state
this convention). It matches the rasterizer exactly:

- Projection: `scene::View::projection_matrix` and
  `scene::Projection::matrix` (`crates/scene/src/view.rs`), which
  `Camera::projection_matrix` uses, with the
  live near, far, aspect and lens shift. Perspective is
  `perspective(fov, aspect, near, far)` of that file at the modeling lens
  `FOV`, 35 degrees (`camera.rs`). Orthographic is glam's
  `rh::proj::directx::orthographic` over a width of height times aspect,
  centered. Both are then moved by the lens shift,
  `Mat4::from_translation(lens_shift.extend(0.0)) * projection`, a shift in
  clip x and y.
- Depth: the z of that projection divided by w, from 0 at the near plane
  to 1 at the far plane, not reversed, in a `Depth32Float` target compared
  with `Less` (the depth stencil state in
  `crates/modeling-workspace/src/viewport/rendering/rasterizer.rs`).
- Which surface: per pixel the first surface the eye sees after the
  section planes clip, of the same triangles the rasterizer draws and
  picking tests: the mesh the view shows, which while a build is pending
  is the mesh it drew last (`pending-nodes.md`).
- Caps, where the eye looks into a cut solid, and the sketch slab: their
  depth sits just behind their plane, at the plane's depth plus 6 times its
  slope, the change of its depth per pixel summed over x and y (`fwidth`),
  but never behind the first kept surface behind the cap less 2 * 2.384e-7
  of its depth (`CAP_DEPTH_SLOPES` in
  `crates/modeling-workspace/src/viewport/rendering/rasterizer/faces.wgsl`
  and `LINE_DEPTH_OFFSET` in `viewport/shader.wgsl`, `section-measure.md`
  Caps), so edges on the plane draw over them.
- The overlay layer (highlights, edges, the sketch and its dimming veil,
  handles, ghosts, preview tints, reference images, datum planes and axes,
  snap markers, the grid) keeps its own inputs, takes of the scene only its
  view and clip planes, and draws over that depth as it draws over the
  rasterizer's.

## 6. Changes to other specs

- `ux-core.md` section 4: the `View ▾` menu gains `Save view`, section
  5.1: the Views panel.
- `saved-format.md`: the Render setup module, data a document holds
  beside its primary data, and the camera convention covering views.
- `section-measure.md` Sections: what a recall does to the user's
  sections.
- `document-kinds.md` section 4: a kind's core registration writes and
  applies its view state.
- `docs/debug-driver.md`: the messages below.

## 7. Acceptance

New debug messages: `msg saveview` saves the view,
`msg recallview:<name>`, `msg updateview:<name>`,
`msg renameview:<name>=<new>` and `msg deleteview:<name>` act on a view by
its name. `dump` lists the views with their content and the user's own
camera, eyes and sections.

1. `msg saveview` in a Part: the Views panel shows "View 1", `dump` shows
   one render setup data owned by the document with the view, and Undo
   reads "Undo saving View 1" and removes the view, while the render setup
   data stays.
2. Two replicas: A saves View 1, B merges it and saves View 2, A undoes
   its save. After the merge both replicas show View 2 only.
3. Save three views, delete View 3, save again: the new view is
   "View 4". Two replicas that each saved "View 4" offline end with
   `last_number` 4 on both and show "View 4" and "View 4 (2)".
4. Orbit, `msg recallview:View 1`: the user's camera equals the saved one
   (`SavedView::same_as`), and Undo does not undo the recall.
5. A view saved in a 1,440 x 900 window and recalled in a 390 x 844
   window shows the whole model it showed, inside the free area (the
   framing tests of `crates/modeling-workspace/tests/camera.rs`).
6. A view saved with Part 2 hidden and a section shown: after showing
   Part 2, moving that section and hiding it, a recall hides Part 2 and
   shows the view's section as a copy at its saved offset. The user's own
   section keeps the moved offset, hidden, and the user's other sections
   are hidden, not deleted. A second recall adds no section.
7. Two replicas with two user ids: B recalls A's view, B's eyes change,
   A's do not. A hides a part afterwards: the view still shows it until A
   updates it. Every install has a user id of its own
   (`saved-format.md` section 14.10).
8. Saving, updating, renaming and deleting a view walk and mesh nothing
   (counted as in `materials.md` acceptance 5).
9. Two replicas each update one view offline and merge: the result is one
   of the two contents whole, the same on both replicas. The same holds
   for two renames, and a delete merged with an update or a rename leaves
   no view in either key order.
10. Recall is greyed in sketch mode.
11. A view whose hidden part was deleted by a later step recalls without
    an error and hides the part again after Undo of that step.
12. Every baseline project saved before named views opens with no render
    setup data and behaves as before. The baseline `named-views`, a Part
    and an Assembly with two views each, replays alike natively and on the
    web (`crates/replay-check`).
13. The test kind of plan step 9 saves and recalls a view through its own
    registration, with no change in `render-setup`.

## 8. Decisions

Taken on 2026-12-20 with the pick of each question of the draft:

1. The `View ▾` menu offers `Save view`, and a Views panel lists and
   manages the views (1A). Lost: the menu alone with rename and delete in
   a submenu, and a folder in the Design tree like Fusion's Named Views.
   Changed on 2026-12-24: the panel holds the sections and exploded views too,
   in place of a panel for each, and the menu no longer lists the views, so
   neither the side bar nor the menu grows by a feature (issue #919).
2. A recall puts copies of the view's sections into the user's list and
   shows them, hiding the user's other sections (2A). Lost: sections that
   cut only while the view is "active" and come back on the next camera
   move.
3. Inline parts have no views, and their tab's Views panel lists only
   sections (3A).
   Lost: views per data in the Assembly's render setup.
4. Pinned views come later, after frozen history and read only history
   (4A). Lost: never pinning.
