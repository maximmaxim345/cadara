# Keeping the assistant catalog current

Each JSON file contains one task guide and its actions. The helper embeds
these at build time. Keep project names, live values and access decisions
out of the catalog. See [the client contract](../../../docs/specs/mcp.md#discover-actions-and-limits).

| Area | Check desktop behavior here |
| --- | --- |
| project | `cadara/src/assistants`, `cadara/src/project_io.rs`, `project`, `annotations`, `merge-review` |
| inspection | `workspace-kit/src/analysis.rs`, `model-io`, `model-mesh`, `render-setup`, `scene` |
| sketch | `part-workspace`, `modeling-module/src/operation/sketch.rs`, `sketch-solver` |
| part | `part-workspace/src/step_kind.rs`, `modeling-module/src/operation.rs`, `materials` |
| assembly | `assembly-workspace`, `assembly-module/src/assembly.rs` |
| drawing | `drawing-workspace`, `drawing-module/src/transaction.rs` |
| files | `model-io`, `storage`, `workspace-kit`, `cadara/src/project_io.rs` |

Paths in the table start in `crates/`. When adding a desktop action, include
an explicit gap until an assistant can use it. Give creation and revision
separate rows if they can differ. Keep IDs stable across label changes.
Mark a task beyond the current editor with `future: true`. Reserve
`human_only` for personal actions such as choosing a file or approving access.

1. For a toolbar button, put its English caption in `toolbar` on one row in
   that workspace. `cadara/tests/assistant_inventory.rs` checks the captions
   against `TOOL_PLACES`. The `toolbar_fits` suite checks the real toolbars.
   Check menu, panel and dialog changes manually as well.
2. For a batch action, add the typed input and validation in `design-commands`,
   its planner and its effects in `design-tools`, and any proof of values the
   effects cannot give in the window. The new command does not compile without
   an exposure and effects. Name it in the `commands` list of at least one
   row, a relation as `constrain.tangent` and a command of another editor as
   `sketch_edit.create`. The helper fills in the tool and the access of such
   a row. `tests/catalog_commands.rs` fails for an open command without a row
   and for a row naming a command that is reserved or not there. Check
   the generated schema with both the full guide and a single action. For
   a separate tool, register it in `src/server/tools.rs`. When the app supports
   the task, record the callable tool, minimum access, inspection path and
   client case. Describe any narrower scope with `partial` and `limit`.
3. Exercise it through the helper. `stdio` means the protocol case in
   `tests/stdio.rs`. Other case names refer to functions in
   `tests/desktop_client.py`, `tests/assembly_client.py` or `tests/pattern_client.py`. The Rust tests check every page, guide and
   schema. A guide holds the full schema of its editor while that fits in
   one reply of 64 KiB, as `MAX_GUIDE_BYTES` in `src/server/discovery.rs` says.
   In a longer one, the longest actions only name their inputs, and a client
   asks for them one by one. The batch tools derive a compact summary of
   every edit.
4. The Python client checks requests against the listed tool schemas and
   the guides’ operation schemas, then checks the results in the real app.
   It tests refusal for two actions that need special starting data.
   Run the matching Rust fixtures for their successful paths too.

From the repository root on macOS or Linux with Python 3.11 or newer,
build native debug binaries and run the fixture in an isolated environment.

```sh
cargo build --locked -p cadara -p desktop-mcp --all-features
cargo nextest run --all-features -p desktop-mcp --test stdio --test discovery_query
cargo nextest run --all-features -p cadara --test suite_1 --test suite_10 assistant_inventory toolbar_fits
cargo nextest run --all-features -p design-tools
cargo nextest run --all-features -p cadara --test assistant_drawing_commands
uv run --with mcp==1.26.0 python crates/desktop-mcp/tests/desktop_client.py
```

The Python test substitutes the debug helper path in the sample configuration
in memory, starts a hidden app with a disposable project and uses the drawing
fixture for its Part, Assembly and Drawing. It terminates that process on exit.
