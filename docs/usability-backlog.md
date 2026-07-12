# Usability backlog

Running list of usability gaps and polish items found while testing the app
like a user (both experienced CAD users and novices). Ordered roughly by
impact. Check items off (and delete them) as they land; add new findings at
the fitting priority.

## High: core workflow feel

- [ ] **Assembly mates on geometry**: mates currently relate instance
  origins (fixed / fastened / axis distance on translations); real mates
  reference faces/edges across documents and need rotations. Requires
  cross-document topological references.
- [ ] **True pending previews**: the preview tints the committed result of
  the selected step; the mockup previews the not-yet-committed result while
  typing a new depth. Needs a preview slot in the walk.
- [ ] **Parts panel** listing bodies with visibility eyes: needs per-body
  identity through the walk (`New Body` mode itself is done; bodies live
  as compound members without names of their own yet).

## Medium: discoverability and safety

- [ ] **Document tab close button** per `modeling.png`: needs a safe
  close flow (prompt on unsaved changes) before the ✕ can act.
- [ ] **Custom window chrome**: the mockups draw the tab strip in the
  title-bar region with an in-app window close. Requires an undecorated
  window plus drag/resize handling; the strip currently sits flush below
  native decorations.
- [ ] **Project/collection descriptions, tags, members** (`collection.png`,
  `project.png` side panels): need project-level metadata storage; cards
  currently show only name and collection.
- [ ] **Rollback rebuild cost**: dragging the bar rebuilds the walk on
  every row change with no per-step caching; fine for small trees, will
  need walk caching for big ones.
- [ ] **Hover highlight in sketch mode**: entities/points under the cursor
  should highlight before clicking, like model faces/edges do.
- [ ] **Open on the home view** once the projects browser has settled
  (Notes.md wants the overview as the start page; the debug driver and
  muscle memory currently assume the modeling view).

## Low: polish

- [ ] Sketch panel "Plane: Datum" should name the datum step.
- [ ] Panel drag handles (mockups show movable floating panels).
- [ ] Step rename field is always visible below the tree; mockups imply
  rename-in-place on the tree entry.
- [ ] Region picking on touchpads: region toggle requires a sub-4px
  press-release travel; consider a small tolerance bump if users report
  missed picks while zoomed out.
- [ ] Cursor moves over floating panels still update viewport hover
  highlights behind them (visual noise only, clicks are shielded).
- [ ] Home search only filters the current page; the mockup implies
  project-wide search.

## Recently fixed (context for the items above)

- Assemblies: an assembly document places part documents of the same
  project with translation offsets and mates (fixed, fastened, axis
  distance); a deterministic relaxation solves positions and the
  viewport rebuilds placed parts from the live project view, so part
  edits update every assembly instantly.

- Presses and wheel scrolls over any floating layer no longer reach the
  viewport (`icara::shield`); a release without a viewport-seen press no
  longer places tool points (tab-bar clicks drew rectangles before).
- Deleting the sketch being edited leaves sketch mode.
- Constraints are a captioned glyph+label toolbar group with the solver
  status beside it; viewport H/V markers render as bare glyphs that only
  gain chrome when hovered/selected.
- Window-top tab strip flush with the header band, active tab merges
  into it; header padding removed.
- Design tree rollback bar: rail dot, arrow marker, and a draggable
  six-dot handle; steps past the bar grey out and the walk stops at the
  bar (per-session). New steps insert at the bar.
- Document titles: stored per document, title box above the tree renames
  in place, the tab shows the live name.
- Adjacent picked regions union into one profile before extruding:
  square-plus-circle extrudes to a seamless 6-face box (no seam edges to
  hinder chamfers). Applies to extrude/revolve/sweep.
- Region picking rebinds to another sketch when its region is clicked.
- Projects tab: overview (recent projects, collections, learning-center
  placeholders), collection pages with new-project cards, project
  overview listing part documents with open/new-part, breadcrumb and
  search. Projects live as `.cadara` files under `~/CADara` (or
  `$CADARA_PROJECTS_DIR`), collections are its subfolders.
- Loading or switching projects rebinds the viewport plugin to the new
  data id (loading crashed the pipeline before); Save writes back to the
  known file without a dialog.
