# Debug driver messages

`msg NAME` lines in a `CADARA_DEBUG_DRIVER` command file dispatch application
messages by name. The protocol, a typical session and the lessons learned are
in `CLAUDE.md`. See `debug_message` in `crates/cadara/src/debug_commands.rs`
for the shell's messages and `run_debug_message` in
`crates/cadara/src/part/debug.rs` for the Part workspace's, which the shell
asks for every name it does not know. On macOS the driver keeps the system from throttling the
app while it idles, so commands and shots stay fast with a hidden window.

## General

`msg add:sketch`, `msg plane:yz`, `msg tool:circle`, `msg value:0.8`,
`msg extent:blind`, `msg field:edges`, `msg clear:profiles`, `msg finish` (or
`msg accept`), `msg cancel`, `msg escape`, `msg undo`, `msg redo`, `msg save`,
`msg fit`, `msg lookat`, `msg view:<front|back|top|bottom|left|right|iso>`.

`msg value:X` types into the draft dialog's first number field,
`msg value:NAME=X` into the field labelled NAME (e.g. `value:spacing=5`,
`value:rotate_z=45`, `_` types a space).

`msg field:NAME` and `msg clear:NAME` take the selection field names
`profiles`, `endface`, `edges`, `faces`, `axis`, `centers`, `base`,
`features`, `bodies`, `mirror`, `paxis`, `pdir`, `path`, `sections`, `body`, the
reference image's `plane`, and the joint snaps `moving` and `fixed`.

`dump` logs how the document and the selection fit each tool
(`debug dump tools:`): `Complete` or `Partial` with what the tool drops of
the selection, or `Invalid` with why its button is greyed.

## Camera

`msg cube:<region>` clicks the view cube through real viewport input, naming
a face, edge or corner by its faces joined with `-` (`front`, `top-front`,
`top-front-right`). It logs an error when the region faces away. `dump` logs
the cube's square, the region under the cursor and the camera's yaw, pitch
and projection. Cube clicks and `msg view:` animate the camera for a third of
a second, so wait before a `shot`. `msg projection` (or key `o`) toggles
orthographic and perspective projection outside sketch mode.

## Steps

`msg add:NAME` takes `sketch`, `extrude`, `fillet`, `chamfer`, `hole`,
`datum`, `shell`, `revolve`, `sweep`, `loft`, `pattern`, `insert`, `joint`
and `move`. The Move dialog starts on the picked or only body,
`msg field:body` then takes the body of the next face clicked, and the
manipulator or `msg value:x=<mm>` / `msg value:rotate_z=<deg>` place it.
`msg plane:face` puts the new sketch on the picked face.
`msg extent:<blind|symmetric|through|toface>` and
`msg emode:<add|subtract|newbody>` set the Extrude options.
`msg raxis:<x|y|z>` sets a Revolve's origin axis.
`msg ptype:<mirror|linear|circular>` sets the Pattern type,
`msg psource:<features|bodies>` what it copies (and picks into that field),
and `msg pnewbody` toggles New body for copied bodies.
`msg looksright` presses Looks right beside the selected step's
"A pick was repaired from its neighbors" warning, keeping the repaired picks.

Value handles: a previewed Extrude (Distance or Symmetric), Revolve, Fillet,
Chamfer or Shell shows a drag handle on its number (an arrow, or a knob on
the Revolve arc). `dump` logs its number, value and `grab` point: drag it
with `move`/`press`/`move`/`release` split over several command files. Drags
snap to 1 mm or 15 degrees, Shift drags freely.

## Design panel

`n` counts steps from the top. `msg row:<n>` selects a row (a selected
sketch draws through the model), `msg eye:<n>` clicks its eye, `msg select:<n>`
or `msg edit:<n>` opens its step like Edit in its menu (a sketch in sketch
mode), `msg menu:<n>` opens its context menu, `msg rename:<n>`, `msg renametext:<text>` and
`msg renamecommit` rename it, and `msg treekey:<up|down|enter|f2|delete|h>`
sends a tree key. `msg delete` deletes the selected row. `msg title_menu`
opens the document title menu, `msg docrename`, `msg docname:<text>` and
`msg doccommit` rename the document. `msg part:<n>`, `msg parthide:<n>`,
`msg partrename:<n>` and `msg partmenu:<n>` select, hide or show, rename, or
open the menu of the n-th part.

## Projects tab

`msg newproject:<collection>` (creates and shows an empty project),
`msg newdoc` (new Part in the shown project, opened in a tab,
`msg newdoc:<folder>` inside that folder), `msg newassembly` and
`msg newassembly:<folder>` (the same for a new Assembly, which shows only its
empty state for now), `msg newdocmenu` and `msg newdocmenu:<folder>` (open the
`+ New document` menu at the cursor, Enter then picks Part), `msg openproject:<n>` (n-th listed
project), `msg renameproject:<n>` (starts renaming the n-th listed project,
then `msg draft:<name>` and `msg submitdraft`), `msg newfolder:<name>`, `msg expand:<folder>` (toggles a folder
row), `msg opendoc:<n>` (n-th document of the shown project by name),
`msg nav:<breadcrumb index>`, `msg home`, `msg tab:<n>` (0 is Projects),
`msg closetab:<n>`, `msg draft:<text>` and `msg submitdraft` for in-place
name fields (`_` types a space), `msg search:<text>`, `msg searchdown` and
`msg searchenter` for the header search. `msg exportproject:<n>:<path>`
writes the `.cadara` archive of the n-th listed project to `path` without
the save dialog, and `msg importproject:<path>` imports a `.cadara` archive
without the picker. `msg quit` closes the window like the close button,
writing pending changes and open drafts first. `msg importstep:<path>`
imports a STEP file as a new document in the shown project and folder,
like `Import STEP…`, and opens it. `msg attach:<path>` adds the bytes of a file as an
attachment of the shown project, logging its id, and `dump` lists the shown
project's attachments as held or missing and logs the data of the tab on
screen with its kind (`Part`, `Assembly`, or `none` for a document that lost
its content).

## Sketch

`msg tool:<select|line|rect|circle|arc|trim|project|extend>` picks a tool,
`msg constraint:<name>` presses a Constrain button (e.g.
`constraint:parallel`, `constraint:concentric`), `msg dim:<n>` opens the n-th dimension's value,
`msg dimval:<value>` and `msg dimcommit` type and commit it, `msg selcon:<n>`
selects the n-th constraint and `msg delcon` deletes it. `msg hovercon:<n>`
hovers the glyph of the n-th constraint of the active sketch, highlighting
its geometry like a real hover. `dump` lists each constraint of the active
sketch with its number, kind and `driving` or `driven`.

`msg value:offset=<mm>` types into the sketch dialog's Offset from plane field
and `msg offsetcommit` commits it, like Enter.

Sketches slice the model at their plane (the dialog's Slice checkbox,
`msg slice` / `msg slice:off`, kept for the session).

`msg tool:project` (or key `p`) arms Project: clicking a model edge projects
it into the active sketch, a planar face all its edge loops. It stays armed
until Esc.

Patterns: `msg spattern:<mirror|linear|circular>` presses a Pattern button
(opening the pattern dialog, or switching its type), `msg
spfield:<curves|direction|direction2|center|line>` activates a pick field,
then clicks on sketch geometry go to it. `msg value:count=5`,
`msg value:spacing=8`, `msg value:count_2=3`, `msg value:spacing_2=6` and
`msg value:angle=90` type into its number fields, `msg flip` presses Flip,
`msg spsecond` / `msg spsecond:off` toggles Second direction and
`msg spspread:<total|step>` sets Spread. `msg accept` and `msg cancel` close
the pattern dialog first. `msg selpat:<n>` selects the glyph of the n-th
pattern of the active sketch (then `msg delcon` deletes the pattern) and
`msg editpat:<n>` reopens its dialog. `dump` logs every pattern with its
copy count, and the open dialog's field and what blocks Accept.

## Joints and inserts

`msg add:joint` (or `msg joint`) opens the Joint dialog,
`msg jtype:<rigid|revolute|slider>` sets the motion, `msg flip` toggles Flip,
and `msg value:offset=<mm>` / `msg value:angle=<deg>` set the numbers. `dump`
also logs the snap under the cursor, the joint fields and which inserts are
grounded.

`msg add:insert` (or key `i`) opens the document picker, `msg insert:<n>`
opens it with the n-th document of the project by name selected,
`msg insertsrc:<n>` inserts that document right away,
`msg insertbody:<n>:<b>` inserts its b-th body (oldest first), and
`msg ground` toggles Grounded. `msg move:<n>` opens the placement of the n-th
insert step, `msg move` (or key `m`) that of the insert a face or edge picked
in the viewport belongs to. A drafted insert that is not grounded shows the
manipulator: drag its arrows, rings or center square with
`move`/`press`/`move`/`release`. `dump` logs each insert's placement and
world bounds, and the manipulator's handle under the cursor and drag value.

## Reference images

`msg image:<path>` opens an Image draft with the PNG or JPEG file at `path`,
without the file picker, and offers planes: `msg plane:<xy|yz|xz>` or a click
on a planar face picks one. `msg value:<x|y|rotation|width|opacity>=<value>`
sets the numbers and `msg flip` toggles Flip. Once it has a plane, the draft
shows the manipulator in the image's plane: its two arrows, the ring about
the normal and the center square drag with `move`/`press`/`move`/`release`.
`msg calibrate` starts or stops calibrating: two clicks on the image's plane,
then `msg value:distance=<mm>` and `key Enter` scale the image about the first
click. `dump` logs each image's corners and opacity and the calibration's
points and measured distance.

## Section, Measure and Export

`msg section` (or key `v`) opens or closes the Section Analysis panel.
Closing it keeps the cut (a chip at the top right edits or removes it) until
`msg section:off`, `msg section:<xy|yz|xz>` opens it cut along that origin
plane and `msg section:pick` picks the plane in the view again. While it is
open, `msg value:offset=<mm>` sets the offset and `msg flip` hides the other
side.

`msg measure` (or key `u`) opens or closes the Measure panel. Its picks use
`PickMode::Measure`: faces and edges, or a snap point when the cursor is
within 16 px of it.

`msg export` opens the Export dialog, `msg export:<step|stl|3mf>:<path>`
writes that file right away with the open dialog's refinement and part.

## Parameters

`msg addparam:<name>=<expression>` adds a row through the panel's own editing
(`_` types a space), `msg editparam:<name>` opens a row for editing,
`msg paramname:<text>`, `msg paramexpr:<text>` and `msg paramcommit` type
into and save it, `msg delparam:<name>` deletes (or asks first when steps use
it, `msg confirmdelparam` answers), `msg showuses:<name>` highlights the using
steps and `msg parammenu:<name>` opens the row menu. Number fields take
expressions: `msg value:depth*2`, `msg dimval:width`, then `key Tab` takes
the first completion shown under the field. `msg units:<mm|cm|m|in|deg|rad>`
sets the document units.
