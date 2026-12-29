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
| View only | Inspect the chosen branch, read discussions and preview a parameter or Extrude change | The trial is discarded |
| Own branch | Inspect, comment, reply and model on a new branch from the selected project’s current branch | `Assistant <label>` in History |
| Main | The same tools directly on the original main branch | Saved to that branch after you grant direct access |

Main needs a second confirmation naming the connection, project and actual
branch, even when the main branch was renamed. It applies to future writes
too. The assistant cannot merge, switch branches, delete work, invite people,
export files, run commands or operate the UI. A grant covers the committed
design on that branch, including its documents, relevant history and comments.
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
height is still a literal 12 mm, set it to 15 mm on your branch. Check the
volume and report any rebuild issues.” This should give 15,000 mm³.

## Discover actions and limits

The helper answers `capabilities` from its built-in catalog, even before
approval. The answer describes this build. Always check `status` for the
connection's actual access. These requests take no project or grant.

| Arguments | Result in version 1 |
| --- | --- |
| `{}` | Catalog version, groups, guide names, tools, page size and access requirements |
| `{"group":"part"}` | Up to 32 actions. Pass `next_offset` as `offset` with the same group until null |
| `{"guide":"part"}` | Steps for inspecting, editing and checking a Part |
| `{"tool":"change_extrude"}` | The same tool definition and input schema as in `tools/list` |

Use the groups `project`, `inspection`, `sketch`, `part`, `assembly`, `drawing`
and `files`. Each has a guide. An action ID like `part.edit_extrude` names a
task. Get document IDs from `documents`. Use the `inspection` path to
identify inputs or check the result of the named `tool`. For example,
`inspect.steps` means call `inspect` with `section` set to `steps`.
For a placement pin, get the placement ID from `inspect.items` and check
the new thread in `inspect.comments`.

- `supported` covers the named action. `partial` includes a `limit`.
  Editing an Extrude currently covers only eligible blind distances.
- `unsupported` and `human_only` have no tool. The latter reserves the
  action for a person. A `future` flag marks a gap beyond the current editor.
- `requires` distinguishes static help, connection status, reads (including
  trials) and writes. The overview lists the roles for reads and writes.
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

| Tool | What to request |
| --- | --- |
| `documents` | Document IDs, names and kinds on the approved branch |
| `branches` | The approved branch’s ID, name and whether it is the original main branch |
| `history` | Recent document edits, Undo and Redo on this branch, newest first |
| `inspect` | A `document` and a `section` from the list below |
| `preview_parameter` | A Part’s `document`, literal `parameter` ID, numeric `value` and its reported `unit` |
| `change_parameter` | The same arguments plus the write fields |
| `preview_extrude` | A Part’s `document`, a `step` ID from **steps** and the new positive `distance_mm` |
| `change_extrude` | The same arguments plus the write fields. The direction is preserved |
| `create_box` | A free root document `name`, `width_mm`, `depth_mm` and `height_mm`. Creates an editable constrained sketch, extrusion and three parameters |
| `start_thread` | Part or Assembly `document` and `text`, optionally an Assembly `placement` ID |
| `reply` | An open `thread` ID, its `document` and `text` |
| `snapshot` | A `document` and optional batch request UUID as `lookup`. Returns literal Extrude steps, selections and whether the batch committed on this branch |
| `batch` | The write fields and ordered `operations`. Add `preview: true` to try the batch without saving, also with View |
| `stage_chunk` | The same fields as a batch and a consecutive `index`, starting at zero |
| `finalize_batch` | The same grant, revision, request ID and preview choice, the returned `job` and the total number of `chunks` |
| `job_status`, `job_result`, `cancel_job` | The grant and `job`. Cancel pending work before it commits |

### Batches and recovery

Use `snapshot` to inspect a Part. Pass the returned `snapshot` together
with each subsequent `offset` on that document. This token identifies
the inspected model. The separate `revision` authorizes an edit under
the grant. Use a fresh request ID for each trial and each write.

A batch currently accepts only `change_extrude`. Each operation takes a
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

The example shows the `operations` array with UUID placeholders. The
window checks the proposed Part changes and rebuilds affected models
and drawings before accepting one change across all documents. Inspect
the aliases, measured volumes, affected documents and diagnostics.
New build errors or broken dimensions prevent delivery. A repair can
leave existing issues. The original and proposed literal distances must
both be within 0.001 to 1,000,000 mm so that Revert can restore them.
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
  input dimensions per feature, with the full count. A numeric
  `editable_distance_mm` marks a one-sided Extrude from a sketch with a
  literal distance, no taper and no expression on either input. Leave
  other extents and suppressed steps alone. The result must rebuild without
  errors or warnings, keep the body count and change the solid volume
  beyond measurement tolerance. A longer cut already through the stock
  will be refused.
- **parameters** gives Part and Assembly expressions and evaluated values.
  Use the reported unit (`mm`, `deg` or `scalar`). A missing value means the
  expression could not be evaluated. Only literal Part parameters can be
  changed. A formula stays linked to its inputs.
- **items** gives Assembly placements, source documents and joints, or
  Drawing sheets, paper sizes, scales, counts of dimensions and notes, and views.
- **geometry**, **image** and **issues** build a Part or Assembly. Geometry
  gives bounds in mm, area in mm², volume in mm³, centroid and issue counts
  where available. Inspect issues before relying on an incomplete model.
  The isometric PNG is unavailable for an empty or failed model.
- **comments** gives visible comments with thread IDs, resolution and pin
  context. Existing face and edge pins identify the generating step and
  local point. New threads can target a document or placement.

A preview and a successful change both report before and after
values and geometry of the rebuilt Part. Check dependent Assemblies
separately. A failed rebuild discards the proposal. A stale revision means
another edit reached the branch. Inspect the new value and ask the user
before replacing it. On a busy response wait for the pending call and read
again. If the helper exits on startup, check that connections are on in
the intended window and that the client points to the helper executable.
