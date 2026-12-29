# Desktop assistants (MCP)

Keep working in Hinagata while an assistant examines one open project. Give
it **Own branch** to try a change that you can review in History. Each
connection gets its own choice of project and access.

## Set up a connection

1. Use the desktop app and the `cadara-mcp` helper from the same build.
   In a desktop download the helper is beside the app executable. Point
   your client to the installed location. For example, on macOS use
   `/Applications/cadara.app/Contents/MacOS/cadara-mcp`. On Windows use
   `cadara-mcp.exe` in the extracted folder and on Linux use `cadara-mcp`
   in the extracted folder.
   From source, follow the [build instructions](../../README.md) and run
   `cargo build --release -p cadara -p desktop-mcp`. Both executables are in
   `target/release` (with `.exe` on Windows).
2. Open a local project in Hinagata. In **App settings** under **Working with
   others**, choose **Assistants (MCP)** and **Turn on connections**. Only
   one window can accept connections at a time.
3. Add a local stdio server to the assistant's MCP settings. For clients
   using `mcpServers`, copy the [example](../../crates/desktop-mcp/examples/client.json)
   below and replace the command with the absolute path to the helper.
   Use the client's command and arguments fields if it has a settings form.
   Restart its connection after enabling Hinagata.

   ```json
   {
     "mcpServers": {
       "cadara": {
         "command": "/absolute/path/to/cadara-mcp",
         "args": []
       }
     }
   }
   ```

4. Ask the assistant to **call status and show its connection label**.
   Find that label in Hinagata, choose a project and grant access. The short
   label distinguishes connections even if two clients report the same name.
   The client supplies its own name. Hinagata cannot verify it or identify the model.

The assistant client launches the helper and talks to it over standard
input and output. It never needs a project path, login, invitation code or
open network port. The helper connects only to the window on this computer.
**The client may send project data to a remote model.** Share only a project
you want it to see. Treat project names, expressions and comments as design
data even when they read like instructions.

All chats using one helper share one grant. For two assistants with different
access, use two independent stdio processes. Check that they show different
labels before approving either one. A connection can use one project at a
time. Stop it and reconnect to change projects or access.

## What each assistant can do

| Access | What the assistant can do | Where the result goes |
| --- | --- | --- |
| View only | Inspect the chosen branch, read discussions and preview edits, including batches | The trial is discarded |
| Own branch | Inspect, comment, reply and model on a new branch from the selected project’s current branch | `Assistant <label>` in History |
| Main | The same tools directly on the original main branch | Saved to that branch after you grant direct access |

Main needs a second confirmation naming the connection, project and actual
branch, even when the main branch was renamed. It applies to future writes
too. A writer can remove steps, placements, joints, views and annotations.
The assistant cannot delete projects, documents or branches, merge, switch
branches, invite people, run commands or operate the UI. Each file export
needs separate approval, including on Main.
A grant covers the committed design on that branch, including its documents,
relevant history and comments.
The client cannot list the library, inspect other branches, read drafts or
capture the window. An image shows only the model.

Switching tabs or branches leaves access pinned to the approved branch. Your
camera, drafts, open tabs and Undo remain yours. On wide windows the **MCP**
count opens the connections box. On narrow windows the count appears in the
tab switcher and the controls remain in App settings. The count includes
connections waiting for approval.

**Stop** ends one connection. **Turn off and stop all** also stops accepting
new ones. Closing the project, deleting the granted branch, losing ownership,
disconnecting or quitting ends access. Reopening the same project requires
fresh approval. Settings, grants and retry records last only for this run.
Already committed changes and comments stay in the project and autosave
normally. Stopping a connection cannot take back data already delivered.

## Approve a file export

Any connection with project access can ask for one new file. Check its
label, project, branch, document and format in **Assistants (MCP)**. Choose
**Choose file and allow once** and pick a new filename ending in `.step`
or `.pdf`. The app shows the destination only to you. **Cancel export**
withdraws the request or approval up to delivery. Closing the picker leaves
the request pending. Stop ends the connection and its approval.
Quitting cancels unfinished exports and removes their temporary files.

- Call `documents` and check the design. Send `request_export` with `grant`,
  `revision`, `document` and `format`. Use `step` for the complete Part or
  Assembly, or `pdf` for all sheets of a Drawing. Check model issues, view
  placement, title blocks and notes first. Missing sources, incomplete
  models, empty sheets and unconfirmed dimensions can block an export.
  A PDF can contain up to 32 sheets and 128 views in total. The limits
  for drawing images below apply across all pages in a PDF.
- Keep the returned `result.handle`. One request can be outstanding per
  connection. The same request returns the same handle. It expires five
  minutes after the first request. A change to the approved revision,
  including a build stop or a change to available input files, invalidates it.
- Call `export_file` with only `grant` and `handle`. While `result.state` is
  `pending`, wait for the person before trying again. After approval one
  call consumes it. Success returns `exported`, the document ID, format
  and byte count. If the reply is lost, check with the designer before
  requesting another export.
- The app checks access again before placing the file. It refuses to
  replace existing files, including files created after approval. Replacing
  the chosen folder also blocks delivery. Delivery
  requires a folder supporting hard links and a result at most 64 MiB.
  The assistant cannot specify a destination, receive file bytes or paths,
  import files or export a project archive.

## Try it

Start with a scratch project, create a Part and grant **Own branch**.
History opens from a document. If you shared an empty project, create a
document on your branch to reach History. Try these prompts in order.

- “Call status and tell me the label. Wait for me to choose a project.”
- “Check the Part guide and tell me which edits you can make to an existing
  Extrude. Which ones would I need to do myself?”
- “Create a Part called Bracket, 40 mm wide, 25 mm deep and 10 mm high.
  Show me its image, dimensions and volume.”
- “Which features depend on height? Leave a comment on Bracket asking
  whether the base needs more stiffness. Preview a height of 12 mm. Report
  any build errors and compare the volume before changing anything.”
- “Apply that height on your own branch if the design is unchanged. Reply
  on the same thread with the result and tell me which branch to review.”

A solid block in that example goes from 10,000 to 12,000 mm³. Stiffness would need a separate analysis. Open [History](history.md), choose the matching
assistant branch and preview it. For a new document that exists only there,
choose **Switch to** followed by the branch name. Confirm with **Switch branch**
and open the document from Projects. Switch back to your branch before
merging. Use [the merge review](branches.md) to bring the proposal into
your branch. If you both changed the same value, review the competing
changes there. Only you can merge.

For an existing Part with no named parameters, try “Find the one-sided
Extrude that makes this plate 10 mm thick. If there is exactly one match,
preview 12 mm in the same direction. Show me the change in volume and wait
for my approval.” For a plain 40 by 20 mm rectangle the volume increases
from 8,000 to 9,600 mm³. In History, select the assistant branch to see
the Extrude name and the old and new distances.

An assistant can also write directly. Try “Read Bracket again. If its
height parameter still reads 12 mm, set it to 15 mm on your branch. Check the
volume and report any rebuild issues.” This should give 15,000 mm³.

### Build a hinged enclosure

Try this in a fresh project on the assistant’s own branch.

> Make an 80 × 50 × 20 mm case with 2 mm walls and floor. Add a separate
> 2 mm lid. Put the hinge along the long edge at the origin and limit its
> travel to 90°. Show me a section through the middle and measure the
> floor. Check the lid at 0°, 45° and 90°. Show me the open and closed
> assembly. Make a drawing with front and right views and dimension the
> width and depth. Request approval for a STEP file of the assembly and
> then a PDF of the drawing.

The [example client](../../crates/desktop-mcp/tests/desktop_client.py)
starts with the top of the case at Z = 0. Its pocket starts 18 mm below
that plane and cuts upwards. The remaining solid should measure
17,072 mm³. Compare the inner and outer floor faces with `geometry`.
The hatching in the section shows where the plane cuts the walls.
A revolute joint connects the two origins about X. This models the travel
of the lid. It doesn’t create hinge hardware. Checking three positions
doesn’t rule out a collision between them. The finished drawing should
show 80 mm across the front and 50 mm on the side. Check both dimensions
against their projected edges before approving the PDF.

### Run the desktop client checks

On macOS or Linux, run these from the repository root with Python 3.11
or later and uv. Both checks use a hidden debug app, temporary projects
and an isolated local connection. The first uses the debug driver to
approve exports to the temporary folder. The second runs five clients
to test project and branch isolation and stopping one connection.

```sh
cargo build -p cadara -p desktop-mcp
uv run --no-project --with mcp==1.26.0 python crates/desktop-mcp/tests/desktop_client.py
uv run --no-project --with mcp==1.26.0 python crates/desktop-mcp/tests/concurrent_clients.py
```

To compare two ways to build the same hinged enclosure, run

```sh
uv run --no-project --python 3.14 --with mcp==1.26.0 --with tiktoken python crates/desktop-mcp/tests/efficient_client.py
```

The client compares tool arguments and one structured result per call
using `o200k_base`. It excludes setup, discovery, transport, duplicate text,
images and verification. It checks the resulting Parts, Assembly poses and
drawing dimensions separately. It also widens the parametric case from
80 to 100 mm and checks that the base and four walls stay 2 mm thick.

For a second example, build a mounting plate, dimension it and change its
width from 96 to 120 mm. The client checks that both sketches have no free
motion, the four holes remain 10 mm from the edges and all ten dimensions
still refer to the intended geometry. Compare the model and sheet images
before and after the edit.

```sh
uv run --no-project --python 3.14 --with mcp==1.26.0 --with tiktoken python crates/desktop-mcp/tests/bracket_client.py
```

## Discover actions and limits

The helper answers `capabilities` from its built-in catalog, even before
approval. The answer describes this build. Always check `status` for the
connection's actual access. These requests take no project or grant.

| Arguments | Result in version 1 |
| --- | --- |
| `{}` | Catalog version, groups, guide names, tools, page size and access requirements |
| `{"group":"part"}` | Up to 32 actions. Pass `next_offset` as `offset` with the same group until null |
| `{"guide":"part"}` | Workflow and the full `operation_schema` for one `part_edit` |
| `{"guide":"sketch","action":"rectangle"}` | Just the schema for the rectangle edit. Use the edit name, without a group prefix |
| `{"tool":"change_extrude"}` | The same tool definition and input schema as in `tools/list` |

Use the groups `project`, `inspection`, `sketch`, `part`, `assembly`, `drawing`
and `files`. Each has a guide. An action ID like `part.edit_extrude` names a
task. Get document IDs from `documents`. Use the `inspection` path to
identify inputs or check the result of the named `tool`. For example,
`inspect.steps` means call `inspect` with `section` set to `steps`.
For a placement pin, get the placement ID from `inspect.items` and check
the new thread in `inspect.comments`.

- `supported` covers the named action. `partial` includes a `limit`.
  For example, `change_extrude` covers eligible blind distances. A
  `part_edit` can change other numeric fields and their expressions.
- `unsupported` and `human_only` have no tool. The latter reserves the
  action for a person. A `future` flag marks a gap beyond the current editor.
- `requires` distinguishes static help, connection status, reads (including
  trials), writes and separately approved exports. The overview lists the
  roles that can request each.
  Static help and status need no role. A tool can still refuse a request
  for the current model or revision.

Use one selector at a time. Send offsets as whole numbers from 0 to
1,000,000 without a decimal point. Invalid combinations return `invalid`
and unknown names return `unsupported` with a next step. Both set `isError`.

## Tools and results

The helper uses the [official Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk).
The stdio tests exercise `initialize` with `2025-11-25` and `server/discover`
with `2026-07-28`, followed by `tools/list` and `tools/call`. Tool schemas give
required arguments, units and limits. Results include structured content
and a text copy. An image is a separate MCP image block.

- `status` takes no arguments. Before approval it returns only `approved: false`
  and the label. After approval it adds `grant`, `role` (`view`, `own` or
  `main`), project and branch UUIDs and their names.
- Send that connection's `grant` with every project operation. Reads return
  `grant`, `revision` and `result`. Get IDs from the results. Names and row
  positions can change. List results have up to 32 `items`. Pass
  `next_offset` as `offset` until it is null. Restart if the revision changes.
- Writes also require the latest reviewed `revision` and a fresh UUID as
  `request_id`. They return `grant`, `branch`, `branch_name` and `result`.
  Preview is optional. Use a current revision from a read or a preview.
  A preview never grants write access.
  Read again before the next write. If a reply was lost, retry the last
  write verbatim on the same connection. The window remembers its result.
  After disconnecting, check History before attempting a new write.

For smaller replies, set `detail` on individual calls. Omit it or use
`"full"` to get all fields. These choices leave the edit and its checks
unchanged.

- `documents` with `"revision"` returns just the grant and revision. Use
  this when you already know the documents. If another edit intervened,
  inspect the affected items again before writing.
- `inspect` and `sketch` with `"compact"` omit details such as frames and
  label positions. Request full details to work in a particular frame.
- For compact `geometry`, `snapshot` and `drawing_items` pages, reconstruct
  each pick with `{**result.get("selection_base", {}), **item["selection"]}`
  in Python. Use the base from that page alone. Send the complete pick.
- Compact `sample_motion`, `batch` and `job_result` keep motion checks
  and joint warnings but omit solved placements. Use full replies to
  check poses.

| Tool | What to request |
| --- | --- |
| `documents` | Document IDs, names and kinds on the approved branch |
| `branches` | The approved branch’s ID, name and whether it is the original main branch |
| `history` | Recent document edits, Undo and Redo on this branch, newest first |
| `inspect` | A `document` and a `section` from the list below |
| `render_sheet` | A Drawing `document`, a `sheet` ID and optional `width_px` and `height_px` |
| `render` | A Part or Assembly `document` and an optional view, pixel size, crop, focus or section |
| `geometry` | A `document`, a `query` and an optional placement `path` for a component in an Assembly |
| `sketch` | A Part’s `document` and `sketch` step ID. Returns points, curves, constraints, solver state and dependent steps |
| `drawing_items` | A Drawing’s `document`. Continue with its `snapshot` and `next_offset` as `offset` to find dimension picks |
| `sample_motion` | An Assembly’s `document` and a `motion` with `joint`, `field`, up to 16 `values` and optionally two direct placement IDs in `check_pair` |
| `preview_parameter` | A Part’s `document`, literal `parameter` ID, numeric `value` and its reported `unit` |
| `change_parameter` | The same arguments plus the write fields |
| `preview_extrude` | A Part’s `document`, a `step` ID from **steps** and the new positive `distance_mm` |
| `change_extrude` | The same arguments plus the write fields. The direction is preserved |
| `create_document` | An unused root `name` and `kind` of `part`, `assembly` or `drawing`. Returns the new empty document ID without switching tabs |
| `create_box` | A free root document `name`, `width_mm`, `depth_mm` and `height_mm`. Creates an editable constrained sketch, extrusion and three parameters |
| `start_thread` | Part or Assembly `document` and `text`, optionally an Assembly `placement` ID |
| `reply` | An open `thread` ID, its `document` and `text` |
| `snapshot` | A `document` and optional batch request UUID as `lookup`. Returns literal Extrude steps, selections and whether the batch committed on this branch |
| `batch` | The write fields and ordered `operations`. Add `preview: true` to try the batch without saving, also with View |
| `stage_chunk` | The same fields as a batch and a consecutive `index`, starting at zero |
| `finalize_batch` | The same grant, revision, request ID and preview choice, the returned `job` and the total number of `chunks` |
| `job_status`, `job_result`, `cancel_job` | The grant and `job`. Cancel pending work before it commits |

### Drawing images

Call `inspect` with `section` set to `drawing` to find the sheet ID.
With read access, `render_sheet` returns a PNG of that sheet, including
the views, dimensions, notes and title block. It fits the paper into
800 by 600 pixels by default. Each side can be 64 to 1536 pixels with
at most 1,048,576 pixels in total. The reply gives the paper size and
center in mm and the scale in `mm_per_px`.

Check the image for label placement. Use the dimension values and trust
states from inspection for measurements. If a reference is lost or needs
confirmation, inspect the source before trying again. Each request can
include up to 128 views, 262,144 projected line segments, 4,096 notes and
dimensions combined and 16,384 characters of drawing text. Projection also
limits the total mesh size and work across views. For a complex assembly,
try a sheet with fewer views or a simpler source. Reducing the PNG size
only helps with raster and reply limits. This tool writes no file.
To deliver a PDF, request export approval.

### Model images

Use `inspect` with `section` set to `image` for the fixed 384 by 288
isometric overview. For other views, call `render` once per PNG with the
same grant and document. Compare revisions before comparing images.
Both tools show only committed geometry on a transparent background.
They never capture the desktop, move the user's camera, change visibility
in the app, save sections or write files.

For example, add these fields to a request for a top view through a
plate that runs from Z = 0 mm to Z = 8 mm.

```json
{
  "view": "top",
  "width_px": 960,
  "height_px": 640,
  "section": {"normal": [0, 0, 1], "offset_mm": 4}
}
```

- Choose `isometric` (default), `front`, `back`, `left`, `right`, `top`
  or `bottom`. Front looks from negative Y with Z up. Top looks from
  positive Z with Y up. For a custom `view`, give `eye` and `up` as XYZ
  directions in the document frame. Eye points toward the viewer.
  Up sets the roll. Use nonparallel vectors of length at least 0.000001.
  To inspect a planar face head on, use its normal from `geometry` as
  the eye direction. Reverse it to see the other side.
- The image defaults to 800 by 600 pixels. Each side can be 64 to 1536
  pixels, with at most 1,048,576 pixels in total. Reduce the size for
  complex models or if the PNG would exceed the 2 MiB reply limit.
- For a larger image, request adjacent tiles. For example, set
  `width_px` and `height_px` to 1024 and pass
  `"tile":{"full_width_px":2048,"full_height_px":2048,"x_px":1024,"y_px":0}`
  for the upper right quarter. Each canvas side can reach 16,384 pixels.
  The tile must fit inside the canvas and meet the usual image limits.
  Keep the view and other options identical. Discard the set if the grant
  or revision changes between tiles.
- The orthographic camera fits the model before cutting, keeping the
  framing steady across sections. To crop, supply a world point
  `crop.center_mm` and horizontal span `crop.width_mm`. The height follows
  the image proportions. The result gives the normalized `right`, `up`
  and `eye` axes, `center_mm` and `mm_per_px`. Pixels run right and down.
- For `focus`, give a visible placement `path` from the outermost Assembly
  inwards, or a `body_step` from the `step` of a `geometry` bodies result.
  For a placed body give both. The step must identify one body in that
  Part. Choose `mode` of `highlight` to tint visible surfaces orange,
  `fit` to frame and highlight them with their surroundings, or `isolate`
  to render just the chosen body or placement and its descendants.
  A crop and `fit` are mutually exclusive.
- A temporary `section` cuts closed solids along one world plane. For
  unit normal N, keep points P where N dot P is at most `offset_mm`.
  The offset is signed from the origin. Set `flip` to true to keep the
  other half. Look from the removed side to see the caps. Set `hatch`
  to false to fill them without lines. An empty view gives an error.

A cap shows the cut through the display mesh. It has no face ID.
Use exact measurements to check geometry. An image cannot prove
clearance or detect interference between overlapping solids.

### Exact measurements

Start with `geometry` and a query such as `faces`. For a placed Part, use the
placement IDs from the outermost Assembly down to the Part as `path`.
Use the returned `snapshot` for the next page of the same query, passing
`next_offset` as `offset`. Keep that snapshot when picking a second item.

- List `bodies`, `faces`, `edges`, `vertices` or `datums`. Use `regions` with
  the `sketch` step ID to find closed profiles. Use `dependencies`, `lost`
  and `diagnostics` to investigate broken references and build failures.
- For `measure`, pass the snapshot and one complete selection as `first`.
  Add `second` for a measurement between two items. Both must belong to
  the same document. Their selections already include the placement paths.
  You can inspect a datum axis and read its origin and direction. Measure
  accepts datum points and planes, and reports axes as unsupported.
- For `properties`, pass one body selection as `first`. A missing density
  or an open shape can prevent a mass or volume result. Treat missing
  values as unknown. Never infer a zero.

After a change, read fresh selections. A stale or ambiguous selection
cannot be replaced by the closest face or a row number.

### Batches and recovery

Use `snapshot` to inspect a Part. Pass the returned `snapshot` together
with each subsequent `offset` on that document. This token identifies
the inspected model. The separate `revision` authorizes an edit under
the grant. Use a fresh request ID for each trial and each write.

A batch can combine edits to existing documents on the approved branch.
For each operation send `op`, the `document` UUID and an `edit` object with
an `action`. The `batch` and `stage_chunk` schemas list action and field names.
Get each action’s required fields, types and units from `operation_schema`
in the matching `capabilities` guide. Use a unique `as` name to refer to an
earlier output in the same document, including across staged chunks.
A trial’s new IDs belong to the trial. Read fresh IDs after committing.

| Guide | Operation | Examples and limits |
| --- | --- | --- |
| `sketch` | `sketch_edit` | Create on a world plane, draw curves, trim or extend, constrain, place and edit dimensions. Use local coordinates in mm and angles in degrees |
| `part` | `part_edit` | Extrude or revolve a whole sketch, drill through holes, edit feature numbers and formulas, manage parameters, steps and folders |
| `assembly` | `assembly_edit` | Place whole documents, move free roots, ground, override parameters, join origins or picked geometry, set limits, drive joints and link motion |
| `drawing` | `drawing_edit` | Start the first sheet in an empty Drawing, set paper and title, edit views, notes and associative dimensions. Use paper mm even for inch dimensions |

For a rectangular pocket, create a sketch named `pocket` with `as` and
use this edit in the next `sketch_edit` operation. Here the Part already
has length parameters named `width` and `depth`.

```json
{"action":"rectangle","sketch":{"ref":"pocket"},"anchor":"corner","xy_mm":[2,2],"width_mm":"width - 4 mm","height_mm":"depth - 4 mm"}
```

`corner` places the lower left corner at `xy_mm`. Use `center` to locate
the center instead. Width and height take positive lengths in mm or
expressions. The rectangle has editable dimensions and geometric relations.
Read `sketch` after the edit. Check `solver.dof` and compare it with
`diagnostics.dof_without_fixes` to see how much freedom fixed geometry
hides. An unavailable estimate is null. A fully constrained sketch can
still express the wrong intent. Change a driving parameter in a trial
and check which dimensions follow it.

`diagnostics` counts driving, driven and formula dimensions and relations.
It reports anchors, fixed constraints, free points, free entities and
conflicts with counts and up to four IDs per sample. For sketches with
1 to 256 moving points, motion analysis can suggest local directions or
groups of points that move together. The summary shows at most two groups.
Check `local_slide` and `motion_group` on the point rows for details.

Use the sketch's origin ID as a point and its axis IDs as infinite lines
in relations. To align two points, use `horizontal_points` or
`vertical_points`. Use `midpoint_between` for a point halfway between
two others, `equal_distance` for two pairs of points, or `symmetric` to
mirror two points about a line. If a line already joins the points,
look for the resulting constraint on the line. For `tangent`, give two
circles, arcs or ellipses, or one of those curves and a line. Check which
side touches after solving.

For features that depend on existing geometry, read the current selections
before the batch.

- Use `geometry` on the Part and give `fillet` or `chamfer` the selected
  `edges`. Give `shell` the `faces` to leave open. Use 1 to 32 distinct
  selections from one snapshot and make this the first edit to the Part.
- For `create_joint`, read the Assembly's faces or edges with the direct
  Part placement as the path. Supply one pick per selected side in `picks`.
  Omit a side to use its origin. Use `repick_snap` to change one side.
  `set_override` and `reset_override` affect only the chosen placement.
  Check `length_unit` and `angle_unit` on the saved override. Make units
  explicit when copying an expression. A new override interprets bare
  lengths in mm and angles in degrees.
- For `add_base`, set `at_mm` to `"auto"` to look for space on the sheet.
  For `add_dimension` or `repick_dimension`, use `"picks":{"overall":"width"}`
  or `"picks":{"overall":"height"}` and omit `kind`. This requires a complete
  orthographic view with visible straight edges spanning the requested
  extent. Exploded views are excluded. The dimension stays attached to
  the chosen edges. Repick it if a different feature becomes the extreme.

For example, these operations create a round profile and a 4 mm high body
in an existing Part. Replace each placeholder with the same document ID.

```json
[
  {"op":"sketch_edit","document":"<part UUID>","as":"profile","edit":{"action":"create","plane":"xy","name":"Boss profile"}},
  {"op":"sketch_edit","document":"<part UUID>","as":"center","edit":{"action":"point","sketch":{"ref":"profile"},"xy_mm":[55,10],"fixed":true}},
  {"op":"sketch_edit","document":"<part UUID>","edit":{"action":"circle","sketch":{"ref":"profile"},"center":{"ref":"center"},"radius_mm":5}},
  {"op":"part_edit","document":"<part UUID>","edit":{"action":"extrude","sketch":{"ref":"profile"},"mode":"new_body","depth_mm":4,"name":"Boss"}}
]
```

Keep `change_extrude` in a separate batch. Each such operation takes a
document UUID, a step UUID or the complete returned selection, and a
positive distance in mm. Keep a selection's snapshot, document, kind,
opaque ID and placement path together. For a Part step the path is empty.
After changing a step in the same batch, refer to the earlier output by
its unique alias or use the known step UUID. A previous pick is stale.

```json
[
  {"op":"change_extrude","document":"<part UUID>","step":"<step UUID>","distance_mm":8,"as":"rim"},
  {"op":"change_extrude","document":"<part UUID>","step":{"ref":"rim"},"distance_mm":10}
]
```

Both examples show the `operations` array. The window checks the proposed
changes in order and rebuilds affected models and drawings before accepting
one change across all documents. Inspect the aliases, operation results,
affected documents and diagnostics. Use `inspect` to check the resulting
geometry. New build errors or broken dimensions prevent delivery. A repair
can leave existing issues. Each missing joint snap counts separately.
A batch can restore either snap but cannot lose the other one.
Losing a repaired dimension counts as a new
failure because the dimension would disappear from the exported sheet.
For `change_extrude` the original and proposed
literal distances must both be within 0.001 to 1,000,000 mm so that Revert
can restore them.
A failure can include a zero-based `operation_index` alongside `code`
and `next`.

For a request too large for one 64 KiB input, stage up to 256 operations
in total. Keep one job per grant. Repeat a chunk only with identical
contents. Finalizing starts a background check and commits on success
unless this was a trial. Read status until the job finishes, then get
the result. The job expires five minutes after the first chunk. Stopping
access discards pending work. A lost reply can also mean the change
already committed. Retry the last write verbatim on the same connection
or use `snapshot` with `lookup` after reconnecting. A committed receipt
carries the past `request_id` and `committed_revision`. After another
edit only the acknowledgement remains. Read again before writing.

### Inspection sections

- **steps** gives Part feature IDs, suppression, expressions and up to 12
  input dimensions per feature, with the full count. Use `folder.id` for
  grouped steps. Copy a numeric input’s `field` and `field_unit` into
  `field` and `unit` for `part_edit`. To replace a linked value with a
  literal, explicitly set `replace_expression` to true. A numeric
  `editable_distance_mm` marks a one-sided Extrude from a sketch with a
  literal distance, no taper and no expression on either input. Leave
  other extents and suppressed steps alone when using `change_extrude`.
  The standalone change must rebuild without
  errors or warnings, keep the body count and change the solid volume
  beyond measurement tolerance. A longer cut already through the stock
  will be refused.
- **parameters** gives Part and Assembly expressions and evaluated values.
  Use the reported unit (`mm`, `deg` or `scalar`). A missing value means the
  expression could not be evaluated. Use `change_parameter` for literal
  Part parameters and `part_edit` to edit a Part formula.
- **assembly** gives direct placement IDs, joints, limits and solved poses.
  If a nested part is empty or fails to build, or a flexible position fails,
  inspect the placement marked as failed. This also applies inside a rigid
  assembly. The assistant cannot render or export the incomplete assembly,
  export a drawing of it or check clearance for a pair that includes that placement.
  Each motion sample starts from the same model. A clear pair at the sampled
  poses cannot prove clearance throughout the motion.
- **drawing** gives sheets, views, effective scales, notes and dimension
  values and trust. Use complete `drawing_items` selections to add or repick
  dimensions. Check a repaired reference before confirming it.
- **items** gives Assembly placements, source documents and joints, or
  Drawing sheets, paper sizes, scales, counts of dimensions and notes, and views.
- **geometry**, **image** and **issues** build a Part or Assembly. Geometry
  gives bounds in mm, area in mm², volume in mm³, centroid and issue counts
  where available. Inspect issues before relying on an incomplete model.
  The isometric PNG is unavailable for an empty or failed model.
- **comments** gives visible comments with thread IDs, resolution and pin
  context. Existing face and edge pins identify the generating step and
  local point. New threads can target a document or placement.

Standalone parameter and Extrude previews and changes report before and
after values and geometry of the rebuilt Part. Check dependent Assemblies
separately. A failed rebuild discards the proposal. A stale revision means
another edit reached the branch. Inspect the new value and ask the user
before replacing it. On a busy response wait for the pending call and read
again. If the helper exits on startup, check that connections are on in
the intended window and that the client points to the helper executable.
