# Assembly parameters

Status: built after 0.1.
Replaces decision 2 of `document-kinds.md`, which kept assembly numbers
plain in 0.1.

An Assembly gets its own parameter table, like the user parameters of a
Fusion 360 design. Its numbers read those parameters, and so do the parts
modeled inline in it.

## 1. What the user does and sees

Parameters panel of an Assembly tab:
- Sits last in the left column, after Views, collapsible like the
  others, with `+ Parameter` in its heading. Like the Part's, it folds to
  its title row first when the panels don't fit.
- Rows, editing, errors and the row menu (Rename, Delete, Show uses) work
  like the Part's Parameters panel: double-click or Rename edits a row in
  place, Enter or a press outside keeps it, Esc drops it, and a name or
  expression the table can't take shows why under the row.
- Renaming a parameter to a name an inline part reading it has of its own
  is refused, naming the part ("Leg has its own parameter “d”.").
- Delete of a parameter nothing uses removes it at once. Delete of a used
  one asks first and names the users: the instances, joints and patterns of the
  assembly and the steps of its inline parts that read it, directly or
  through other parameters ("Revolute 1 and Extrude 1 in Leg use it and
  keep its current value."). Every use then holds the parameter's value.
  When a sketch of an inline part reads it and its sizes contradict each
  other, the parameter stays and a notice names the part instead of the
  question, as the value in its place would hide that the sketch has no
  solution. The next change ends the notice.
- Show uses selects the rows of the instances, joints and patterns that read it in
  the Parts and Joints panels.
- Plain numbers read in the units of the Assembly (`design-panel.md`,
  Units of a document). A row holding a plain number shows it in the unit
  the numbers reading it take it in, those of the inline parts and of the
  overrides of their instances too, like a Part's row. After a switch of
  units the row notes how a typed number is stored, so that every reader
  takes it in the new unit.

Numbers of the assembly: the X, Y, Z and Rotate fields of Insert and Move,
the Offset and Angle of a joint, the offsets across the axis of a Planar one,
the Tilt and Direction of a Ball, and the Count, Spacing and Angle of a
pattern.
- Each takes an expression with parameter names and units, like a Part
  dialog's numbers: `gap`, `gap * 2 + 5 mm`. A field holding an expression
  shows its value under it ("= 10 mm"), and text it can't take shows why.
- Typing a name offers the parameters starting with it, Tab takes the
  first, and a new name offers "Create parameter" holding the field's
  current value. The list floats over the rows below the field, so none
  of them moves, also in a Part dialog.
- A number that reads a parameter follows it: changing `gap` from 10 to 20
  moves the joint at once, without opening its dialog. The Insert, Move
  or Joint dialog open on such a number shows its new value too.
- Dragging a part or a joint in the view, the manipulator of Insert and
  Move, rotating about the middle and grounding store the moved value in
  place of the expression of each number they change, like a Part's
  handles do. Esc during a manipulator drag brings the expressions back.
- A joint number whose expression gives a value beyond the joint's limits
  holds the limit, like a typed value, and its row says so (assembly.md,
  section 3).
- Switching a joint's axis keeps the Offset's expression on the new axis.

Inline parts:
- An inline part's numbers and its own parameters read the assembly's
  parameters beside its own (`depth = gap * 2`). On a name clash its own
  parameter wins.
- Changing an assembly parameter rebuilds only the inline parts that read
  it.
- Its Parameters panel lists its own parameters, then under the
  assembly's name ("From Table" for an assembly named Table) the
  assembly's, read only: no editing, no menu. One its own parameter
  hides shows "hidden by own" in place of its value.
- Typing a name in its number fields offers both, its own first.
- A part in its own document reads only its own parameters.
- Move to own document copies the assembly parameters that the part or an
  override of one of its instances reads, with the ones those read in turn,
  as parameters of the new Part document, so every number keeps its value
  and its expression. Where a copied one reads a name the part has a
  parameter of its own for, it gets the value the assembly had there.

Undo:
- Every parameter change (add, edit, rename, delete) is one undo step of
  the assembly, also when it rewrites the expressions of inline parts,
  which then undo with it from the assembly tab.
- Typing an expression into an assembly dialog is a dialog edit like typing
  a value, accepted with the dialog.
- A rename or delete also reaches the expression a sketch keeps of a deleted
  dimension, so undoing that deletion brings the dimension back with the new
  name or the value.
- Known limit: undoing a rename or delete in the assembly tab takes back
  its rewrite of the inline parts, but not the edits made in their own
  tabs since. An inline part edit that typed the new name then reads a
  name that no longer exists, and its step shows the unknown name. The
  same goes for a dimension that read it and was deleted, once it comes
  back.
- Known limit: a part that gets a parameter of its own with the old name of
  a renamed one, undoes that and redoes it after the rename was reverted
  reads its own from then on, which can change its size.

## 2. What is stored

- `Assembly.parameters`: the table, the same `Parameters` type a Part's
  `PersistentData` holds (saved as the list it always was for parts).
- `Instance.expressions`, `Joint.expressions` and
  `InstancePattern.expressions`: the numbers typed as
  expressions, each beside the value it stood for when last built, like a
  part step's `expressions`. A plain number stores only the value.
- New transactions: `AssemblyTransaction::SetParameter`,
  `RenameParameter`, `DeleteParameter`, `InstanceChange::SetExpression`
  and `JointChange::SetExpression`.
- Nothing new is stored in parts: an inline part finds its assembly
  through the document it sits in.
- A rename or a deletion writes the new text into each expression of an
  inline part that reads the parameter (the part's `SetParameter` and
  `SetExpression`). Another person's text typed at the same time into one
  of them competes with that write like any two edits of one field: the
  later one stays. A deletion writes its value the same way into the other
  parameters of the assembly that read it, with their `SetParameter`.

## 3. Choices made like Fusion 360

- One table per assembly that its inline components share, like the user
  parameters of a Fusion design.
- A Part in its own document never sees the parameters of an assembly
  that places it, like an externally referenced Fusion design.
- Move to own document carries the parameters along, like Fusion copies a
  component's user parameters into the new design when it is saved out.
- Deleting a used parameter keeps the values where it was used, like the
  Part's panel, where Fusion refuses: the Part's behavior wins.

## 4. Left out

- Sub-assemblies reading the parameters of the assembly that places them.
- Expressions on joint limits: Min and Max stay plain numbers.
- Editing an assembly parameter from the Parameters panel of an inline
  part.
- A value box beside the part drag in the view: the drag shows its value
  next to the cursor as before.
