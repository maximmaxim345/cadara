# Usability backlog

Running list of usability gaps and polish items found while testing the app
like a user (both experienced CAD users and novices). Ordered roughly by
impact. Check items off (and delete them) as they land; add new findings at
the fitting priority.

## High: core workflow feel

- [ ] **In-viewport dimension labels and edit fields**: dimension values
  (radius, distance) should render next to their leader lines in the
  viewport and be editable there. The panel-side pills are hard to find.
  Needs in-viewport text rendering.
- [ ] **Constraint glyphs in the viewport** next to the constrained
  geometry (non-overlapping placement), so users see what is constrained.
  Same text-rendering dependency as above.
- [ ] **Design tree per mockup**: per-step visibility (eye) toggle,
  timeline rail connecting steps, steps after the rollback point greyed
  (`docs/mockups/extrude.png`, `modeling.png`). Icons are done.
- [ ] **Value inputs with units** ("10mm"), commit on focus loss, and live
  preview updates while typing.
- [ ] **True pending previews**: the preview tints the committed result of
  the selected step; the mockup previews the not-yet-committed result while
  typing a new depth. Needs a preview slot in the walk.

## Medium: discoverability and safety

- [ ] **Regions across several sketches**: an extrude binds to one sketch;
  clicking a region of a different sketch during picking should reassign
  instead of doing nothing.
- [ ] **Drag preview lags solver radius changes**: while dragging, circles
  render with their stored radius; the adjusted radius appears only on
  release. Preview radii need to flow through the overlay tessellation.
- [ ] **New Body extrude mode** (mockup shows Add / Subtract / New Body) and
  a Parts panel listing bodies with visibility eyes.
- [ ] **Hover highlight in sketch mode**: entities/points under the cursor
  should highlight before clicking, like model faces/edges do.
- [ ] **Multiple sketches in extrude picker**: region picking is scoped to
  one sketch; combining regions of several sketches is undefined UX.

## Low: polish

- [ ] Sketch panel "Plane: Datum" should name the datum step.
- [ ] Dimension pills (`Distance 1.042`) should open the edit field on the
  spot rather than a separate input appearing at the row end.
- [ ] Panel drag/collapse (mockups show collapsible panels with chevrons).
- [ ] Tab bar: project tab with icon and close button per mockup; "Projects"
  tab is a dead button today.
- [ ] Step rename field is always visible below the tree; mockups imply
  rename-in-place on the tree entry.
- [ ] Region picking on touchpads: region toggle requires a sub-4px
  press-release travel; consider a small tolerance bump if users report
  missed picks while zoomed out.

## Recently fixed (context for the items above)

- Pick camera aspect mismatch: all click-to-world mappings were off in x.
- `ProfileLoop` orientation: region containment flaked on entity uuid order.
- Clicks on panels and disabled buttons no longer fall through into the
  viewport (opaque stack layers).
- Disabled buttons render grey; active tool stays pressed-in.
- Select-first flows: picked face becomes the sketch plane on Add Sketch;
  picked faces become boundary-edge targets on Fillet/Chamfer.
- Step buttons grey out until a sketch/solid exists for them to apply to.
- Radius (and other solved) dimensions apply: solved circle radii commit.
- Duplicate constraints are blocked at the buttons.
- Selected step tints green/red in the viewport; new steps get
  Cancel/Accept; new extrudes open region picking on the latest sketch.
- Finished sketches stay visible as curves in 3D.
- Toolbars use labeled icons with group captions; tree entries carry
  step glyphs.
- Camera is Z-up; parts stand upright in the default view.
- Blind subtracts flip into the body when they would miss it.
- Dimension values render as clickable pills in the viewport and edit
  in place.
- Escape backs out of picks/tools; region picking shows a live count in
  a dedicated strip.
- Only planar faces can host sketch planes.
- Viewport gestures re-solve the sketch, so tangent/radius adjustments
  survive drags.
