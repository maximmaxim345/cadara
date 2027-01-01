# Materials and mass

Status: decided (step 37 of the foundations plan, the open questions as
picked, by the lead with the owner's delegation on 2026-12-20). The library
of section 2 and the built in list of section 4 are built (step 38,
`crates/materials`), and so are the assignment in the Part and the rules of
section 3 (step 39, `crates/modeling-module`). The view and the thumbnails draw the
materials (step 40). The Parts panel's `Material and color…`, the Material dialog and
the mass in Measure are built (step 41), and so are the colors in 3MF and
STEP files (step 42). Bodies of an imported STEP file show the colors of
the file (section 1, Import). Each open question left in section 8 names the
step that builds it.

Scope: what a body is made of and how it looks. The material library of a
project, the built in materials, assigning a material to a body of a Part,
what happens to that assignment when the model changes, mass in Measure,
how the viewport, thumbnails and exports carry materials, and what a
renderer may rely on. Named views and the render setup of a document are in
`named-views.md`.

Builds on: body identity (`design-panel.md` Parts panel, `combine.md`,
`naming.md`), the saved format and its promise (`saved-format.md`), document
kinds and inline parts (`document-kinds.md`), Measure (`section-measure.md`),
Export (`export.md`), the scene description of plan step 13.

Why now: materials belong in the data layer before anything draws them, so
that a ray traced viewport, offline renders from saved views and modeling
inside that view can be built on top (plan decision 4).

## Today

What was there before step 37, except where a step is named:

- No color, material or density is stored anywhere.
- Every face draws in one constant blue gray
  (`crates/modeling-workspace/src/viewport/rendering/rasterizer/faces.wgsl`),
  lit from a fixed direction by the normal of its surface, which the kernel
  gives at each vertex of the mesh. A curved face shades smoothly, a face
  meeting another at an angle keeps a sharp rim, a tangent edge such as
  beside a fillet shades without a step, and a flat face is one shade. Where
  the surface has no normal, as at the tip of a cone, the triangles meeting
  there shade with the normals of their other corners, and the triangle's
  own normal takes over only right at the tip.
  A body index per vertex reaches the face shaders (`faces.wgsl`), which
  picks the section cap hatching and since step 40 the look of the body.
- Thumbnails draw on the CPU in their own copy of that color
  (`crates/workspace-kit/src/ui/thumbnail.rs`).
- STEP import and export switch colors off (`crates/occara/cpp/step.cpp`). 3MF writes geometry and names only, STL has no color.
- Measure lists volume, area and center of mass and assumes a uniform
  density (`section-measure.md`, "Bodies").
- A body has a stable identity, `BodyId` (`crates/modeling-module/src/body.rs`),
  and body names are stored by it in the Part's `PersistentData`
  (`body_names`, `crates/modeling-module/src/persistent_data.rs`), found
  again after a reorder through `PersistentData::named_as`. Materials copy
  that pattern.

## 1. What the user sees

### The Parts panel

Each body row shows its material as the fill of its cube glyph. A body
without a material keeps the outline cube of today. The tip of the row
names the material and its density.

```
 Parts
 ■ Bracket                     👁     tip: "PLA, 1.24 g/cm³"
 ■ Lid                         👁     tip: "Aluminium 6061, 2.70 g/cm³"
 □ Part 3                      👁     tip: "No material"
 ■ Pin                         👁     tip: "No material, color from gearbox.step"
```

- The row menu gains `Material and color…` after `Rename`: `Rename`, `Material and color…`,
  `Show`/`Hide`, `Isolate`, `Flat pattern` and `Export…`. It replaces the "later
  `Appearance`, `Properties`" entries of `design-panel.md`.
- `Material and color…` with several rows selected opens the dialog for all of them,
  like every tool takes the selection. On a row that is not selected it
  opens for that one alone. It is greyed while a step or sketch is open.
- The suggestion bar of a selected row offers the same as `Material and
  color` (`ux-core.md` section 3.2).
- The fill of a near black material is lightened, so the lines of the cube
  stay readable.
- In an Assembly the tip of a part's row lists the materials of its
  bodies, at most four and then "and 2 more", and where to set them: "Set
  it in Leg", or "Set them in its parts" on a placed Assembly.

### The Material dialog

A dialog like a step's: it previews while open, Accept or Enter writes, Cancel
drops what it changed. Esc closes it while nothing changed, else the dialog
stays and a notice says so, as in a step's dialog. When the project takes no
change, like a viewer's (`sessions.md`), Accept says why and the dialog stays
with what it changed. Starting another tool (a step, a sketch, Section or
Measure) writes what is valid and closes it, and so does closing the tab or
the window, or going back to the Assembly from a part edited in place
(`edit-in-place.md`). Closing the page of the web app drops what the dialog
changed, like closing a tab of the browser on any open dialog. The shell
places it like every workspace dialog.

In a sheet only one thing scrolls. Bodies, the search field and the buttons
`New material` and `Edit PLA` stay in view under the title, and below them the
sheet scrolls the whole list, `No material` first. The fields show in place of
the list, and a search lists what it finds over them again. A bottom sheet
opens at its full height. When less than one field fits below the buttons,
the controls scroll with the list or editor so the field with the caret
can still come into view.

The tool search (`ux-core.md` 5.3.1) finds it as `Material and color`, also while
nothing is selected, once the part has a body.

```
 Material and color
 Bodies    [ Bracket, Lid             ]   (pick field, bodies)
 [ Search materials…                  ]
 In this project
   ■ PLA                       1.24 g/cm³
   ■ Aluminium 6061            2.70 g/cm³
 For 3D printing
   ■ PETG                      1.27 g/cm³
   ■ ABS                       1.04 g/cm³
   …
 Built in
   ■ Acetal (POM)              1.41 g/cm³
   ■ Acrylic (PMMA)            1.19 g/cm³
   …
 ○ No material
 [ New material ]  [ Edit PLA ]
                                   [ Cancel ]  [ Accept ]
```

- Bodies is a pick field of whole bodies, seeded by the selection: Parts
  rows, or faces of bodies. With nothing selected it picks first, like
  Combine's Target. The field picks as long as the dialog is open: a click
  on a body in the view or on its Parts row adds or removes it, a box adds
  every body in it. Only the edges of the picked bodies draw selected, so
  the previewed color stays visible. Bodies of different materials mark no
  row of the list, and the dialog says "These bodies have different
  materials."
- A click on a material row chooses it for every picked body, and the
  view previews the bodies in it at once. `No material` gives them no
  material on purpose, also a body that would take one from the body it
  came from (section 3).
- While the picked bodies have no material and an imported file gives each
  of them a color (Import below), a line under `No material` says where the
  color comes from: `■ From gearbox.step   [ Use my own ]`. It says "From
  their files" for bodies of several files, and shows a cube in place of the
  swatch for bodies of several colors. `Use my own` adds "Material 1" in that
  color, the one of the first body, chooses it for the bodies and opens its
  fields, so the color becomes one like any other: it can change, get a
  density and be used for more bodies.
- "In this project" lists the project's materials that are not deleted,
  "For 3D printing" and "Built in" the app's list without those the project
  holds and has not deleted. "For 3D printing" holds what is sold as filament
  or resin, the most common first: PLA, PETG, ABS, ASA, TPU 95A, Nylon (PA12)
  and Resin (standard). A deleted material a picked body still uses lists in "In this
  project" as "PLA (deleted)". The other two sort by name, "In this project"
  with the materials added in the open dialog first, the newest on top. The
  search field filters all three by name, and "print" also finds everything
  for 3D printing. Enter in it chooses the one with the shortest name of those
  that start with the typed text, so "steel" gives Steel and "stainless"
  Stainless steel 304, and without such a name the first one found. "color" or
  "colour" finds `New material in a color of your own`, which adds a material
  like `New material` with the color picker open, as Enter does then. Where
  nothing fits, the list says "No material has this name. For a color of your
  own, press New material." The list
  opens scrolled to the material the bodies have.
- Every row shows a swatch, the name, and the density with its unit, or
  "No density" for a material without one. The unit follows the same
  rule as the Density field below.
- `Edit PLA` opens the chosen material's fields under the list, which
  shortens for them, and reads `Hide fields` while they show:

```
 Name                 [ PLA       ]
 Color            [ #E6E2D8 ] [ ■ ]
 Density              [ 1.24 g/cm³ ]
              [ g/cm³ | kg/m³ | lb/in³ ]
 For a solid part. Printed parts with infill weigh less.
 Metalness            [ 0  0 to 1 ]
 Roughness          [ 0.45 0 to 1 ]
```

  - A material that something besides the picked bodies has says so above
    the fields, since an edit changes it everywhere: "Also used by Lid and
    Leg. Duplicate it to change only the picked bodies.", with a
    `Duplicate` button that does what the row menu does. It names the
    other bodies of this part and then the other documents, past three the
    first two "and 4 others". With no body picked it only says who uses
    it.
  - A value a field does not take outlines the field, says why above the
    footer, like a step's numbers (`steps.md`, "The status block"), and
    greys Accept. The material keeps the last value the field took.
  - Density is a number with its three units as segments (plan decision
    35): g/cm³, kg/m³ and lb/in³. It opens on g/cm³ in a document in mm
    or cm, kg/m³ in m and lb/in³ in in (open question 4). Switching the
    unit shows the last valid density in the new unit, replacing any
    refused text and leaving the stored value alone. 1 g/cm³ is 1,000 kg/m³,
    and 1 lb/in³ is 0.45359237 / 0.0254³ = 27,679.904710... kg/m³, the
    factor conversions use exactly. An empty field means no density. A
    density must be above 0 and at most 50,000 kg/m³, else the field says
    so in the unit shown ("A density is above 0 and at most 50 g/cm³.",
    "… at most 50,000 kg/m³.", "… at most 1.806 lb/in³."). A text that is
    no number asks for one: "Density: Enter a number like 1.24."
  - Color takes a hex code, and the square beside it opens a color picker
    of saturation and value over a strip of hues, in sRGB as every color
    picker shows it. It is stored linear (section 2). The view previews
    each color a drag passes, and Accept writes the last one alone.
  - Metalness and Roughness are plain numbers from 0 to 1, labeled with
    their range, since they have no unit.
  - Editing a built in material that is not in the project yet copies it
    into the project first with its built in values, then edits the copy,
    so the built in list never changes.
- `New material` adds "Material 1" (then 2 and on) with no density and
  the default look of section 2 (light gray, not metal, roughness 0.3),
  chooses it for the bodies and opens its fields.
- The row menu of a project material offers `Edit`, `Duplicate` and
  `Delete`, that of a built in one `Edit` and `Duplicate`. A duplicate is
  named "PLA copy", chosen for the bodies and opened. `Delete` of a material
  no body uses waits for Accept like every change, and choosing the material
  again in the same dialog keeps it. Delete of a material that Parts name in
  their assignments asks, naming the documents: "Delete PLA? Bodies in
  Bracket and Lid use it and will have no material." After its Delete,
  Accept sets every stored assignment naming it to no material, also those
  of bodies not in the model now, in the same change.
- A name already taken by a material that is not deleted, or by one the
  built in lists show, is refused: "A material named PLA exists." Where two materials still end with one name
  (after a merge, or an Undo of a Delete after another material took the
  name), the one added with the higher log key shows "PLA (2)". Only the
  shown name changes.
- While the dialog is open, Undo undoes the last change as before, like
  Section and Measure (`steps.md`, Undo). The dialog is not kept in the
  recovery file.

### What Accept writes, and how it undoes

- Assigning is a change of the Part. Editing a definition is a change of
  the library. Both undo from the tab where they were made: Accept writes
  one entry, scoped to the Part's data, holding the assignments, the edits
  and the deletes, and the tab's Undo reads "Undo setting the material of
  Bracket" or "Undo editing PLA".
- Adding a material to the library is written as its own entry before
  it, scoped to the library's data, which no tab undoes. A built in
  material, copied on first use or brought back after a Delete, is added
  with its built in values only. Whatever the user changed on it in the
  same Accept is an `Edit` in the Part's entry, so two peers adding the
  same built in agree, and their edits merge field by field. A material
  with a fresh id (`New material`, `Duplicate`) is added with the values it
  was accepted with, since no other peer can add it.
  So an Undo anywhere never removes a definition a body might use (plan
  Concept, "Materials, mass and saved views"). When only a merge brought
  the chosen material, Accept adds it again with the values it has, so it
  stays after the Undo of that merge too. `set_material` of an assistant
  does the same (`mcp.md`). Someone who can only edit their own branch
  can't write the library, so for them Accept only sets the
  material of the body. Undoing a merge into another branch leaves it on
  theirs. After Undo of a merge into their own branch, or once their
  branch is merged into one where that merge was undone, the body names a
  material the library no longer has. After Ctrl+Z of an assignment the
  copied PLA stays in "In this project".
- An Accept that only adds a material, with no body assigned and nothing
  edited, writes no entry of the Part. A Ctrl+Z right after it takes back
  the change before it, which the history group names, and the new
  material stays. A material leaves the lists by Delete, whose Undo brings
  it back.
- A Delete that clears assignments in other Parts writes them in the same
  entry, so one Undo brings back the material and every assignment, like
  "Move to own document" changes several data in one step
  (`document-kinds.md`). Until that Undo the clearing counts as the last
  change of every body it cleared: a body set to Steel and then to PLA has
  no material after PLA was deleted from another Part's tab, also once an
  Undo in its own tab took back the PLA, and shows Steel when the other tab
  undoes the Delete.
- Undoing an edit in one Part's tab changes every body of the project that
  uses the material, as the edit did.

### Mass in Measure

- A body measured alone lists Mass after Volume when its material has a
  density: "Mass 12.4 g". Mass shows in g, from 1,000 g on in kg, with
  six significant digits like volumes, in every document whatever its
  length unit (open question 5).
- A body without a material says "Mass: no material. Set one with
  Material and color… in the Parts panel." in place of the number. In an Assembly it
  names the part to set it in: "Mass: no material. Set one in Leg."
- A body whose material has no density says "Mass: PLA has no density."
- A body that is not a closed solid says "Not a closed solid, so it has no
  volume or mass." in place of volume, mass and center of mass, extending
  today's sentence.
- In an Assembly, a part's body is measured with the material of its
  source Part.
- Mass computes with the volume, on the build thread for a large body. A
  material or density change computes nothing again but the product.
- Mass shows only in Measure in this version. One summed mass of several
  bodies or a whole Assembly stays left out (`section-measure.md`).

### The view, thumbnails and the web

- Each body draws in its base color, shaded with its metalness and
  roughness as well as the rasterizer can. A body without a material draws in
  the color its imported file gives it (Import below), else in today's blue
  gray. A near black material draws a little lighter than it
  is, so the faces, the ink edges and the tints of such a body stay
  readable. That fades out as the brightest channel of the color rises to
  90 %, and a rough material without metal mirrors less of the white studio,
  so a face turned to the light shows close to its swatch.
- The ray traced view draws the same materials. There the preview finish of
  the View menu is the look of the bodies without a material or a color of
  their file.
- Hover, selection and preview tints draw over it as today. On a body whose
  color nearly is the orange of a selected face or the blue of a hovered
  one, the face turns a pale orange or a pale blue in its place, which also
  stands out from the body's darker sides. Section caps stay white with ink
  hatching (open question 6).
- An Assembly draws every instance's bodies in their source Part's
  materials. A part edited in place keeps its own, and the parts
  around it draw see-through in a pale blue gray (`edit-in-place.md`).
- Thumbnails show the bodies in their base colors and refresh like after
  any change (`projects.md`, Thumbnails). A library edit or delete also
  marks stale the thumbnail of every document whose bodies use the
  material, the Parts naming it and every Assembly placing them
  (`ProjectView::users`), open or not, and those redraw like a missing
  thumbnail does. The document on screen follows when its tab is left, like
  after any change.
- The web draws the same materials with the same rasterizer and exports
  the same files. Nothing of this needs ray tracing.

### Exports

- 3MF: one `basematerials` group in the core namespace holds one `base`
  per material used (two of the same name and color share one), under the
  name the user gave it, without the "(2)" or "(deleted)" a list adds.
  Its `displaycolor` is the base color turned to 8 bit sRGB (`#RRGGBB`,
  rounded). Each object of a body with a material carries `pid` and `pindex` of its base. A body
  without a material that shows a color of its imported file gets a base of
  that color, named after its code ("#C81E1E"), and any other body without a
  material has neither. Metalness, roughness and density are not written
  (open question 10).
- STEP: each body's solid carries its base color, or the color of its
  imported file it shows, as a surface color through XCAF. OCCT writes `colour_rgb` sRGB encoded from a linear color
  (`STEPConstruct_Styles.cxx` uses `Quantity_TOC_sRGB`). Material name and
  density are not written in this version (open question 9).
- A file holds the materials last accepted. What an open Material dialog
  previews is not in it, like the inputs of an open step.
- STL carries no color or material.
- An Assembly's exports carry each instance's colors as the view shows
  them.

### Import

- A body imported from a STEP file shows the color the file gives it until
  the user gives it a material. `No material` shows the color of the file
  again. The color is no material: the library doesn't list it, and the body
  has no density and no mass.
- The first of these the file has is the color of a body:
  1. The color of the placement of its part. Among placements in one another
     the outermost one with a color counts. So two placements of one part can
     differ, and the part's own document shows the part's own color. A
     placement colors the bodies from its file, their pieces and copies. A
     body modeled in the part keeps no color, as in the part's own document.
     A copy a Pattern of placed parts makes has the color of its placement.
  2. The color of the solid.
  3. The color of its part.
  4. The color most of its surface has, when only faces have one. Faces
     without a color count as well: a casting with one red face stays
     without one. Between two of equal area the first face decides. A body
     with a face whose area can't be measured gets no color.
- A file imported as one Part and as an Assembly shows the same colors.
- A color is rounded to 8 bits per channel in sRGB when the file is read, so
  every platform shows the same one. It draws not metal and with roughness
  0.3, like a new material.
- A piece cut from an imported body and a copy of it take its color, and a
  joined body that of the body it stays (section 3).
- The colors are read from the attached file when the model is built, by its
  Import steps, so a stopped Import reads nothing (`pending-nodes.md`), and
  never stored, so projects saved before show them too, and a later version
  can read more of the file.
- Left out: colors of single faces, transparency, and a color a file gives
  one part inside one placement of an assembly but not inside the others. A
  color set on an assembly itself, not on where it is placed, is left out as
  well. A part edited in place shows its own color, not that of its
  placement. The kernel finds no color in a file that only colors whole parts
  by their representation, and no solid and no face.

## 2. Data

### Modules

| Module | Crate | Data | Owner | Version |
| --- | --- | --- | --- | --- |
| Materials (new, `6d8a1de6-4086-42b7-9e56-c53a4175b4f4`, fixed by `saved-format.md` section 14.6) | `materials` (core layer) | one library per project | none | 1 |
| Modeling (existing) | `modeling-module` | the Part | its document | bumped once for the assignment field and change (plan decision 12) |

- The library is a data of its own without an owner document
  (`Change::EnsureData { owner: None, purpose: "material library" }`). It
  is created on first use, in the entry that adds the first material. Every
  later entry that adds one holds the same change, so the material stays
  when the Undo of a merge takes back the first (`history-semantics.md`
  section 14).
- Its `DataId` is fixed by purpose and owner (plan step 21): the UUID
  version 5 of the root of the project's fixed ids, no owner and the
  purpose `material library` (`saved-format.md` section 14.6,
  `history-semantics.md` section 14), so two peers using a material for
  the first time offline create the same data, and creating data that
  already exists keeps what it holds. A project copy keeps the log and so
  its root, also under a new project id, so it derives the id of the
  library it already has.
- Data sections of the Materials module: `PersistentData` is the library.
  User, session and shared data are empty. Nothing about materials is per
  user, so every user sees the same materials and the same mass.

### The library

```rust
/// Every material of the project, in the order they were added.
#[derive(Default)]
pub struct Library {
    materials: Vec<Material>,
}

pub struct Material {
    /// A built in material's own id when copied from the list, else a fresh one.
    pub id: Uuid,
    pub name: String,
    /// kg/m³, `None` while unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    #[serde(default)]
    pub look: Look,
    /// Deleted: hidden from the lists, its values kept for anything still using it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

/// OpenPBR Surface parameters, named as OpenPBR names them.
pub struct Look {
    #[serde(default = "Look::default_base_color")]
    pub base_color: [f64; 3],
    #[serde(default)]
    pub base_metalness: f64,
    #[serde(default = "Look::default_specular_roughness")]
    pub specular_roughness: f64,
}
```

| Field | Type | Unit | Range | Default |
| --- | --- | --- | --- | --- |
| `id` | `Uuid` | | | fresh, or the built in id |
| `name` | `String` | | not empty, unique in the library among materials not deleted | "Material N" |
| `density` | `Option<f64>` | kg/m³ | above 0, at most 50,000 | `None` |
| `look.base_color` | `[f64; 3]` | linear Rec.709 (sRGB primaries, D65 white, no transfer curve), reflectance | each 0 to 1 | (0.8, 0.8, 0.8), OpenPBR's default |
| `look.base_metalness` | `f64` | | 0 to 1 | 0 |
| `look.specular_roughness` | `f64` | | 0 to 1, GGX alpha = roughness² | 0.3, OpenPBR's default |
| `deleted` | `bool` | | | false |

- Numbers are `f64` like every stored number, hashed by `to_bits` like
  `Placement`, since `DataSection::Args` must be `Hash`.
- Values outside their range are never written. A reader that finds one in
  a damaged or hand edited file clamps colors, metalness and roughness to
  0 to 1 and treats a density that is not finite and above 0 as unknown.
- A body without a material draws today's blue gray. That look is not a
  material and is not stored.

### Library changes

```rust
pub enum LibraryChange {
    /// When one has this id: clears its `deleted` and keeps its values.
    Add(Material),
    Edit { id: Uuid, change: MaterialChange },
    /// Sets `deleted`, keeps the values.
    Delete(Uuid),
}

pub enum MaterialChange {
    SetName(String),
    SetDensity(Option<f64>),
    SetBaseColor([f64; 3]),
    SetBaseMetalness(f64),
    SetSpecularRoughness(f64),
}
```

- One field per change, so two users who change the color and the density
  of one material offline both keep theirs. Two changes of the same field
  of one material supersede each other in a draft (`saved-format.md`
  section 5), and a color picker drag previews in session state and
  stores one change on release.
- An `Edit` or `Delete` of a missing id does nothing. An `Edit` of a
  deleted material changes its values and leaves it deleted.
- `Add` of an id the library holds never changes its values. On a deleted
  material it clears `deleted`, so using a deleted material again brings
  back the material the project had, with its edits. So `Delete` against an
  `Add` of the same id ends by key order: the `Add` with the higher key
  brings the material back with its values, the `Delete` with the higher
  key leaves it deleted, still resolving for every body that names it.
- The module's field writes (`saved-format.md` section 14.15) name a field
  `["<material id>", "<field>"]` with the field names of the stored
  material (`name`, `density`, `base_color`, `base_metalness`,
  `specular_roughness`) and its stored JSON as the value. Only an `Edit`
  writes a field. An `Add` writes none, so two peers adding one built in,
  also with the values of two app versions, open no review item. A
  `Delete` against an `Edit` or an `Add` is a repair of plan step 22, not a
  field item.
- Writing checks the ranges of the table above and refuses with a
  sentence: an empty name ("A material needs a name."), a name a listed
  material has ("A material named PLA exists."), a density outside its
  range ("A density is above 0 and at most 50,000 kg/m³."), and a color,
  metalness or roughness outside 0 to 1. A name is stored without its
  outer spaces and compared that way. A new material never takes an id
  of the built in list, and an `Edit` or `Delete` names a material the
  library holds. An edit of a built in material the library lacks is
  checked before it is copied in, so a refused edit writes nothing
  (`check_edit`).
- The undo names of an Accept are "setting the material of Bracket and
  Lid", from four bodies on "setting the material of 4 bodies", else
  "editing PLA", and "deleting PLA" when it deleted a material.
- The reading API (`crates/materials`): `library_id` derives the id from
  the project, `library` finds the library in a view (none before the
  first use), `Library::get` finds a material by id, deleted ones too,
  `Library::listed` those the lists show, `Library::shown_name` the name
  with " (2)" or " (deleted)", and `built_in` and `built_in_named` the
  app's list. A material the library lacks is missing, never the built in
  one of that id.

- The commands of an assistant (`mcp.md`) make the same changes through
  `MaterialDraft`, the draft of the dialog. `plan_added` and `plan_changed`
  plan its parts one at a time, as each command makes one change. An
  assistant that may edit a branch may add, change and delete materials
  there. Taking back its edit restores the values and assignments of a
  changed or deleted material, and leaves an added one listed, as Undo does.

### The assignment in the Part

```rust
// crates/modeling-module PersistentData, beside body_names
/// `None`: no material on purpose, which a body it came from never overrides.
#[serde(default, skip_serializing_if = "Vec::is_empty")]
body_materials: Vec<(BodyId, Option<Uuid>)>,

// appended to ModelingTransaction
SetBodyMaterial(SetBodyMaterial),

pub struct SetBodyMaterial {
    pub id: BodyId,
    /// `None` gives the body no material on purpose.
    pub material: Option<Uuid>,
}
```

- One `SetBodyMaterial` per body, all bodies of one Accept in one entry.
  It replaces the body's entry, or adds one.
- A body without an entry follows section 3, rule 2. An entry of `None`
  (JSON `null`) is "no material" chosen by the user and stops rule 2. A
  file written before this field has no entries, so every body in it
  follows rule 2 and, having no assignment anywhere, has no material.
  `ClearBody` drops an entry, and the body follows the body it came from
  again (`saved-format.md` section 16). Only taking back a change of an
  assistant writes it, the dialog has no choice for it.
- An assignment is found like a body name: the body with that id, else
  the body the stored id resolves to in the built model (`named_as`,
  `Origins::find`). The dialog writes under the id `named_as` finds for
  the body, and under the body's current id only when it has no entry,
  as a rename does (`crates/part-workspace/src/design_panel.rs`), so
  a body never holds two entries that a later reorder could swap.
- An assignment is never removed by a change of geometry. One whose body
  is gone stays stored and applies again when the body comes back.
- The assignment changes no geometry, and no build reads it (plan
  decision 30). A build reads the Part through
  `TrackedDataView::persistent_part(WALKED)`, which compares the steps,
  parameters and units only (`DataSection::part_eq`), and a build that asks
  which parts a document reaches records only the references of the data
  it visits. So assigning, renaming a body and editing or deleting a
  material walk and mesh nothing, natively and in the worker
  (`crates/model-cache/tests/unbuilt_changes.rs`). What draws them refreshes
  from the view (step 40).
- `PersistentData::body_material` resolves a body by section 3 to its own
  entry, the material it inherits and from which body, or none, and
  `modeling_module::fields::plan_clear_material` writes the clearing a
  Delete makes in every Part.

### Saved format and compatibility

- Additive everywhere: a new module, a new field with a default in the
  Part, a new transaction variant. The modeling module's version rises
  once for them (plan decision 12), so a build before it refuses the file
  instead of dropping assignments: "This project was saved by a newer
  Hinagata. Update Hinagata to open it."
  (`ModuleRegistry::check_versions`, `crates/project/src/module_data.rs`).
- The new module and the library join `crates/cadara/tests/every_change.rs`
  and the replay check, which learn data without a document, so losing a
  material fails them (plan, "Specs and guards").
- Part of the compatibility promise (plan decision 34): every stored value
  and its meaning, the unit of density, the color space, the roughness
  convention, how an assignment resolves (section 3) and so the mass. Not
  part of it: how anything draws, the look of a body without a material,
  the rasterizer's shading, the thumbnail.
- Additive later, each a field with a default that keeps the look as the
  first three fields describe it, named as OpenPBR names it and added only
  after a round trip example against OpenPBR and glTF (plan decision 32):
  `specular_ior` (1.5), `transmission_weight` (0) with its color and depth,
  `coat_weight` (0) and `coat_roughness`, `emission_color` and
  `emission_luminance` in nits (0), textures by attachment. Per face
  overrides keyed by face name and per instance overrides in an Assembly
  come as additive fields of the Part and the instance (plan decision 33).
  Environment and lights belong to the render setup (`named-views.md`).
  Each addition raises the Materials module's version (plan decision 12),
  so a build that knows a version knows every look field of it.

## 3. What attaches to what

A body's material is resolved after its build, from the built model, the
Part's assignments and the library:

1. Its own assignment, found as in section 2.
2. Else the material of the body it came from at the step that made it:
   the body a split piece was cut from, the source body of a copy a body
   Pattern or Mirror made as a New body. The build records that origin
   for each new body, and it crosses the worker encoding with the built
   model on the web. The rule is live and recursive: the body it came
   from resolves by these same rules now, so setting Steel on the
   original body later turns every piece cut from it and every copy of it
   to Steel, also a piece of a piece, unless a body has its own entry
   (open question 2). A piece of a split came from the oldest body it
   shares a face with, else from the oldest body with a face the step
   divided onto it: one piece keeps the name of a divided face, the others
   get names of the step that point back to it. A copy came from the body
   holding the face its first copied face was made from
   (`BuiltModel::came_from`).
3. Else no material. The body then shows the color of its imported file, of
   the instance placing it first (section 1, Import), if it has one.

An assignment naming a material missing from the library resolves as no
material, and the Parts row tip says "Its material is missing". A deleted
material still resolves.

| The model changes | What the material does |
| --- | --- |
| A cut splits a body | The piece with the oldest faces keeps the body's id, name and assignment, as built and as `combine.md` says (open question 3). The other pieces get new ids and new `Part N` names and take the same material by rule 2. |
| A Split splits a body | The same, but the piece in front keeps the body's id (`split.md`). |
| Two bodies with different materials join (an Extrude Join, Combine Join, a Pattern fusing copies) | The joined body keeps the id of the body with the oldest faces, the Target in a Combine, and takes its material. The other assignment stays stored and applies again if the join is undone, rolled back or suppressed. Measure weighs the whole joined body with the kept material's density. |
| A body is deleted (its step deleted or suppressed, rolled back) and restored by Undo, Unsuppress or the rollback bar | The assignment stays stored, the body comes back with its material. |
| Steps are reordered | The material follows the body through the resolver, as names do (`crates/modeling-module/tests/reordered_bodies.rs`). Not the pieces of a split: when another cut dividing the same body comes above the cut that made a piece, the piece can get another id. That happens when a cut moves there, when a new one is inserted there with the rollback bar, and when the cuts of two users merge. The piece's own entry then no longer finds it and it shows the material of the body it came from, and a name set on it is lost the same way. The entry stays stored and applies again once the cut above is gone. |
| A body Pattern or Mirror with New body | Every copy takes its source body's material, until it gets its own. Copies fused into the source join it. |
| A feature Pattern adds to a body | The added material is part of that body. |
| An inline part in an Assembly | Its assignments are in its own data, edited in its own tab ("Part 1 (in Table)"). The library is the project's, the same for every document. |
| A part placed in an Assembly | Its instances draw in the source Part's materials. A change in the Part's tab shows in every open Assembly without a rebuild. An instance with parameter overrides resolves the same rules on its own build. Setting a material on an instance alone comes later (open question 8). |
| A pinned instance (plan step 36, not built yet) | The pin freezes which material each body has and the library as the pinned history holds it, since the library lies in the same log (plan decision 28): editing PLA later changes neither the pinned part's look nor its mass until the pin is updated (open question 16). |
| A document is copied into another project | The materials it uses come along or are found there (`copy-to-project.md` section 2). |
| A document is duplicated | The copy's Part holds the same assignments and uses the same library. |
| A project is copied, exported as `.hinagata` or opened on another machine | The library travels in the log. The other app's built in list changes nothing in it. |
| An imported STEP body with a color | No material, and it shows the color of the file (section 1, Import). |
| An imported body with a color is split or copied | The pieces and the copies show the color of the body they came from. |
| A material is deleted while bodies use it | After the confirm, the Delete sets every stored assignment naming it to no material in the same entry, also those of bodies not in the model now. A body that a merge or an Undo elsewhere leaves pointing at it still draws and weighs with it, and its Material dialog lists it as "PLA (deleted)" so the user can keep or change it. |
| A split piece or copy of a body that gets a material later | Follows it, unless the piece has its own entry (section 3, rule 2). |
| Two users work offline and merge | See the table below. |

Merge, in the plan's terms (frozen history, what the writer had seen and
the review come from plan step 21 and 22):

| Both sides did | Result | Shown in the review |
| --- | --- | --- |
| A and B both use a material for the first time | One library, since its id comes from the project | No |
| A and B both use built in PLA for the first time | One PLA, since its id is the built in id | No |
| A and B each add a material of their own | Both stay. With the same name, the one added with the higher key shows "Blue PLA (2)" | No |
| A changes PLA's color, B its density | Both land | No |
| A and B set PLA's density, neither having seen the other | The change with the higher log key wins | Yes, as "PLA · Density" with both values in g/cm³, also where a document shows inches |
| A deletes PLA, B assigns PLA to a body | B's body keeps PLA, listed as "PLA (deleted)" while a body uses it | Yes: "PLA was deleted on Main and given to a body on Tall. The body keeps it as PLA (deleted)." |
| A and B set different materials on one body | The change with the higher log key wins | Yes. A material chosen there stays in the library when the merge is undone, a deleted one as deleted |
| A deletes PLA (setting body X to no material), B sets X to Steel | The change of X with the higher key wins, so X can end with no material although B chose Steel | Yes |
| A renames PLA, B renames it otherwise | The rename with the higher key wins | Yes |
| A edits PLA, B deletes it | Both land: PLA stays deleted, with A's values | Yes: "PLA was deleted on Main and changed on Tall. It stays deleted." |
| A deletes PLA, B merges that, A undoes the delete and merges again | PLA is listed again | No |
| A deletes PLA, B merges that and chooses the deleted PLA for a body or copies a body that has it, then A undoes the delete and they merge again | PLA stays deleted, as the choice or the copy added it as deleted, and it keeps its values. Choosing it in the Material dialog lists it again | No |
| A deletes PLA, B uses built in PLA again (an `Add`) | By key order (section 2): the higher `Add` brings it back with its stored values, the higher `Delete` leaves it deleted and still resolving | Yes, with which of the two holds |
| A assigns PLA to a body B's edit removed | The assignment stays stored and has no effect | No |
| A and B each cut the same body, and A sets a material on a piece its cut made | When B's cut comes first in the steps, the piece can get another id and show the material of the body it came from, see "Steps are reordered" above. Both sides show the same | No |

## 4. The built in list

- 22 materials ship with the app (`crates/materials/src/built_in.rs`),
  each with a fixed UUID that never changes and is never reused. Using one copies it into the project under
  that id, so a project never depends on the app's list (plan decision 29).
- A later app version may change a built in entry's values or name, or
  drop it. Projects keep their copies unchanged, and the picker shows the
  project's copy for an id the project has. An "Update from the built in
  list" action can come later.
- Two app versions that ship different values for one id: the `Add` with
  the lower key sets the values, the other changes nothing. Both are built
  in values, so nothing the user typed is lost, and the review shows
  nothing.
- Glass, Acrylic and Polycarbonate ship opaque, since the first look has
  no transmission. Their density counts for mass now. Projects that copy
  them keep the opaque look when transmission arrives, until an update
  from the built in list. The tip of their rows says
  "Transparent in reality, draws opaque for now".
- Densities are handbook and datasheet values for a solid part at room
  temperature. A 3D printed part with infill weighs less, and the dialog
  says so under the density: "For a solid part. Printed parts with infill
  weigh less."
- The colors of the metals are the CC0 data of Physically Based
  (`api.physicallybased.info`, colors in linear sRGB), the other colors are
  picked by hand as typical stock colors, given here as sRGB hex with the
  stored linear values. Roughness is picked for a machined or printed
  surface, not a polished one.

| Name | Density kg/m³ | Base color (sRGB, linear) | Metalness | Roughness |
| --- | --- | --- | --- | --- |
| PLA | 1,240 | #E6E2D8 (0.791, 0.761, 0.687) | 0 | 0.45 |
| PETG | 1,270 | #B4C6CF (0.456, 0.565, 0.624) | 0 | 0.25 |
| ABS | 1,040 | #3C3C3C (0.045, 0.045, 0.045) | 0 | 0.5 |
| ASA | 1,070 | #D8D8CF (0.687, 0.687, 0.624) | 0 | 0.6 |
| TPU 95A | 1,220 | #303036 (0.030, 0.030, 0.037) | 0 | 0.7 |
| Nylon (PA12) | 1,010 | #5C5C5C (0.107, 0.107, 0.107) | 0 | 0.8 |
| Resin (standard) | 1,150 | #8C8C8C (0.262, 0.262, 0.262) | 0 | 0.35 |
| Polycarbonate | 1,200 | #D2DADF (0.644, 0.701, 0.738) | 0 | 0.15 |
| Acrylic (PMMA) | 1,190 | #DEE7EB (0.730, 0.799, 0.831) | 0 | 0.05 |
| Acetal (POM) | 1,410 | #EDECE6 (0.847, 0.839, 0.791) | 0 | 0.4 |
| Plastic (generic) | 1,200 | #B4B4B4 (0.456, 0.456, 0.456) | 0 | 0.5 |
| Aluminium 6061 | 2,700 | #F5F6F6 (0.916, 0.923, 0.924) | 1 | 0.35 |
| Steel | 7,850 | #C0BEBB (0.530, 0.513, 0.494) | 1 | 0.4 |
| Stainless steel 304 | 7,930 | #D6D1CB (0.669, 0.639, 0.598) | 1 | 0.3 |
| Brass | 8,500 | #F5E4AE (0.910, 0.778, 0.423) | 1 | 0.3 |
| Copper | 8,940 | #F7CFBF (0.932, 0.623, 0.522) | 1 | 0.3 |
| Titanium (Ti-6Al-4V) | 4,430 | #B1AAA2 (0.441, 0.400, 0.361) | 1 | 0.4 |
| Oak | 700 | #A87A45 (0.392, 0.195, 0.060) | 0 | 0.6 |
| Pine | 500 | #D8B98A (0.687, 0.485, 0.254) | 0 | 0.6 |
| Birch plywood | 680 | #DEC8A0 (0.730, 0.578, 0.352) | 0 | 0.6 |
| Glass | 2,500 | #C9D9DC (0.584, 0.694, 0.716) | 0 | 0.05 |
| Rubber | 1,150 | #1E1E1E (0.013, 0.013, 0.013) | 0 | 0.85 |

Where each density comes from, and how sure it is:

| Name | Source | Sure |
| --- | --- | --- |
| PLA | Prusament PLA datasheet, 1.24 g/cm³ by ISO 1183 | High |
| PETG | Prusament PETG datasheet, 1.27 g/cm³ by ISO 1183 | High |
| ABS | Polymaker's data overview, PolyLite ABS 1.04 g/cm³. Brands list 1.03 to 1.07 | Medium |
| ASA | Prusament ASA datasheet (version 1.1, 20 May 2024), 1.07 g/cm³ by ISO 1183. Polymaker lists its ASA at 1.13 | High |
| TPU 95A | Polymaker PolyFlex TPU95, 1.22 g/cm³. Brands range from 1.16 to 1.23 | Medium |
| Nylon (PA12) | Datasheets of MJF PA12 parts (Materialise, Protolabs, Weerg), 1.01 g/cm³ by ASTM D792. Nylon filaments are 1.0 to 1.14 | Medium |
| Resin (standard) | Formlabs density note: Grey V4 post cured 1.14 g/cm³, Alpha Grey 1.22. A typical value | Low |
| Polycarbonate | Polymaker PolyLite PC 1.19 g/cm³, Physically Based 1,200 kg/m³ | High |
| Acrylic (PMMA) | Plexiglas GS and XT technical information (Evonik, now Röhm), 1.19 g/cm³ by ISO 1183, Perspex and Plexicast sheets the same. Physically Based lists 1,180 | High |
| Acetal (POM) | Delrin homopolymer datasheets, 0.051 lb/in³ = 1.41 g/cm³ | High |
| Plastic (generic) | No source: a round value near PLA, PETG and PC, for an estimate | Low |
| Aluminium 6061 | ASM data sheet for 6061-T6, 2.7 g/cm³, supplier tables and Physically Based the same | High |
| Steel | 7.85 g/cm³ for low carbon steel in most tables, AISI 1018 is listed at 7.85 to 7.87 | High |
| Stainless steel 304 | 7.93 g/cm³ in most tables (Klöckner Metals and others), some list 8.00 | Medium |
| Brass | Free cutting brass C36000, 8.49 to 8.50 g/cm³ in two tables, Physically Based lists brass at 8,600 | Medium |
| Copper | Pure copper 8.94 to 8.96, C11000 listed at 8.89, Physically Based 8,940 | Medium |
| Titanium (Ti-6Al-4V) | 4.43 g/cm³ in a supplier chart, 4.42 in a paper. Pure titanium is about 4.5 | High |
| Oak | The Wood Database, northern red oak 700 kg/m³ dried, at 12% moisture and within about 10%. Its article on red oak in general says 730. Oaks range from 600 to 900 | Medium |
| Pine | No single source: an average between eastern white pine, about 400, and Scots pine, 550 kg/m³ dried in The Wood Database. Species differ most here | Low |
| Birch plywood | Metsä Wood birch plywood datasheet, 680 kg/m³ on average at 65% relative humidity. Estply lists 640 to 700, Hanson about 700 | High |
| Glass | Soda lime glass, Physically Based 2,500 kg/m³ | High |
| Rubber | EPDM compound datasheets (Freudenberg FST), 1.13 to 1.18 g/cm³. Raw EPDM is 0.86, filled grades reach 1.35 | Medium |

The entries were checked against datasheets on the web on 2026-12-22 (plan
open question 5).

## 5. For the renderer

A renderer, the ray traced view or an offline one, may rely on
this, and only this:

- Per body of what the view shows, the scene description (plan step 13,
  `Scene::materials` in `crates/scene`) gives either no material or one resolved material: its `id`, `name`,
  `look` and nothing else. A body in the color of its imported file has one
  with the nil `id` and an empty `name`. Resolution is the one of section 3, done before
  the renderer sees it. Density never matters to a renderer.
- The look is an OpenPBR Surface (v1.1, checked against v1.1.2 of
  2026-10-28) with `base_color`, `base_metalness` and `specular_roughness`
  set and every other parameter at its OpenPBR default: `base_weight` 1,
  `specular_weight` 1, `specular_color` (1, 1, 1), `specular_ior` 1.5,
  transmission, subsurface, coat, fuzz, emission and thin film off,
  `geometry_opacity` 1.
- Colors are linear Rec.709 (linear sRGB), Hinagata's own contract. OpenPBR
  assumes another space when none is declared. Its section "Metadata"
  lists what a renderer must be told, among it "The assumed color space of
  all the color parameters. If unspecified, following MaterialX
  [#Smythe2016], by default this color space is assumed to be ACEScg."
  (OpenPBR Surface specification v1.1.2, read 2026-12-15). So a renderer
  that reads these values as OpenPBR declares `lin_rec709` or converts. `base_color` is the reflectance at
  normal incidence for metals and the albedo for dielectrics, as in
  OpenPBR and glTF.
- Roughness is the perceptual roughness: GGX alpha is its square, as in
  OpenPBR and glTF.
- The same three values map one to one onto glTF 2.0
  `pbrMetallicRoughness` (`baseColorFactor` rgb with alpha 1,
  `metallicFactor`, `roughnessFactor`), whose primaries are Rec.709 too.
- Lengths are in millimeters with +Z up (the units of `crates/scene/src/lib.rs`).
  OpenPBR's default length unit is the centimeter, which matters once a
  length parameter (transmission depth) arrives. The same section says:
  "The unit of each length parameter (such as `subsurface_radius` and
  `transmission_depth`). If no unit is given, the length is assumed to be
  in centimeters".
- A material change changes no mesh, no occurrence and no body index. The
  renderer keeps its acceleration structures and restarts accumulation. A
  landed build replaces the meshes of what it rebuilt.
- A body without a material or a color of its file has no look in the data. Each renderer draws
  it in its own default, today's blue gray in the rasterizer.
- Promised: the stored values and their meaning above. Not promised, and
  free to change in any version: lighting, environment, exposure, tone
  mapping, the rasterizer's approximation of metalness and roughness, the
  default look, how caps and overlays draw. Two renderers may draw the
  same material differently.
- Fields that come later arrive with OpenPBR names and OpenPBR defaults,
  so a renderer reading only today's fields draws an older project as the
  newer one describes it. A renderer of a given app version knows every
  field of that version, since an older app refuses a newer file.
- The camera, lens and framing a render takes from a named view, and the
  depth the live ray traced view writes for the overlays (plan decision
  37), are in `named-views.md`, section 5.

## 6. Changes to other specs

When this is accepted and built:

- `design-panel.md`: the Parts panel menu gains `Material and color…`, the row glyph
  fills with the material, and "part appearance and materials" leaves Out
  of scope (step 41). A split keeps the name on the piece with the oldest
  faces (open question 3) since step 39.
- `section-measure.md`: Mass, its sentences, and "Density, mass, materials
  and a mass unit" leaves Left out.
- `export.md`: colors in 3MF and STEP.
- `combine.md`: the Target keeping "its color" becomes true as the
  Target's material.
- `saved-format.md`: the Materials module (section 15, step 38), the
  assignment field and the modeling module's version (section 16, step
  39), data without a document in the guards, and what section 11 promises
  about materials.
- The module doc of `crates/modeling-module/src/body.rs` said a split's
  largest piece keeps the identity, while the code keeps the piece with
  the oldest names. It says so since step 39.
- `attachments-and-step-import.md`: bodies show the colors of the file.
- `docs/debug-driver.md`: the messages of the acceptance items.

## 7. Acceptance

Built with the library (step 38), before the dialog: `msg
material:add:<material>`, `msg material:edit:<material>:<field>:<value>`
and `msg material:delete:<material>` write the library, and `dump` lists
it (`docs/debug-driver.md`, Materials). The dialog's messages below take
other names, since `msg material:<name>` would read `add`, `edit` and
`delete` as names. Items 17, 18, 21 and the Materials half of 22 are
checked by tests of step 38 (`crates/materials/tests/projects.rs`,
`crates/cadara/tests/every_change.rs`, the `materials` baseline of the
replay check).

Built with the assignment (step 39), before the dialog: `msg
material:assign:<n>:<material>` gives body `n` of the Part on screen a
material or `none`, `msg material:delete` clears it from every Part, and
`dump` lists per body its resolved material and where it came from
(`docs/debug-driver.md`, Materials). Tests of step 39 check item 5 without
the thumbnail and the mass (`crates/model-cache/tests/unbuilt_changes.rs`
counts builds of a part and the assembly placing it), item 7
(`reordered_bodies.rs`), items 8 to 12 without Measure and drawing
(`crates/modeling-module/tests/body_materials.rs`, `body_pattern.rs`),
item 15 without the confirm (`crates/modules/tests/assigned_materials.rs`)
and item 22 (the same file, a build one modeling version before). The
`body-materials` baseline holds a bar cut in four with an own, an
inherited, a cleared and a custom material, and the replay check and
`assigned_materials.rs` read it back.

Built with the colors (step 40), through the same messages: tests check
item 5 for the view (`crates/modeling-workspace/tests/slow_build.rs`), item
6 (`crates/cadara/tests/thumbnail_colors.rs`), the body each color lands on
in a part, in an assembly placing it, in one placed in another and for one
placed body (`crates/model-cache/tests/resolved_materials.rs`), and that a
body without a material draws as before
(`crates/modeling-workspace/tests/ray_tracing.rs`).

Built with the dialog and Measure (step 41): tests check items 1 to 4, 9
and 14 to 16 and that the view previews what Accept writes
(`crates/cadara/tests/material_dialog.rs`), what the two entries of an
Accept hold and item 17 for the dialog (`crates/modules/tests/material_draft.rs`),
the mass of a mirrored, a placed and an open body and of two densities
(`crates/model-io/tests/measure.rs`), and that a preview draws on the model
it was made for alone (`crates/modeling-workspace/tests/slow_build.rs`).
STEP import leaves open shells out, so no imported body shows the sentence
of an open shell yet.

Built with the export colors (step 42): tests read the written files back,
the colors of STEP solids through XCAF natively and on the web
(`crates/occara/tests/step.rs`), the 3MF group and its references
(`crates/model-io/tests/mesh_export.rs`), a Part's bodies
(`crates/cadara/tests/material_dialog.rs`) and an Assembly with a placed
assembly (`crates/cadara/tests/export.rs`).

Built with the colors of imported files: tests check each step of the order
in section 1 on files with styles written into them, also on the web
(`crates/occara/tests/step_colors.rs`), a Part and an Assembly of one file,
a material over the color and a mirrored copy
(`crates/model-io/tests/file_colors.rs`), and `Use my own` and the exports
(`crates/cadara/tests/file_colors.rs`).

Messages of the dialog: `msg material` opens the Material dialog on the
selection, `msg material:<name>` chooses a material in it (a built in or a
project material by name, `none` for No material), `msg materialedit`
opens the chosen material's fields, `msg materialname:<name>` types its
name (`_` types a space), `msg materialcolor:<#RRGGBB>` sets its color,
`msg materialown` presses `Use my own`,
`msg value:density=<number>`, `msg value:metalness=<number>` and
`msg value:roughness=<number>` type the numbers,
`msg densityunit:<g/cm3|kg/m3|lb/in3>` picks the unit,
`msg materialsearch:<text>` types in the search field, `msg
materialmenu:<name>` opens a row's menu, `msg materialpicker` opens the
color picker, `msg materialnew` adds a new material, `msg
materialduplicate:<name>` and `msg materialdelete:<name>` act on a material,
and
`msg confirmdelete` confirms the Delete. `dump` lists the library (id,
name, density, look, deleted) and per body its resolved material and where
it came from (own, own none, inherited from which body, none).

1. A new project has no Materials data. `msg material` in a document in
   mm lists the built in list, every row with a swatch and its density in
   g/cm³, and in a document in in, in lb/in³.
2. A body selected, `msg material:PLA`, `msg accept`: the Parts row's cube
   fills, `dump` shows one `SetBodyMaterial` and PLA in the library under
   the built in PLA id. Undo reads "Undo setting the material of Part 1",
   removes the assignment and leaves PLA in the library.
3. A 10 mm cube with a material of 1,000 kg/m³ measures "Mass 1 g" in a
   document in mm, cm, m and in.
4. A body without a material, one whose material has no density, and an
   imported open shell each show their sentence in Measure.
5. A test counts walks and meshes: assigning, editing a color and
   editing a density walk and mesh nothing, while the open Assembly
   placing the part, the thumbnail and the mass update. A geometry edit
   still rebuilds, natively and in the worker (plan step 39).
6. Editing PLA's color in Part A's tab marks stale the thumbnails of
   Part B, which uses PLA and is closed, and of an Assembly placing B,
   and the Projects page shows them in the new color.
7. The project of `crates/modeling-module/tests/reordered_bodies.rs` with
   a material on the moved body keeps it after the reorder.
8. A body of PLA cut in two: the piece with the oldest faces keeps its id,
   name and assignment, the other piece is a new part that resolves to PLA
   as inherited (`dump`), and Measure weighs both with PLA's density.
   Setting Steel on the first piece afterwards turns the second to Steel
   too, and a piece cut off the second follows it.
9. The inherited piece of 8 set to `No material`: it stays without one
   after Accept, a reopen and a rebuild, while the first piece stays PLA.
10. A PLA body joined into a Steel body made earlier ends Steel. Undo of the
    join shows both bodies with their own materials again.
11. A step that made a PLA body deleted and the delete undone: the body
    draws PLA again. The same through suppress and unsuppress.
12. A body Pattern with New body of a PLA body: every copy resolves to PLA.
13. A material set in an inline part's tab shows on every instance of it
    in the Assembly without a rebuild (counted as in 5).
14. Editing PLA's density in Part A's tab changes the mass of a PLA body
    in Part B. Undo in Part A's tab restores it.
15. Delete of a used material asks with the names of the documents using
    it, sets every assignment naming it to no material, also one of a body
    rolled back out of the model, and Undo brings back the material and
    every assignment.
16. After deleting PLA (copied from the built in list), the Built in
    section lists PLA again. Picking it brings back the project's PLA with
    the values it had (`deleted` cleared, no second PLA), and the body is
    assigned.
17. Two replicas of one project, each first using PLA offline, merge to
    one library with one PLA. One of them changing PLA's density in that
    Accept keeps its density after the merge in both key orders. Each
    adding its own material keeps both. One deleting a material the other
    assigned keeps the body's material.
18. A project saved with materials opens unchanged in a build whose built
    in list has PLA at another density (a test built in list): PLA keeps
    the saved density.
19. 3MF export of two bodies in PLA and Steel: the file reads back
    `basematerials` with both names and their `displaycolor`, and each
    object's `pid` and `pindex`. STEP export read back through XCAF gives
    each solid's color within 1/255 in sRGB.
20. Every baseline project opens with no material, draws as before
    (screenshots equal) and measures no mass.
21. `every_change.rs` has a line for every new variant, and the replay
    check covers the library, natively and on the web.
22. A build with the modeling module's version before the bump and
    without the Materials module refuses a project with an assignment,
    with either refusal of section 2, never opening it without the
    assignments.
23. In the web build, items 2 and 19 give the same result, and the
    screenshot shows the body in its color.

24. A STEP file with a colored part placed twice, once in a color of its
    own, imported as an Assembly: both placements show their colors, the
    part's tab its own, and the STEP and 3MF files exported from it hold
    them. `Use my own` on one of its bodies gives a material in its color.

## 8. Open questions for the owner

Every question was decided as its pick says (the lead, with the owner's
delegation, 2026-12-20). Questions 1, 7, 13, 14, 15 and 17 are built with
the library in step 38 and live in the text above: edits undo from the tab
they were made in and adds are never undone (1), Delete asks and clears the
assignments naming the material (7), colors are stored in linear Rec.709
(13), a built in add carries the built in values only (14), an `Add` of a
deleted id clears `deleted` and keeps the values (15), and Glass, Acrylic
and Polycarbonate ship opaque with a tip (17). The others stay below with
the step that builds them, numbered as the text refers to them.

- Open question 2. What material does a body get that a split or a body copy
  made? Pick: A. One reason: cutting a PLA bracket in two must not leave
  half of it without a material, and Fusion keeps the material on split
  bodies (by memory).
  - A. The material of the body it came from, unless it has its own,
    live and recursive (section 3): a later change of the body it came
    from carries over. A copy taken at the split is not buildable, since
    a build cannot write an assignment.
  - B. None, like names: the user sets it again.
  Decided as picked, built in step 39.

- Open question 3. Which piece keeps the id, name and material when a body
  splits? Pick: A, as built and as `combine.md` says, and `design-panel.md`
  changes. One reason: the oldest faces are stable under size edits, the
  largest piece can flip when a dimension changes. With 2A the material is
  the same on every piece anyway. (The plan's open question 12.)
  - A. The piece with the oldest faces.
  - B. The largest piece, as `design-panel.md` says.
  Decided as picked, built in step 39.

- Open question 4. Which density unit does the picker open on? Pick: A. One
  reason: filament and plastic datasheets use g/cm³, SI users of meters
  expect kg/m³.
  - A. By the document's length unit: g/cm³ for mm and cm, kg/m³ for m,
    lb/in³ for in.
  - B. Always g/cm³.
  - C. The last unit the user picked, kept in the app settings.
  Decided as picked, built in step 41.

- Open question 5. Which unit does mass show in? Pick: A. One reason: it is
  what plan step 41 checks ("1 g in every length unit") and what 3D printing
  users read on a spool.
  - A. g, from 1,000 g on kg, in every document.
  - B. g and kg in a metric document, lb in an inch document. Its
    reason, from the review: a user in an inch document coming from
    Fusion or SolidWorks expects pounds, and grams only there read as a
    bug.
  - C. A mass unit beside length and angle in the document's units.
  Decided as picked, built in step 41.

- Open question 6. Do section caps take the body's color? Pick: A. One
  reason: the white hatched cap reads as a cut, like a drawing, and keeps
  telling touching bodies apart.
  - A. White with ink hatching, as today.
  - B. The body's base color under the hatching.
  Decided as picked, built in step 40.

- Open question 8. Can an Assembly set a material? Pick: A. One reason: per
  instance overrides are a later additive field, and editing the source from
  an instance changes every placement unexpectedly.
  - A. Not in this version: the row tip names the material and the part
    to set it in.
  - B. `Material and color…` on an instance edits its source part.
  Decided as picked, built in step 41.

- Open question 9. Does STEP export write material name and density? Pick:
  A. One reason: OCCT's writer can (`SetMaterialMode`, density in g/cm³
  through `XCAFDoc_MaterialTool`), but whether Fusion, Onshape and
  SolidWorks read it back is unchecked.
  - A. Colors only now, name and density after a round trip check.
  - B. All three now.
  Decided as picked, built in step 42.

- Open question 10. Does 3MF export write metalness and roughness? Pick: A.
  One reason: slicers read `displaycolor` (by memory, unchecked), the
  Materials extension's `pbmetallicdisplayproperties` is for viewers.
  - A. Colors only.
  - B. Colors and the metallic display properties.
  Decided as picked, built in step 42.

- Open question 11. Does a Part get a default material for bodies without
  their own? Pick: A. One reason: the plan settles per body, and a default
  is additive.
  - A. Later.
  - B. Now, in the document menu.
  Decided as picked: a default material is a later additive field, built in
  no step of this plan.

- Open question 12. A concern with settled decision 31 (one material holds
  look and density), not a change: a user who prints the same part in red
  and in blue PLA needs two materials, "PLA red" and "PLA blue", each a copy
  with its own density, and an edit of one density misses the other. Fusion,
  SolidWorks and FreeCAD keep an appearance apart from the physical material
  (by memory). Pick: A.
  - A. Keep decision 31, and add a per body color override as the first
    additive field after this.
  - B. Split appearance from material now.
  Decided as picked: decision 31 stays, and a per body color override is the
  first additive field after step 42.

- Open question 16. Does a pinned part (plan step 36) keep the library as it
  was? Pick: A. One reason: decision 28 pins a frozen history, and the
  library lies in that same log, so a pinned bolt keeps its look and its
  mass.
  - A. The pin freezes the library with the part's own data.
  - B. The library stays live: editing PLA changes pinned parts too.
  Decided as picked, for step 36, which is not built yet.

- Open question 18. How does a user take a material off a body that inherits
  one? Pick: A. One reason: `No material` must do what it says on every
  body, and an `Option<Uuid>` per entry is the smallest additive form.
  - A. Store "no material" on purpose as an entry of `None`, which stops
    inheriting.
  - B. Grey `No material` on bodies that inherit, set it on the body
    they came from instead.
  Decided as picked, built in step 39.
