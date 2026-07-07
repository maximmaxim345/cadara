# Phase 7: Feature Tree, Parameter UI, Persistence

**Goal:** The application becomes self-sufficient: a feature tree shows the step history
with errors, features are created and edited through panels (extrude with region picking,
fillet with edge picking), projects save/load to disk, and undo/redo works. Together with
phase 6 this is the MVP: model something real without touching code.

**Depends on:** all previous phases.

**Existing groundwork:** all step CRUD transactions (`Create`, `Delete`, `Rename`,
`Reorder`, `Edit*`) exist; `Project::undo()`/`redo()` work per session
(`crates/project/src/lib.rs:755`, tested in `crates/project/tests/undo_redo.rs`);
project serde works via `ProjectDeserializer` (doctest in `crates/project/src/lib.rs`).
This phase is UI wiring on top of the modeling foundation. External manufacturing/export
features are handled in phase 8.

**File structure:**
- Modify: `crates/cadara/src/lib.rs` (grows; split into `src/ui/` modules when it passes
  ~400 lines: `ui/tree.rs`, `ui/params.rs`, `ui/files.rs`)
- Modify: `crates/modeling-workspace/src/viewport/scene_nodes.rs` (errors on `RichMesh`,
  region-pick mode), `state.rs`
- Tests: `crates/cadara/tests/app_state.rs` (new, pure state logic),
  extend modeling-workspace tests

---

### Task 7.1: Application layout and feature tree

**Goal:** Left panel with the step list; steps can be selected, renamed, reordered,
deleted.

**Files:** `crates/cadara/src/lib.rs` (+ `src/ui/tree.rs` when splitting).

**Steps:**

- [x] Layout in `App::view`: `iced::widget::row![tree_panel, main_column]` where
  `main_column` = toolbar (phase 6) over viewport, `tree_panel` is a fixed-width (240)
  `column` in a `container` with a `scrollable` list of steps from
  `data.persistent().steps()`.

- [x] Per step row: name text (click → `Message::SelectStep(id)`, selected row
  highlighted via container style), a kind label ("Sketch"/"Extrude"/"Fillet" from the
  `ModelingOperation` variant), and when selected: small buttons `up`/`down` (emit
  `Reorder` with the computed `before` id), `x` (emit `Delete`), and a rename text
  input (submit emits `Rename`). Every mutation goes through the standard commit
  helper (extract one from the phase 6 code):

```rust
fn commit(&mut self, tx: ModelingTransaction) {
    let data = self.project_view.open_data_by_id::<ModelingModule>(self.data_uuid).unwrap();
    let mut cb = project::ChangeBuilder::from(&data);
    data.apply_persistent(tx, &mut cb);
    self.project.apply_changes(cb, &self.reg).unwrap();
    self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
}
```

- [x] App state: `selected_step: Option<Uuid>`, `rename_draft: String`. Pure helpers
  (reorder target computation: moving step `i` up means `before = steps[i-1].id`,
  down means `before` = the id after the next step or `None` at the end) go in a
  plain module and get tests in `crates/cadara/tests/app_state.rs` (3 cases: up from
  middle, down to end, up from top is a no-op).

- [x] "Edit sketch" on a selected sketch step replaces the phase 6 pick_list
  (delete the pick_list; the tree is now the entry point).

**Acceptance criteria:**
- [x] Manual: rename/reorder/delete visibly work and rebuild the model; reorder tests
      green.

**Verify:** `cargo nextest run -p cadara`, manual run, `cargo make verify`

**Commit:** ``feat(cadara): add feature tree panel``

---

### Task 7.2: Parameter panels and feature creation

**Goal:** Create and edit all three step kinds from the UI, including viewport-driven
edge and region picking.

**Files:** `crates/cadara/src/lib.rs` (+ `src/ui/params.rs`),
`crates/modeling-workspace/src/viewport/state.rs` + `scene_nodes.rs` (pick modes).

**Steps:**

- [x] "Add step" buttons above the tree: `+ Sketch`, `+ Extrude`, `+ Fillet`. Each emits
  `Create` with a fresh `Uuid`, `before: None` (append), a default name
  ("Sketch 3": count existing of that kind + 1), and default operation
  (`Sketch::default()` on the XY plane, `Extrude::default()`, `Fillet::default()`);
  then selects the step. A new sketch immediately enters sketch mode.

- [x] Parameter panel (right side or below the tree, one `column`) for the selected
  step:
  - **Sketch:** plane `pick_list` (XY/YZ/XZ, emits `EditSketch(SetPlane)`),
    `Edit sketch` button.
  - **Extrude:** sketch `pick_list` (sketch steps only, emits `SetSketchId`), depth
    `text_input` (parse f64, emit `SetDepth` on submit), direction and mode
    `pick_list`s, and region selection (below).
  - **Fillet:** radius `text_input` (`SetRadius`), target display ("whole body" /
    "N edges"), `Pick edges` and `Use whole body` buttons.

- [x] **Edge picking for fillet:** `Pick edges` enters pick mode: app sets
  `pick_mode: PickMode` in the plugin state (via `with_plugin_state_mut`):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickMode {
    #[default]
    Normal,
    /// Only edges are pickable; selection accumulates without toggling faces.
    Edges,
    /// Sketch regions are pickable (sketch display active).
    Regions,
}
```

  The update node's pick handling filters by mode (in `Edges` mode the face pass
  of `pick` is used only for depth, never selected). A `Done` button in the panel
  reads the selection (`plugin_state`) and builds one `TopoRef` per `SelectedPick`
  (task 5.3): the name, `RefSelector::Single`, the stored fingerprint, and
  `adjacency` left empty for now (fingerprint repair covers the MVP). `Done` emits
  `SetTarget(Edges(refs))`, clears pick mode and selection.

- [x] **Region picking for extrude:** `Pick regions` requires the extrude to reference a
  sketch; the app enters the sketch display (session `EnterSketch` on the referenced
  sketch, but with `pick_mode: Regions` and the drawing toolbar hidden: add
  `region_pick_for: Option<Uuid /*extrude step*/>` to the app state). Clicking inside a
  region (`cursor_on_plane` + `RegionMesh` hit: point-in-region via the region's
  triangles, reuse `ray_triangle` on the lifted cursor ray) toggles it in a
  `picked_regions: Vec<RegionRef>` list on the plugin state, each entry storing the
  click point as `probe` and the region's `boundary`. Highlight picked regions with the
  selected color. `Done` emits `EditExtrude(SetRegions(Regions(list)))` (empty list =
  `All`), leaves sketch display.

- [x] Delete the remaining hardcoded demo geometry from `App::new` (start with an empty
  project: no document contents besides one empty `ModelingModule` data). Keep
  `square_xy()` only if a test uses it; otherwise remove.

**Acceptance criteria:**
- [x] Manual end-to-end **from an empty project**: add sketch → draw closed profile →
      add extrude → set depth 0.5 → add a second sketch on the XY plane (face and
      offset planes arrive in phase 8; the base plane works because the cut prism
      passes through the body) → draw a circle overlapping the solid footprint →
      add extrude, mode Subtract, pick only the circle region → add fillet, pick two
      edges, radius 0.05. Model shows the expected part. Report the walkthrough
      result honestly.

**Verify:** manual walkthrough + `cargo make verify`

**Commit:** ``feat(cadara): add parameter panels with edge and region picking``

---

### Task 7.3: Step error surfacing

**Goal:** Failed steps are visible, not silent.

**Files:** `scene_nodes.rs` (`RichMesh` carries errors),
`crates/cadara/src/lib.rs` (tree badges).

**Steps:**

- [x] Add `pub errors: Vec<StepError>` to `RichMesh`, copied from `BuiltModel` in
  `rich_mesh`. The update node mirrors them into
  `ModelingViewportState.step_errors: Vec<StepError>` (cheap clone, small vec) so the
  app polls them with the rest of the plugin state.

- [x] Tree rows whose step id appears in `step_errors` show a warning marker (`!` text
  styled red/orange) and the panel shows the error message(s) verbatim under a
  "Problems" heading.

- [x] Test (modeling-workspace): `rich_mesh` of a `BuiltModel` from a walk with a
  dangling extrude carries exactly one error naming the extrude step.

**Acceptance criteria:**
- [x] Deleting a sketch that an extrude references marks the extrude step in the tree
      and the model shows the remaining geometry (walk-continues behavior from phase 2).

**Verify:** `cargo nextest run -p modeling-workspace` then `cargo make verify`

**Commit:** ``feat(cadara): surface step errors in the feature tree``

---

### Task 7.4: Save and load

**Goal:** Projects persist to disk (native; WASM deferred).

**Files:** `crates/cadara/src/lib.rs` (+ `src/ui/files.rs`), root `Cargo.toml`
(`rfd = "0.15"` workspace dep, MIT, native-only under
`[target.'cfg(not(target_arch = "wasm32"))'.dependencies]` in cadara's Cargo.toml).

**Steps:**

- [x] Serialization format: JSON via `serde_json` (already a workspace dep), extension
  `.cadara`. Save: `serde_json::to_vec(&self.project)`. Load:
  `ProjectDeserializer { registry: &self.reg }.deserialize(&mut serde_json::Deserializer::from_slice(&bytes))`
  (the exact pattern is a doctest at the top of `crates/project/src/lib.rs`, follow it).

- [x] UI: `Save` / `Open` buttons in a top row (with the toolbar). Native:
  `rfd::FileDialog::new().add_filter("CADara project", &["cadara"]).save_file()` /
  `.pick_file()` on the iced main thread is acceptable at this stage (blocking dialog;
  note `// ponytail: blocking dialog, switch to rfd async + iced Task if it bothers`).
  On load: replace `self.project`, rebuild the view, reset `data_uuid` by looking up
  the first `ModelingModule` data (`open_data_by_type` on the first document), reset
  session state (leave sketch mode, clear selection). A load failure shows a status
  line message, never panics: wrap in a function returning `Result<(), LoadError>`
  (`thiserror`, variants for io and format).
  Under `cfg(target_arch = "wasm32")` the buttons are hidden.

- [x] Round-trip test (`crates/cadara/tests/persistence.rs`): build a project with one
  of each step kind in code, serialize, deserialize through `ProjectDeserializer`,
  assert the step list and a rebuilt `shape().mass()` match the original within
  `1e-9`.

**Acceptance criteria:**
- [x] Manual: save, restart the app, open, the model and feature tree are back.
- [x] Round-trip test green.

**Verify:** `cargo nextest run -p cadara persistence`, manual run, `cargo make verify`

**Commit:** ``feat(cadara): save and load projects``

---

### Task 7.5: Undo and redo

**Goal:** Ctrl+Z / Ctrl+Shift+Z (and Ctrl+Y) in model mode.

**Files:** `crates/cadara/src/lib.rs`.

**Steps:**

- [x] `Project::undo()` / `Project::redo()` exist and are session-scoped (see
  `crates/project/tests/undo_redo.rs` for exact semantics, including that structural
  changes from before `reset_session()` are protected). Call `reset_session()` after
  loading a file so undo cannot unwind the load.

- [x] Subscribe to keyboard events (`iced::keyboard::on_key_press` in
  `App::subscription`, merged with the tick via `Subscription::batch`): Ctrl+Z →
  `Message::Undo`, Ctrl+Shift+Z / Ctrl+Y → `Message::Redo` (Cmd on macOS: match
  `Modifiers::COMMAND` too). Handlers call undo/redo then rebuild the view. Also add
  small toolbar buttons for both.

- [x] While in sketch mode, an undo of a sketch change must re-solve nothing (data is
  explicit coordinates, phase 3 decision pays off here): just rebuild the view; the
  overlay follows.

- [x] Manual test list (report results): draw two lines, Ctrl+Z removes the second
  (line entity + its point(s)). One drain batch = one undo step: `apply_changes`
  groups every change of one `ChangeBuilder` into a single log entry
  (`crates/project/src/lib.rs:742`) and `undo` cancels one entry, so the batch from
  task 6.2 must go through **one** `ChangeBuilder`.

**Acceptance criteria:**
- [x] Ctrl+Z after a rename restores the old name; Ctrl+Z after a point drag restores
      the geometry; redo reapplies. Report observed granularity.

**Verify:** manual + `cargo make verify`

**Commit:** ``feat(cadara): wire undo and redo``

---

## Phase exit criteria = MVP definition

All manual walkthroughs reported working:

- [ ] From an empty project: sketch → constrain → multi-region select → extrude →
      subtract → fillet by picked edges.
- [ ] Edit the first sketch afterwards; the fillet and the subtracted region survive
      (topological naming + region references, the point of this whole plan).
- [ ] Save, reopen, continue editing. Undo/redo work.
- [ ] `cargo make verify-all` green (includes the slow occara comparison tests).

## After the MVP

Continue with [08-small-part-features.md](08-small-part-features.md) before calling the
application useful for small real parts. Assemblies, shared/multi-user selection via
`SharedData`, WASM file persistence, GPU picking, and units/parameter expressions remain
outside this plan.
