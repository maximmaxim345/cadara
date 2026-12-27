### The tools of a Part, the document in which one designs a single thing (docs/specs/ux-core.md).
### They are buttons in the toolbar at the top, each an icon with its name below it. The same names
### stand in the list of all tools and in the search of the tools, and other texts name them, so each
### tool has one name everywhere. The steps a tool makes are called "Extrude 1" or "Hole 2" in every
### language, since a project saves those names.
###
### A tool makes a step, such as an extrusion or a hole, and a Part is built from its steps in order.
### A sketch is a flat drawing on a plane. A region is an area its lines enclose. A body is a
### separate solid piece of the Part. A face is one of its surfaces, an edge the line where two
### faces meet. The selection is what the user has picked in the 3D view.

## The names of the groups of tools

# Label in small letters above the buttons Undo, Redo and Export at the left end of the toolbar,
# while no sketch is open. The buttons act on the whole document, not on one step. One word.
tools-group-document = Document

# Label in small letters above the buttons Undo and Redo at the left end of the toolbar, while a
# sketch is open. The buttons then act on this sketch alone. The noun: the drawing. One word.
tools-group-sketch = Sketch

# Label in small letters above the tools that make a step of the Part, such as Sketch, Extrude and
# Hole. One word.
tools-group-create = Create

# Label in small letters above the tools that look at the Part and change nothing, such as Section
# and Measure. One word.
tools-group-inspect = Inspect

## Headings over the tools of the group Create, in the list of all tools and in the menu of the tools that found no room in the toolbar

# Heading above the tools that make a solid from a drawing, or a drawing itself: Sketch, Extrude,
# Revolve, Sweep, Loft, Rib, Coil and Gear.
tools-heading-shapes = Shapes

# Heading above the tools Hole, Thread, Fillet and Chamfer. The last two round or cut off edges.
tools-heading-holes = Holes and edges

# Heading above the tools that change single faces of a body: Offset face, Move face, Thicken, Draft
# and Delete face. A face is a surface of a solid.
tools-heading-faces = Faces

# Heading above the tools that work on whole bodies: Shell, Lid, Combine, Split, Pattern, Move and
# Scale. A body is a separate solid piece of a Part.
tools-heading-bodies = Bodies

# Heading above the tools for parts bent from a flat sheet of metal: Contour flange, Flange and
# Convert to sheet.
tools-heading-sheet = Sheet metal

# Heading above the tools that bring in something to work with: Datum, Image and Import. Helpers are
# things, not people.
tools-heading-helpers = Helpers

## The tools of the group Create, in the order of the toolbar

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It starts a flat drawing on a plane or a flat face, which other tools turn into a solid.
# The noun. One word.
tools-sketch = Sketch

# Tip of the button Sketch while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-sketch-drops = { tools-sketch } takes one flat face or plane, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It pulls a flat shape straight into a solid, or cuts with it. The usual CAD word of your
# language. One word.
tools-extrude = Extrude

# Search words that find the tool Extrude in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. Pad and boss are the names other CAD programs give this tool.
tools-extrude-search = extrusion, pad, boss

# Tip of the button Extrude while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-extrude-drops = { tools-extrude } takes sketch regions or flat faces, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It turns a flat shape around an axis into a round solid, as on a lathe. One word.
tools-revolve = Revolve

# Search words that find the tool Revolve in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-revolve-search = lathe, revolution

# Tip of the button Revolve while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-revolve-drops = { tools-revolve } takes sketch regions and an axis, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It moves a flat shape along a path into a solid, for pipes and rails. The usual CAD word of
# your language. One word.
tools-sweep = Sweep

# Search words that find the tool Sweep in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-sweep-search = swept

# Tip of the button Sweep while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted. The curves or edges are the path.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-sweep-drops = { tools-sweep } takes sketch regions and sketch curves or edges, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It joins shapes on different planes into one solid that changes smoothly from one to the
# next. It has nothing to do with a flat under a roof. One word.
tools-loft = Loft

# Tip of the button Loft while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-loft-drops = { tools-loft } takes sketch regions, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It winds a spring, or cuts a groove, around an axis. One word.
tools-coil = Coil

# Search words that find the tool Coil in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-coil-search = spring, helix, spiral

# Tip of the button Coil while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-coil-drops = { tools-coil } takes an axis: an edge, a face, a plane or a sketch line, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes a gear with straight teeth. One word.
tools-gear = Gear

# Search words that find the tool Gear in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. They are kinds of gears.
tools-gear-search = cog, spur, pinion, involute, cogwheel, rack, ring gear, planetary

# Tip of the button Gear while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted. The pick is the place the gear is put at.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-gear-drops = { tools-gear } takes one flat face, round edge or sketch point, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes a thin wall that stiffens a body, from a line in a sketch. One word.
tools-rib = Rib

# Search words that find the tool Rib in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. They are other names of such a wall. Web has nothing to do with the internet.
tools-rib-search = web, gusset, stiffener

# Tip of the button Rib while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-rib-drops = { tools-rib } takes a sketch curve, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes a bent sheet of metal from the line of its side view. A flange is a bent up strip
# of the sheet. Two short words.
tools-contour-flange = Contour flange

# Search words that find the tool Contour flange in the search of the tools, beside its name.
# Separated by commas. They need not follow the English ones: write what people of your language
# type who look for it.
tools-contour-flange-search = sheet metal, bent sheet, bend, bracket

# Tip of the button Contour flange while things are picked in the 3D view that the tool can't all
# use. It says what the tool can take, and that it opens without the rest. "Drops" means leaves out,
# nothing is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-contour-flange-drops = { tools-contour-flange } takes a sketch curve, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It bends a new strip of sheet metal up from an edge of the sheet. One word.
tools-flange = Flange

# Search words that find the tool Flange in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. A tab is a small strip, a hem an edge folded back on itself.
tools-flange-search = sheet metal, edge flange, bend, tab, hem

# Tip of the button Flange while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-flange-drops = { tools-flange } takes edges, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It turns a solid with thin walls into sheet metal, which can be laid flat. Sheet means a
# sheet of metal, not of paper. Up to three short words.
tools-convert-to-sheet = Convert to sheet

# Search words that find the tool Convert to sheet in the search of the tools, beside its name.
# Separated by commas. They need not follow the English ones: write what people of your language
# type who look for it. To rip is to cut a corner open so that the sheet can be laid flat.
tools-convert-to-sheet-search = sheet metal, unfold, rip, bend, box

# Tip of the button Convert to sheet while things are picked in the 3D view that the tool can't all
# use. It says what the tool can take, and that it opens without the rest. "Drops" means leaves out,
# nothing is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-convert-to-sheet-drops = { tools-convert-to-sheet } takes a face, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It drills holes, also for screws, threads and nuts. The noun. One word.
tools-hole = Hole

# Search words that find the tool Hole in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. Counterbore and countersink are the wider start of a hole for the head of a screw. To tap
# is to cut a thread into a hole. A heat-set insert is a threaded brass sleeve melted into plastic.
# A D shaft is a round shaft with one flat side.
tools-hole-search = drill, counterbore, countersink, clearance, tap, screw, thread, nut, insert, heat-set insert, hexagon, D shaft, shaft, wood screw, potentiometer

# Tip of the button Hole while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted. The hole starts there.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-hole-drops = { tools-hole } takes one face or sketch points, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It cuts the thread of a screw into a round rod or hole. It is no thread of messages and no
# yarn. The noun. One word.
tools-thread = Thread

# Search words that find the tool Thread in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. A modeled thread has real grooves in the solid. Jars and bottles have a thread for their
# lid.
tools-thread-search = screw, bolt, nut, tap, helix, modeled thread, jar, lid, bottle

# Tip of the button Thread while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-thread-drops = { tools-thread } takes the round face of a rod or a hole, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It rounds edges. The usual CAD word of your language. One word.
tools-fillet = Fillet

# Search words that find the tool Fillet in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-fillet-search = round

# Tip of the button Fillet while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-fillet-drops = { tools-fillet } takes edges or faces, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It cuts edges off at an angle. The usual CAD word of your language. One word.
tools-chamfer = Chamfer

# Search words that find the tool Chamfer in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-chamfer-search = bevel

# Tip of the button Chamfer while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-chamfer-drops = { tools-chamfer } takes edges or faces, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It hollows a body out and leaves walls of one thickness. The usual CAD word of your
# language. One word.
tools-shell = Shell

# Search words that find the tool Shell in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. The faces to remove are those the hollow body is open at.
tools-shell-search = hollow, faces to remove

# Tip of the button Shell while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-shell-drops = { tools-shell } takes faces, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It tilts faces a little, so that a molded part comes out of its mold. It has nothing to do
# with an unfinished version. The usual CAD word of your language. One word.
tools-draft = Draft

# Search words that find the tool Draft in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-draft-search = taper, tilt, slope

# Tip of the button Draft while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-draft-drops = { tools-draft } takes faces and a plane, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes a lid that fits an open box, as a new body. The noun. One word.
tools-lid = Lid

# Search words that find the tool Lid in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. A snap fit holds the lid with small noses that click into place.
tools-lid-search = cover, cap, box, enclosure, snap fit

# Tip of the button Lid while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-lid-drops = { tools-lid } takes the flat rim around an opening, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It joins bodies into one, cuts one with another, or keeps what they share. One word.
tools-combine = Combine

# Search words that find the tool Combine in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. The target body is the one that changes, the tool body the one it is cut or joined with.
tools-combine-search = boolean, union, subtract, intersect, join, cut, target body, tool body

# Tip of the button Combine while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted. A row of a body is its line in the list of parts beside the view.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-combine-drops = { tools-combine } takes faces or rows of bodies, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It cuts bodies in two at a plane or a face. The verb. One word.
tools-split = Split

# Search words that find the tool Split in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-split-search = split body, divide, slice, cut in two

# Tip of the button Split while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-split-drops = { tools-split } takes bodies and a plane or face, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It repeats a hole or a whole body in a row or a circle, or mirrors it. No decoration is
# meant. The usual CAD word of your language. One word.
tools-pattern = Pattern

# Search words that find the tool Pattern in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. A feature is what other CAD programs call a step.
tools-pattern-search = array, linear pattern, rectangular pattern, feature pattern

# Tip of the button Pattern while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-pattern-drops = { tools-pattern } takes faces, edges or a body, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It moves and turns a body. The verb. One word.
tools-move = Move

# Search words that find the tool Move in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. To translate means here to move along a straight line.
tools-move-search = transform, translate, rotate

# Tip of the button Move while things are picked in the 3D view that the tool can't all use. It says
# what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing is
# deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-move-drops = { tools-move } takes a face of a body, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes bodies larger or smaller. The verb. One word.
tools-scale = Scale

# Search words that find the tool Scale in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-scale-search = resize, enlarge, shrink

# Tip of the button Scale while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted. A row of a body is its line in the list of parts beside the view.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-scale-drops = { tools-scale } takes faces or rows of bodies, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes a helper plane, axis or point that other steps start from and that is no part of
# the solid. The usual CAD word of your language. One word.
tools-datum = Datum

# Search words that find the tool Datum in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. They are the names other CAD programs give a datum.
tools-datum-search = plane, work plane, construction plane, reference plane, work axis, construction axis, reference axis, work point, construction point, reference point

# Tip of the button Datum while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-datum-drops = { tools-datum } takes flat faces or planes, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It puts a picture on a plane, to draw over it. One word.
tools-image = Image

# Search words that find the tool Image in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-image-search = canvas, picture, photo, reference image

# Tip of the button Image while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-image-drops = { tools-image } takes a flat face or plane, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It brings the solids of a file into the Part, such as a STEP file of another CAD program.
# The verb. One word.
tools-import = Import

# Search words that find the tool Import in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it. STEP and STL are kinds of files, stp is how the name of a STEP file ends.
tools-import-search = step file, stp, stl, insert file

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It removes faces of a body and closes the gap with the faces around it. Two short words.
tools-delete-face = Delete face

# Search words that find the tool Delete face in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it. To defeature is to remove details such as small holes.
tools-delete-face-search = remove face, heal, defeature, fill hole

# Tip of the button Delete face while things are picked in the 3D view that the tool can't all use.
# It says what the tool can take, and that it opens without the rest. "Drops" means leaves out,
# nothing is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-delete-face-drops = { tools-delete-face } takes faces, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It moves faces straight out or in by a distance, so a hole gets wider or a wall thicker.
# Two short words.
tools-offset-face = Offset face

# Search words that find the tool Offset face in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it. Press pull and push pull are the names other CAD programs give this tool.
tools-offset-face-search = press pull, push pull, resize hole

# Tip of the button Offset face while things are picked in the 3D view that the tool can't all use.
# It says what the tool can take, and that it opens without the rest. "Drops" means leaves out,
# nothing is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-offset-face-drops = { tools-offset-face } takes faces, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It moves or turns faces of a body, and the faces around them follow. Two short words.
tools-move-face = Move face

# Search words that find the tool Move face in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-move-face-search = move hole, rotate face, tilt face, draft angle

# Tip of the button Move face while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-move-face-drops = { tools-move-face } takes faces and an axis, drops { $dropped } of the selection

# Button in the toolbar of a Part, and the name of the tool in the list and in the search of all
# tools. It makes a new layer of one thickness on faces, for example a cover or a grip. The verb.
# One word.
tools-thicken = Thicken

# Search words that find the tool Thicken in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-thicken-search = thick, offset surface, cover, liner, grip

# Tip of the button Thicken while things are picked in the 3D view that the tool can't all use. It
# says what the tool can take, and that it opens without the rest. "Drops" means leaves out, nothing
# is deleted.
# $dropped: what of the picks stays unused, counted, for example "2 edges and 1 plane".
tools-thicken-drops = { tools-thicken } takes faces, drops { $dropped } of the selection

## Rows that only the search of the tools lists, below the tool they belong to

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a plane at a
# distance from another plane or a flat face.
tools-datum-offset = Offset datum

# Search words that find Offset datum in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-offset-search = offset plane, parallel plane

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a plane
# turned about an edge by an angle.
tools-datum-angle = Angle datum

# Search words that find Angle datum in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-angle-search = plane at angle, angle plane

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a plane
# halfway between two planes or faces.
tools-datum-midway = Midway datum

# Search words that find Midway datum in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-midway-search = midplane, mid plane

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a plane
# through three points.
tools-datum-three-points = Three point datum

# Search words that find Three point datum in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-three-points-search = plane through three points, 3 point plane

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a plane
# through an edge and a point.
tools-datum-edge-and-point = Edge and point datum

# Search words that find Edge and point datum in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-edge-and-point-search = plane through an edge and a point, line and point plane

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a plane that
# touches a round face along one line.
tools-datum-tangent = Tangent datum

# Search words that find Tangent datum in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-tangent-search = tangent plane

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for an axis
# along an edge or through the middle of a round face.
tools-datum-axis = Datum axis

# Search words that find Datum axis in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-axis-search = axis through edge, axis through cylinder, axis of a cylinder, center line

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for an axis
# through two points.
tools-datum-axis-two-points = Two point axis

# Search words that find Two point axis in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-axis-two-points-search = axis through two points, 2 point axis

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for an axis
# where two planes meet.
tools-datum-axis-two-planes = Two plane axis

# Search words that find Two plane axis in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-axis-two-planes-search = axis through two planes, plane intersection

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a point at a
# corner or at the center of a circle.
tools-datum-point = Datum point

# Search words that find Datum point in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-point-search = point at vertex, point at center of circle

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a point
# where two edges meet, or would meet if they were longer.
tools-datum-point-two-edges = Two edge point

# Search words that find Two edge point in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-point-two-edges-search = point through two edges, line intersection

# Name of a row in the search of the tools, below the tool Datum. It opens the tool for a point
# where an axis or edge goes through a plane.
tools-datum-point-axis-and-plane = Axis and plane point

# Search words that find Axis and plane point in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-datum-point-axis-and-plane-search = point at edge and plane, line and plane intersection

# Name of a row in the search of the tools, below the tool Pattern. It opens the tool for copies
# around an axis.
tools-circular-pattern = Circular pattern

# Name of a row in the search of the tools, below the tool Sketch. It brings the lines of a DXF
# file, a flat drawing of another CAD program, into a new sketch.
tools-import-dxf = Import DXF

# Name of a row in the search of the tools, below the tool Move. It opens the tool to move a body so
# that one of its faces lies against another. The verb.
tools-align = Align

# Name of a row in the search of the tools, below the tool Sweep. It opens the tool for a round
# shape along a path. A pipe or tube can be solid or hollow.
tools-pipe = Pipe or tube

# Name of a row in the search of the tools, below the tool Measure. It opens the box in which bodies
# get a material, such as steel, and a color.
tools-material = Material and color

# Search words that find Material and color in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-material-search = color, appearance, density, mass, weight

## Why a tool can't be used now

# Tip of a greyed tool such as Revolve, and a notice after its key: the Part has no sketch yet,
# which the tool needs.
tools-needs-sketch = Draw a sketch first

# Tip of a greyed tool such as Fillet, and a notice after its key: the Part has no body yet, which
# the tool changes.
tools-needs-body = Make a body first

# Tip of the greyed tool Combine: it needs two bodies, and the Part has none or one.
tools-needs-two-bodies = Make two bodies first

# Tip of the greyed tool Interference, which checks whether parts overlap. "Parts" are here the
# bodies of the open document, "them" are the two.
tools-needs-two-parts = Make two parts to check them

# Tip of every greyed tool while the dialog of a sketch waits for an answer. Finish and Cancel are
# what the buttons of that dialog do.
tools-sketch-open = Finish or cancel the open sketch first

## The buttons that draw in a sketch, in the toolbar while a sketch is open

# Button in the toolbar while a sketch is open. It draws a rectangle. Short for rectangle, since
# there is little room. It has a small arrow beside it that lists the other ways to draw one. One
# short word.
tools-draw-rect = Rect

# Search words that find the button Rect in the search of the tools, beside its name. Separated by
# commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-draw-rect-search = square

# Button in the toolbar while a sketch is open. It draws a circle, an ellipse or a part of an
# ellipse. It has a small arrow beside it that lists the other ways to draw one. One short word.
tools-draw-circle = Circle

# Button in the toolbar while a sketch is open. It draws a part of a circle. It has a small arrow
# beside it that lists the other ways to draw one. One short word.
tools-draw-arc = Arc

# Button in the toolbar while a sketch is open. It draws a shape with equal sides, such as a
# hexagon. It has a small arrow beside it that lists the other ways to draw one. One short word.
tools-draw-polygon = Polygon

# Search words that find the button Polygon in the search of the tools, beside its name. Separated
# by commas. They need not follow the English ones: write what people of your language type who look
# for it.
tools-draw-polygon-search = hexagon

## Notices at the bottom of the view after a key

# Notice after a key or button of another tool, while the dialog that moves lines in a sketch is
# open. "The move" is the open tool Move.
tools-finish-move = Finish the move first.

# Notice in a sketch after somebody typed a number while lines are picked and the view shows how
# long they are. A dimension is a length or angle that is set and shown at the drawing. D is a key
# and stays D in every language.
tools-dimension-selection = Press D to dimension the selection

# Notice in a sketch after somebody typed a number while the tool Dimension waits for a line or a
# point. A dimension is a length or angle that is set and shown at the drawing.
tools-dimension-pick-first = Pick what to dimension first

# Notice in a sketch after somebody typed a number while nothing takes it. A dimension is a length
# or angle that is set and shown at the drawing. D is a key and stays D in every language.
tools-dimension-press-then-pick = Press D, then pick what to dimension

# Notice on a phone after Esc or a press on back, while the dialog of a changed sketch is folded
# into a small button with the name of the sketch. "Open" means to press that button. "Cancel
# sketch" is a button in the dialog, so use the same words as there.
# $sketch: the name of the sketch, for example "Sketch 1".
tools-discard-in-dialog = Open { $sketch } and press Cancel sketch to discard the changes

## What a section view cuts along

# Name in the dialog Section, which cuts the view open to look inside: the cut lies along a face,
# and the step that made the face is gone. A face is a surface of a solid. One word.
tools-face = Face

# Name in the dialog Section, which cuts the view open to look inside: the cut lies along a face of
# the model. A face is a surface of a solid. There is little room, a long name is cut off.
# $step: the name of the step that made the face, for example "Extrude 1".
tools-face-of-step = Face of { $step }

# Button beside the search field in All tools. Lists step by step guides. One short word on phones.
tools-guides = Guides

# Placeholder in the search field beside Guides in All tools. Keep it short for a narrow phone.
tools-find = Find a tool or guide
