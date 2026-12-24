# Drawings

Scope: Drawing documents, sheets of paper with views of the parts and
assemblies of a project (#224). Only the data is built
(`crates/drawing-module`). No build of the app registers the module, so no
project holds a drawing yet, and version 1 of its saved form can still
change until the first build that does.

## The data

- A Drawing is a document whose primary data is of the Drawing module
  (`65d8d4bf-c362-4518-a7c9-44698e272c99`), at version 1. It holds sheets,
  the projection angle and the unit its lengths are written in, all shared
  by everyone and undone like any change. It has no user, session or shared
  data.
- It stores what each view shows and where it lies, never a line of it, so
  a view always follows its part.
- A sheet has a name, a paper, a scale, the texts of its title block and
  its views. The paper is A4 to A0, ANSI A to E, or a width and a height.
  A named paper lies upright or landscape, a typed one as its sizes say.
- Places on a sheet are millimeters of paper from its lower left corner, X
  to the right and Y up, also when lengths are written in inches.
- A scale is two whole numbers above zero, paper to model: `1:2` draws at
  half size.
- An empty title is the name of the document, any other empty text stays
  blank.

### Views

- A view shows a model, the primary data of a Part or Assembly document,
  from the front, back, top, bottom, left, right or the Iso corner
  between front, right and top. Z is up and the front faces -Y, as on the
  view cube. It stores the place of its middle on the sheet.
- Or it shows a side of another view of its sheet: left, right, above or
  below. The view on the right shows what someone standing right of the first
  view sees, whatever that view shows. It stores the gap between the two in
  millimeters of paper, and no place.
- An Iso view has no side views. Adding one to it does nothing, nor does
  turning a view that has sides to Iso, and the dialog that will offer this
  says why.
- The projection angle says where a side view lies. In third angle the right
  side lies on the right and the one above lies above, in first angle each
  lies across. The angle is one setting of the drawing, so changing it
  changes no view.
- A view without a scale of its own takes that of the view it is a side of,
  then that of its sheet.
- Each view says whether it draws hidden lines and the edges between faces
  that run into each other smoothly. Both start off.

### Changes

`DrawingTransaction` sets the angle or the unit, and adds, edits and removes
sheets and views. An edit sets one field, so two people who edit different
fields of one view both keep what they set, and of two edits of one field the
later one counts.

- Removing a view removes its sides and theirs. Removing a sheet removes its
  views.
- Adding a sheet or a view under an id the drawing holds does nothing, nor
  does adding a side of a view its sheet does not hold. So a side added while
  someone else deleted its view goes with it.
- A change to a missing sheet or view does nothing, nor does a place for a
  side view, a gap for a view of a model or a paper without a size.
- No number is written unless it is finite, which `Finite` makes sure of.

A drawing names the models of its views as its references
(`project::DataReferences`), so deleting a part can name the drawings that
show it.

    {"AddSheet":{"id":"S1","name":"Sheet 1","paper":"A4","landscape":false,"scale":{"paper":1,"model":2},"title":{"title":"","number":"","author":"","date":"","material":""},"views":[]}}
    {"EditSheet":{"id":"S1","change":{"SetTitle":{"field":"Number","text":"BR-01"}}}}
    {"AddView":{"sheet":"S1","view":{"id":"V1","shows":{"Model":{"source":"E1","direction":"Front","at":[70.5,180.0]}},"scale":null,"hidden":false,"smooth":false}}}
    {"AddView":{"sheet":"S1","view":{"id":"V2","shows":{"Side":{"of":"V1","side":"Right","gap":20.0}},"scale":null,"hidden":false,"smooth":false}}}
    {"EditView":{"id":"V1","change":{"SetPlace":[90.25,140.0]}}}
    {"RemoveView":"V1"}

`crates/drawing-module/tests/data/changes.jsonl` holds every kind of change
as it is stored, and `drawing.json` beside it the drawing they give. The build
that registers the module moves them into the log of
`crates/cadara/tests/every_change.rs` and adds a baseline project
(`saved-format.md` section 11).

## Not built yet

The sheets on screen, and PDF and DXF of a sheet.

Some of the approved form of the data waits for what uses it, each added
later without a migration:

- Dimensions and notes, as version 2 of the module.
- A view from any direction, `Direction::Free`.
- The exploded view a view of an Assembly shows, `explosion`, and the parts
  it leaves out, `left_out`.
- The user data, which sheet is open with its pan and zoom, and the session
  data, the draft of an open dialog.
