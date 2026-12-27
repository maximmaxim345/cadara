# DXF import: drawings as sketch geometry

Scope: bringing the lines, arcs and circles of a DXF file into a sketch of a
Part, the Import DXF dialog, and what is read of the file.

Builds on: entering a sketch (`sketch.md` section 1), the dialogs' shared
rules (`steps.md`). Writing DXF files is in `export.md`.

## What the user does

1. Presses `Import DXF` in the Modify group of the sketch toolbar, or finds
   it in the tool search, also outside a sketch. A file dialog asks for a
   `.dxf` file. A file that can't be read opens nothing and says why.
2. Outside a sketch a new one opens first and asks for its plane, unless a
   flat face, a plane or a datum was selected.
3. The Import DXF dialog opens over the sketch, which shows what will come
   in. It lists the file, its size in the document's unit, the unit of the
   file, the position and the layers.
4. Accept keeps the curves as one undo step of the sketch. Cancel, Undo or
   Esc take them away, and the new sketch with them when the import opened
   it. Esc closes the dialog only while nothing in it was changed.

While the dialog is open the sketch tools are greyed. A drag on a point or curve
moves the view, and a double click on a polygon, pattern or fillet or a click on
a dimension's greyed value opens nothing. Undo stays, also while nothing came in yet.

## The dialog

- **Unit of the file:** mm, cm, m, in or ft. It starts with the one the file
  names. When that is another one, such as mil, yd or the US survey foot, it is
  offered after these five. When the file names none, the dialog says "The file
  doesn't say its unit. Check the size." and starts with mm, or with in when the
  file counts itself among the imperial ones (`$MEASUREMENT` 0).
- **Position:** `As in the file` puts the origin of the file on the origin of
  the sketch. `Centered` puts the middle of the checked curves there. The
  dialog starts with `Centered` when the drawing lies farther from its origin
  than it is large. When any of it lies more than 250 m from the origin, where
  a sketch no longer solves, it is centered and `As in the file` is greyed.
- **Layers:** a row with a checkbox for each layer that has something on it,
  with `All` and `None`. Layers the file has off or frozen start unchecked and
  say "hidden". The sketch keeps no layers.

It says, without stopping the import:

| What | Line |
|---|---|
| The file names no unit | "The file doesn't say its unit. Check the size." |
| It names one by a number that stands for none | "The file names a unit Hinagata doesn't know. Check the size." |
| The drawing lies too far out | "The file has the drawing too far from the origin for a sketch, so it is centered." |
| Ends that meet no other end | Warning: "3 ends stay loose. An outline with a gap can't be extruded." |
| What is no line, arc or circle | "3 splines and 12 texts are left out." |

Accept is greyed, with why, when the checked layers hold nothing to import, when
the drawing reaches farther than 250 m from its middle, or when the sketch would
have more than 1,000 curves, counting those it has already and copies once. A
sketch gets slow to edit above that.

## What comes in

- Lines, arcs and circles as they are, polylines as their single lines and
  arcs. They are plain sketch geometry without constraints and without a link
  to the file.
- A drawing comes in at its real size and keeps it. The first dimension of a
  sketch scales the whole sketch (`sketch.md` section 4), but not once a drawing
  was imported: it then moves only what it measures.
- Ends within 0.01 mm of each other share one point, so outlines close as if
  drawn in Hinagata. An arc whose end moves by that keeps its radius as nearly as
  it can, and one of nearly a whole turn keeps its own ends. Circles and arcs
  around one center share it.
- An arc with a radius above 200 m, which a sketch can't solve, comes in as a
  line where it leaves its chord by less than 0.01 mm. Longer ones and such
  circles are counted and left out.
- Curves shorter than 0.01 mm and copies of a curve are dropped.
- Blocks are taken apart, also those in other blocks, turned, mirrored,
  scaled or placed in rows and columns. An arc or circle in a block scaled
  unevenly is an ellipse.
- Splines, ellipses, texts, dimensions, filled areas, points and 3D objects are
  counted and left out, as are curves in a plane tilted against the drawing.
  A line whose ends, or a polyline in space whose corners, differ in height by
  more than 0.01 mm in the sketch counts as tilted too. A flat drawing at any
  height comes in.
- A block that is missing in the file, or that another file holds, is counted.
- What is in a block on a frozen layer goes to that layer, so it starts hidden.
  A block on a layer that is off takes only its parts on layer `0` along.
- What is on a paper sheet or marked invisible is left out without a word.

## How long the sketch keeps its size

The sketch keeps a mark for this, not a list of the imported curves:

- It covers the whole sketch, so curves drawn before the import, at whatever
  size the screen gave, no longer scale either.
- Undo of the import and Cancel take the mark along, Redo brings it back.
- Moving, trimming, mirroring or copying curves leaves it. Deleting the imported
  curves leaves it too while anything else is in the sketch, since what was
  drawn beside the drawing has its scale.
- It goes when the last curve and point of the sketch is deleted.

Sketches saved without the mark scale as before.

## What is refused

A DWG file and a binary DXF file say to save a text DXF file instead. A file
that breaks off or has something else than a number where one belongs says so,
with the line. That message ends when a drawing opens after it. Refused are also
a file above 64 MB, a drawing with more than 100,000 curves, blocks more than 32
deep in one another, and a file with more than 10,000 layers or 1,000,000
objects and corners, those in blocks it never inserts counted. So reading takes
a few hundred megabytes of memory at most.

## Limits

- Splines and ellipses, and closing gaps wider than 0.01 mm, are not part of it.
- The drawing can't be turned or scaled by a factor of its own.
- Dropping a file on the window doesn't import it.
