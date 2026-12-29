"""Run from the root with freshly built native debug binaries and Python 3.11+ with MCP 1.26.0.

The driver only sets up disposable models and approves a connection. Every
inspection, edit and assertion below uses the example stdio client configuration.
"""

import asyncio
import json
import math
import os
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


async def desktop_workflow(call):
    assert (await call("status"))["role"] == "own"
    docs = await call("documents")
    box = await call("create_box", revision=docs["revision"], name="Bracket",
                     width_mm=40, depth_mm=25, height_mm=10)
    doc = box["result"]["document"]
    steps = await call("inspect", document=doc, section="steps")
    sketch, extrude = steps["result"]["items"]
    assert sketch["dimension_count"] == 2 and extrude["editable_distance_mm"] is None
    params = await call("inspect", document=doc, section="parameters")
    height, = [p for p in params["result"]["items"] if p["name"] == "height"]
    args = dict(document=doc, parameter=height["parameter"], unit=height["unit"])
    # Direct change from a read, without an intervening preview.
    changed = await call("change_parameter", revision=params["revision"], value=12, **args)
    assert math.isclose(changed["result"]["geometry_after"]["volume_mm3"], 12000)
    trial = await call("preview_parameter", value=14, **args)
    assert math.isclose(trial["result"]["geometry_after"]["volume_mm3"], 14000)
    size = await call("inspect", document=doc, section="geometry")
    assert math.isclose(size["result"]["items"][0]["volume_mm3"], 12000)
    assert not (await call("inspect", document=doc, section="issues"))["result"]["items"]
    await call("inspect", document=doc, section="image")
    await discussion(call, doc)
    assert (await call("branches"))["result"]["items"]
    assert any(e["by_this_assistant"] for e in (await call("history"))["result"]["items"])
    print("desktop_workflow passed. Applied 12 mm directly, left 14 mm as a trial.")


async def discussion(call, doc, **anchor):
    read = await call("inspect", document=doc, section="comments")
    started = await call("start_thread", document=doc, revision=read["revision"],
                         text="Check clearance here.", **anchor)
    comments = await call("inspect", document=doc, section="comments")
    thread = started["result"]["thread"]
    if anchor:
        assert comments["result"]["items"][0]["pin"]["placement"] == anchor["placement"]
    await call("reply", document=doc, thread=thread, revision=comments["revision"],
               text="Needs a physical fit check.")
    updated = await call("inspect", document=doc, section="comments")
    assert sum(c["thread"] == thread for c in updated["result"]["items"]) == 2


async def literal_extrude(call, doc):
    read = await call("inspect", document=doc, section="steps")
    step, = [s for s in read["result"]["items"] if s["editable_distance_mm"] == 8]
    args = dict(document=doc, step=step["step"])
    changed = await call("change_extrude", revision=read["revision"], distance_mm=9, **args)
    assert changed["result"]["after"]["distance_mm"] == 9
    trial = await call("preview_extrude", distance_mm=10, **args)
    assert trial["result"]["after"]["distance_mm"] == 10
    fresh = await call("inspect", document=doc, section="steps")
    actual, = [s for s in fresh["result"]["items"] if s["step"] == step["step"]]
    assert actual["editable_distance_mm"] == 9
    print("literal_extrude passed. Applied 9 mm directly, left 10 mm as a trial.")


async def edit_batch(call, doc):
    page = await call("snapshot", document=doc)
    pick, = [s for s in page["result"]["items"] if s["distance_mm"] == 9]
    first = {"op": "change_extrude", "document": doc, "step": pick["selection"],
             "distance_mm": 10, "as": "plate"}
    second = {"op": "change_extrude", "document": doc, "step": {"ref": "plate"},
              "distance_mm": 11}
    rev = page["revision"]
    trial = await call("batch", revision=rev, operations=[first, second], preview=True)
    assert trial["result"]["aliases"]["plate"]["step"] == pick["step"]
    staged = await call("stage_chunk", revision=rev, index=0, operations=[first])
    cancelled = await call("cancel_job", job=staged["result"]["job"])
    assert cancelled["result"]["state"] == "cancelled"
    request = str(uuid.uuid4())
    common = dict(revision=rev, request_id=request)
    for index, op in enumerate([first, second]):
        staged = await call("stage_chunk", index=index, operations=[op], **common)
    job = staged["result"]["job"]
    await call("finalize_batch", job=job, chunks=2, **common)
    async with asyncio.timeout(20):
        while (await call("job_status", job=job))["result"]["state"] == "running":
            await asyncio.sleep(.05)
    result = await call("job_result", job=job)
    assert result["request_id"] == request and "revision" not in result
    assert result["result"]["operations"][1]["distance_mm"] == 11
    fresh = await call("snapshot", document=doc, lookup=request)
    assert fresh["result"]["committed"] and fresh["snapshot"] != page["snapshot"]
    restored = await call("batch", revision=fresh["revision"],
                          operations=[dict(first, step=pick["step"], distance_mm=9)])
    assert restored["committed_revision"] != result["committed_revision"]
    print("edit_batch passed. Trial, cancellation, staged commit and direct edit.")


async def assembly_drawing(call):
    docs = (await call("documents"))["result"]["items"]
    ids = {doc["kind"]: doc["document"] for doc in docs}
    assert {"Part", "Assembly", "Drawing"} <= ids.keys(), ids.keys()
    assembly, drawing = ids["Assembly"], ids["Drawing"]

    async def items(section):
        return (await call("inspect", document=assembly, section=section))["result"]["items"]

    rows = await items("items")
    placements = [r["placement"] for r in rows if "placement" in r]
    assert len(set(placements)) == 2 and any("joint" in r for r in rows), rows
    assert isinstance(await items("parameters"), list)
    assert (await items("geometry"))[0]["volume_mm3"] > 0
    assert not await items("issues")
    await call("inspect", document=assembly, section="image")
    await discussion(call, assembly, placement=placements[0])
    sheet = (await call("inspect", document=drawing, section="items"))["result"]["items"]
    assert any(r.get("source_document") == assembly for r in sheet)
    assert any("paper_mm" in r for r in sheet)
    print("assembly_drawing passed. Checked joint, placement pin and drawing source.")
    return ids["Part"]


async def exercise(tmp, app):
    async def command(lines):
        assert app.poll() is None
        (tmp / "next").write_text(lines + "\n")
        (tmp / "next").replace(tmp / "driver")
        async with asyncio.timeout(18):
            while (tmp / "driver").exists():
                await asyncio.sleep(.05)
        await asyncio.sleep(.3)

    # Reuse the two matching plates from the repository's picture fixtures.
    fixture = Path("crates/shots/scripts/drawing-models.txt").read_text()
    first, assembly, _ = fixture.split("msg newassembly", 2)
    for block in (first + "msg newassembly" + assembly).split("\n\n"):
        commands = [line for line in block.splitlines() if not line.startswith("#")]
        if commands:
            await command("\n".join(commands))
    for block in ["msg view:iso\nmsg fit\nwait", "msg add:joint\nwait",
                  "click world 29 10 8", "click world 79 10 8", "msg accept\nwait",
                  "msg newdrawing\nwait", "msg assistants", "msg assistants:on"]:
        await command(block)

    config = json.loads(Path("crates/desktop-mcp/examples/client.json").read_text())
    server = config["mcpServers"]["cadara"]
    assert server["command"] == "/absolute/path/to/cadara-mcp"
    server["command"] = str(Path("target/debug/cadara-mcp").absolute())
    params = StdioServerParameters(**server, env={"CADARA_MCP_DIR": str(tmp / "ipc")})
    async with stdio_client(params) as streams, ClientSession(*streams) as client:
        initialized = await client.initialize()
        assert "Preview is optional" in initialized.instructions
        tools = {t.name: t for t in (await client.list_tools()).tools}
        grant = None

        async def call(tool, /, **args):
            if tool not in ("status", "capabilities"):
                args["grant"] = grant
            if "revision" in args and "request_id" not in args:
                args["request_id"] = str(uuid.uuid4())
            result = await asyncio.wait_for(client.call_tool(tool, args), 20)
            assert not result.isError, (tool, result.content)
            if args.get("section") == "image":
                assert any(c.type == "image" and c.mimeType == "image/png" for c in result.content)
            return result.structuredContent

        overview = await call("capabilities")
        assert set(overview["tools"]) == set(tools)
        actions = []
        for group in overview["groups"]:
            assert (await call("capabilities", guide=group))["steps"]
            offset = 0
            while offset is not None:
                page = await call("capabilities", group=group, offset=offset)
                actions.extend(item for item in page["items"] if "tool" in item)
                if page["next_offset"] is not None:
                    assert page["next_offset"] == offset + overview["page_size"]
                offset = page["next_offset"]
        schema = await call("capabilities", tool="change_parameter")
        assert schema["tool"]["inputSchema"] == tools["change_parameter"].inputSchema
        missing = await client.call_tool("capabilities", {"tool": "invented"})
        assert missing.isError and missing.structuredContent["code"] == "unsupported"
        before = await call("status")
        assert not before["approved"]
        label = before["label"]
        await command(f"msg assistants:select={label}=1")
        await command(f"msg assistants:own={label}")
        status = await call("status")
        assert status["role"] == "own"
        grant = status["grant"]

        # Match every advertised design route to actual successful client calls.
        exercised = {"stdio"}
        async def run_case(case, *args):
            seen = set()

            async def record(tool, /, **fields):
                result = await call(tool, **fields)
                seen.add(tool)
                if "section" in fields:
                    seen.add(f"{tool}.{fields['section']}")
                return result

            value = await case(record, *args)
            for action in actions:
                if action["test"] == case.__name__:
                    assert {action["tool"], action["inspection"]} <= seen, action["id"]
            exercised.add(case.__name__)
            return value

        plate = await run_case(assembly_drawing)
        await run_case(literal_extrude, plate)
        await run_case(edit_batch, plate)
        await run_case(desktop_workflow)
        assert {a["test"] for a in actions} == exercised
        print(f"Checked client coverage for {len(actions)} supported or partial actions.")


if __name__ == "__main__":
    if sys.platform not in ("darwin", "linux"):
        raise SystemExit("Use a native Unix debug build with the isolated driver.")
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="cadara-client-") as directory:
        tmp = Path(directory)
        (tmp / "projects").mkdir()
        process = subprocess.Popen(
            ["target/debug/cadara"],
            env={**os.environ, "CADARA_PROJECTS_DIR": str(tmp / "projects"),
                 "CADARA_BACKGROUND": "1", "CADARA_DEBUG_DRIVER": str(tmp / "driver"),
                 "CADARA_MCP_DIR": str(tmp / "ipc")},
        )
        try:
            asyncio.run(exercise(tmp, process))
        finally:
            process.terminate()
            process.wait()
