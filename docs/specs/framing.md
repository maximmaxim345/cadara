# Framing the view

Scope: when the camera frames the scene on its own (Fit, a dialog opening
or closing, a sketch, a typed value) and the free area it frames into.
Gestures, the view cube and its menu are in `ux-core.md` sections 1 and 4,
the saved view in `saved-format.md` section 6.

Where this file says animated, the camera jumps instead for a user who asked
their system for less motion (`ux-core.md` 6.8).

## The free area

- Framing fits what the view draws into the area the floating panels
  leave free: the header, the left column, the open dialog, the view cube
  and its `View ▾` button, and the suggestion bar, which framing counts as
  covered in every mode (`ux-core.md` section 3.1), in sketch mode with the
  Phone tool strip (`Layout::with_strip`), and while an exploded view shows
  with its slider (`Layout::with_controls`).
- `F` or Fit in the `View ▾` menu frame the scene beside the view cube or,
  when that leaves more (a window held upright), below it and its `View ▾`
  button (`view_frame::column_insets`).
- The free area of an open dialog is beside or below the view cube and its
  `View` button, whichever shows the scene largest next to the dialog,
  judged by the shape of the box around it seen from the camera's
  direction (`view_frame::dialog_insets`).
- On a phone the free area while no dialog shows leaves out the room the
  card of a lesson takes once opened, beside or below it, whichever leaves
  more, also while it is folded (`Layout::opened_card`). A sheet leaves no
  such room.
- A bottom sheet counts the floating buttons on its edge as covered.
- In History the timeline counts as covered in the suggestion bar's place,
  and opening, stepping and leaving History never frame (`history.md`).
  The dialog of a merge review counts as covered as well. Another document it
  shows for the first time moves clear of the panels, zooming out only where
  it is too large (`branches.md` section 6).
- The card of a guided lesson counts as covered with the view cube it
  lies under, except in a sketch and on a phone (`lessons.md` section 4, `Layout::card`).
  So does the card of a goal, also in a sketch (`goals.md` section 3).

## A document opening

- A document opens in its saved view (`saved-format.md` section 6). Without
  one it opens with the scene framed from the default direction, also when
  that is a sketch without a body, or when a step's dialog comes back with it,
  which then frames beside the dialog.

## A dialog opening

- A dialog that opens (a step's, the sketch's or its pattern's, Section,
  Measure, Flat pattern with its flat sheet, Material, Export, Insert, Move, Joint)
  frames the scene once its size is known, animated
  and keeping the view direction, when what the view draws reaches under
  the header, the left column, the dialog or the view cube at their
  measured sizes (`view_frame::covers`, `navigation::fit_if_covered`).
- Insert also counts the arrows that move the new part: when one ends under a
  panel or out of the view, the view pans until the arrows and the scene lie
  in the free area, zooming out where they don't fit
  (`FitIfCovered::arrows`).
- The size is the one the dialog has when the framing happens, also for a
  sheet that grows to its short height in the frame after it first shows.
- When the user zoomed since the last automatic framing, it only pans, at
  that zoom, and only when a panel covers what the step adds or removes or
  the handle of its number, or they lie out of the view
  (`navigation::uncover_draft`). It pans the scene into the free area when
  the scene fits there, else the step with its handle, and of a step too
  large for the free area, or reaching behind the camera, the handle. A step
  and a handle that both show leave the view as it is.
- A dialog that draws no step of its own, like Section, Measure or a step without its
  picks, pans the scene into the free area at the user's zoom, unless the
  scene reaches behind the camera or past its far plane.
- Measure leaves a close-up as it is, also when it closes: at a zoom the user
  chose, a scene that doesn't fit the free area or reaches behind the camera
  moves nothing (`FitIfCovered::keep_close_up`).
- A press or wheel scroll drops the framing, a camera turn postpones it
  until the turn ends, and preview rebuilds never frame.
- Closing the dialog of the first body frames the scene automatically.
- A pick that changes a complete sketch pattern, and the release of the
  sketch Offset handle, frame the same way when its copies reach under a
  panel, the suggestion bar or out of the view, zooming out when they don't
  fit at the user's zoom (`PartWorkspace::request_sketch_fit`).
- The preview of a DXF import (`dxf-import.md`) frames the same way after each
  choice and when its dialog closes, and also when the sketch shows in less than half of the free area both
  ways, unless the user chose the zoom.
- A Joint draft that gets both snaps moves the view only when the moved
  part reaches under a panel or out of the view: it pans the scene into the
  free area when it fits there, frames it at a zoom framing chose, else
  pans the moved part in, and keeps a close-up the moved part doesn't fit
  (`view_frame::request_moved_fit`).
- An Assembly undo or redo that puts parts elsewhere moves the view the
  same way for those parts, the suggestion bar counted, once they build
  (`AssemblyWorkspace::history_fit`), also when it brings back the only
  part (`Inbox::body_from_history`).
- An undo or redo that brings a body back into an empty Part keeps the view,
  so undoing a part to its start and redoing it ends at the view it began
  with (`Inbox::body_from_history`). The next first body the user makes
  frames as usual.
- Accept of the Explode dialog and opening an exploded view's eye do so for
  the parts it moves, zooming out where they don't fit. The dialog itself,
  `Put together` and closing an eye move no camera (`assembly.md` section
  12).
- A file imported into the document on screen pans the scene into the free
  area once it is built, zooming out only when it doesn't fit
  (`view_frame::request_idle_fit`).
- The Interference panel frames like a dialog once per opening, when the
  first result of that opening lands or its check is stopped, beside the
  panel at the size it then has, at once when that result lands in the
  frame the panel opens in. Nothing frames while it says "Checking", later
  results of the same opening never frame, and it coming back after a
  dialog that showed in its place counts as an opening. Selecting a row
  brings both of its parts into the free area when one lies under a panel
  or out of the view, and frames the scene when they don't fit there at the
  user's zoom (`Analysis::bring_pair_into_view`, `interference.md`).
- A dialog moving between a floating dialog, a bottom sheet and a side
  sheet, and a sheet collapsing, opening, growing or shrinking, frame the
  scene again.

## A dialog closing

- A dialog that closes (`view_frame::DialogFrame`), accepted or cancelled,
  frames the scene again in the free area it leaves, zooming in too, when
  the view was framed beside the dialog and still shows what that framing
  left (`FitIfCovered::closed`,
  `ModelingViewportState::framed_beside_dialog`). It is a new framing of
  what the view then draws, in the direction the camera looks, never a
  camera remembered from before the dialog.
- After the user panned, zoomed or orbited beside the dialog, and when the
  dialog opened without moving the view, closing it only pans the scene out
  from under the panels and the suggestion bar coming back
  (`view_frame::idle_covers`) at the zoom it has, zooming out only when the
  scene is too large for the free area at a zoom framing chose and never in
  (`FitIfCovered::pan_first`).
- A window moving between the places of a dialog (floating, bottom sheet,
  side sheet) while no dialog shows pans the scene out from under the
  panels and the suggestion bar like the second rule, never zooming in.
- Leaving a sketch turns back to the view from before it (also for a
  sketch reopened after a relaunch) and frames the scene. While the model
  with the finished sketch still builds, it turns back at once and frames,
  animated, when that model shows. A press or wheel scroll before then
  drops the framing. A face view comes back orthographic until the next
  orbit, like after a face click.

## A window changing its size

- A window that gets another size brings the scene back out from under the
  panels, the open dialog, the suggestion bar and the edges of the view
  (`view_frame::DialogFrame::request`, `FitIfCovered::resized`): it pans at
  the zoom it has when the scene fits the free area there, and frames it
  when it doesn't. A scene that stays in the free area doesn't move.
- While sketching, a window that gets lower, like a phone turned on its
  side, keeps the sketch at its size in pixels as far as it fits the free
  area, else frames it like a sketch opened there. An empty sketch is
  framed as on entering it.
- The view learns its new size a few frames before the shell lays out the
  panels for it, so the request waits until both agree
  (`view_frame::laid_out`).
- Every further size starts from the view before the first one
  (`ViewState::before_resize`), so a window made smaller and larger again
  shows what it showed before, and one only made larger never zooms in.
- It does so only while the camera shows what framing left
  (`ModelingViewportState::view_is_framed`). A view the user panned, zoomed
  or orbited to stays as it is until the next framing, Fit for example,
  and so does the saved view a document opens with.
- A window that only changes its height after a touch keeps the view, as a
  browser shrinks the page while its on-screen keyboard is open.
- What is typed on that keyboard is framed into the room above it. Once the
  window has its height back, the view returns, animated, to the one from
  before the keyboard and follows what was typed again by the same rules,
  now with all the room (`keyboard_view.rs`). So a part or a sketch looks as if
  the value had been typed without the keyboard.
  - It does so only when framing moved the view meanwhile. After a drag, a
    pinch, a turn, `F` or the view cube the view stays as the user left it.
  - When another dialog showed or the dialog closed meanwhile, the scene is
    framed as after a dialog that closes.
  - The keyboard counts from 100 px of height on, since the bars of a browser
    come and go too. A window that gets another width meanwhile, like a phone
    turned on its side, follows the rules above.

## Sketches

- Entering a sketch aligns the camera orthographically onto the plane and
  frames the scene into the free area once the sketch dialog has its size,
  the dimension values the user placed counted with the sketch's curves
  (`SceneBoundsNode`), so a reopened sketch shows them clear of the
  suggestion bar.
- An empty sketch puts its origin at the center of the free area, which in
  sketch mode also leaves out the suggestion bar, at 4 px per mm, held
  between 100 mm and 200 mm across the free area's shorter side.
- The camera realigns whenever the active sketch's resolved frame changes.
- Once a typed dimension, or a shape placed with typed sizes, shows, the
  view zooms out (animated) when the curves it changed or added leave the
  free area, until they fit, holding the shape's fixed point still: the
  first point of a typed shape, else the changed point that moved least.
  It zooms about the free area's center instead when that point lies near
  or outside the free area's edge, so that holding it would zoom out more
  than 1.5 times as far (`sketch_follow.rs`). Curves that moved by less
  than half a pixel count as unchanged.
- Show free (`sketch.md` section 2) pans the free points and curves, with
  the marks around the points, into the free area when they reach under a
  panel or the suggestion bar or out of the view, zooming out only when
  they don't fit at the user's zoom.
- It never zooms in and never moves for a change that stays in the free
  area, and a parameter never moves the camera. A press or wheel scroll
  before the change shows, or 1 s without it, drops the wait.

## Typed values

A value kept in a value box or dialog field moves the view only when what
the draft adds or removes reaches under a panel or out of the view
(`ux-core.md` section 2.4.1).
