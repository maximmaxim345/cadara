# Usability backlog

Running list of usability gaps and polish items found while testing the app
like a user (both experienced CAD users and novices). Ordered roughly by
impact. Check items off (and delete them) as they land; add new findings at
the fitting priority.

## High: core workflow feel

- [ ] **Pending-step previews with Accept/Cancel** (`docs/mockups/extrude.png`).
  Steps currently commit live with default parameters. The mockup flow is: a
  dialog opens, the viewport shows a tinted preview of the pending result
  (green additive, red subtractive), nothing commits until Accept. Needs a
  preview slot in the walk (build with the pending step applied but
  uncommitted) and tinted rendering.
- [ ] **Icon toolbars with text labels beneath each icon** and a group label
  above each toolbar group ("Document", "Create"), per the mockups. Simple
  placeholder glyphs are fine for now; the text label below is the
  load-bearing part.
- [ ] **Design tree per mockup**: per-step icons, per-step visibility (eye)
  toggle, timeline rail connecting steps, steps after the rollback point
  greyed (`docs/mockups/extrude.png`, `modeling.png`).
- [ ] **Show pickable regions whenever an extrude step is selected**, not
  only after pressing "Pick regions". A user should see what is selectable
  before committing to a mode.
- [ ] **Value inputs with units** ("10mm"), commit on focus loss, and live
  preview updates while typing (ties into previews).

## Medium: discoverability and safety

- [ ] **Region count during picking**: the extrude panel shows the stored
  region selection, not the in-progress picked count. Update live while in
  pick mode.
- [ ] **Escape cancels** the active pick mode / drawing tool; general
  keyboard shortcuts (Cmd+Z works, little else).
- [ ] **Subtract extrude from a face requires a negative depth** to cut into
  the body. Novices expect subtract to default into the material. Consider
  flipping the default direction for subtract, or a direction toggle.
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
