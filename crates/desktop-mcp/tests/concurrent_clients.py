"""Run after a native debug build with Python 3.11+ and the MCP 1.26.0 SDK.

uv run --with mcp==1.26.0 python crates/desktop-mcp/tests/concurrent_clients.py
"""

import asyncio
import json
import math
import os
import subprocess
import sys
import tempfile
import uuid
from contextlib import AsyncExitStack
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


async def call(client, tool, *, error=None, **args):
    if "revision" in args:
        args["request_id"] = str(uuid.uuid4())
    result = await asyncio.wait_for(client.call_tool(tool, args), 20)
    assert bool(result.isError) == (error is not None), (tool, result.content)
    if error is not None:
        assert result.structuredContent["code"] == error, result.content
        assert not any(block.type == "image" for block in result.content)
    return result.structuredContent


async def box(client, grant, name):
    read = await call(client, "documents", grant=grant)
    result = await call(client, "create_box", grant=grant, revision=read["revision"],
                        name=name, width_mm=40, depth_mm=25, height_mm=10)
    return result["result"]["document"]


async def exercise(tmp, app, stack):
    async def command(lines):
        assert app.poll() is None
        (tmp / "next").write_text(lines + "\n")
        (tmp / "next").replace(tmp / "driver")
        async with asyncio.timeout(20):
            while (tmp / "driver").exists():
                await asyncio.sleep(.05)
        await asyncio.sleep(.2)

    for _ in range(2):
        await command("msg newproject:Personal\nmsg newdoc\nwait")
    await command("msg assistants")
    await command("msg assistants:on")
    config = json.loads(Path("crates/desktop-mcp/examples/client.json").read_text())
    server = config["mcpServers"]["hinagata"]
    server["command"] = str(Path("target/debug/hinagata-mcp").absolute())
    params = StdioServerParameters(**server, env={"CADARA_MCP_DIR": str(tmp / "ipc")})

    async def connect(project, role):
        streams = await stack.enter_async_context(stdio_client(params))
        client = await stack.enter_async_context(ClientSession(*streams))
        await client.initialize()
        pending = await call(client, "status")
        label = pending["label"]
        assert pending == {"label": label, "approved": False}
        await command(f"msg assistants:select={label}={project}")
        await command(f"msg assistants:{role}={label}")
        if role == "main":
            assert await call(client, "status") == pending
            await command(f"msg assistants:confirm={label}")
        status = await call(client, "status")
        assert status["approved"] and status["label"] == label and status["role"] == role
        return client, status, streams[0]

    main, direct, _ = await connect(1, "main")
    other, separate, _ = await connect(2, "own")
    assert direct["project"] != separate["project"]
    assert direct["label"] != separate["label"]
    first, second = await asyncio.gather(box(main, direct["grant"], "Plate"),
                                         box(other, separate["grant"], "Cover"))
    await call(other, "documents", grant=direct["grant"], error="denied")
    await call(main, "render", document=second, grant=direct["grant"], error="design")
    await call(other, "render", document=first, grant=separate["grant"], error="design")
    print("Two projects accepted concurrent writes and rejected cross-project access.")

    left, a, output = await connect(1, "own")
    right, b, _ = await connect(1, "own")
    viewer, view, _ = await connect(1, "view")
    assert a["project"] == b["project"] == view["project"] == direct["project"]
    assert len({a["branch"], b["branch"], direct["branch"]}) == 3
    assert view["branch"] == direct["branch"]

    # Main and View share the same branch and can read this sketch, but not with each other's grants.
    report = await call(viewer, "check_design", grant=view["grant"], document=first)
    profile, = report["result"]["sketches"]["items"]
    sketch = dict(document=first, sketch=profile["step"])
    image = await call(main, "render_sketch", grant=direct["grant"], **sketch)
    assert image["result"]["sketch"] == profile["step"]
    denied = await call(viewer, "render_sketch", grant=direct["grant"], error="denied", **sketch)
    assert "result" not in denied
    denied = await call(main, "check_design", grant=view["grant"], document=first, error="denied")
    assert "result" not in denied

    async def resize(client, status, height, *, error=None):
        grant = status["grant"]
        page = await call(client, "inspect", document=first, section="parameters", grant=grant)
        param, = [v for v in page["result"]["items"] if v["name"] == "height"]
        args = dict(grant=grant, document=first, parameter=param["parameter"], unit="mm",
                    value=height)
        if error:
            trial = await call(client, "preview_parameter", **args)
            assert math.isclose(trial["result"]["geometry_after"]["volume_mm3"], height * 1000)
        await call(client, "change_parameter", revision=page["revision"], error=error, **args)

    async def check(client, status, height):
        page = await call(client, "inspect", document=first, section="geometry", grant=status["grant"])
        assert math.isclose(page["result"]["items"][0]["volume_mm3"], height * 1000)

    await asyncio.gather(resize(left, a, 12), resize(right, b, 15))
    await resize(viewer, view, 18, error="read_only")
    await asyncio.gather(check(left, a, 12), check(right, b, 15), check(viewer, view, 10))
    print("Independent branches changed the same parameter. View could preview only.")

    await command(f"msg assistants:stop={a['label']}")
    # Wait for EOF from this helper while its SDK session is still open.
    async with asyncio.timeout(5):
        while output.statistics().open_send_streams:
            await asyncio.sleep(.05)
    await call(right, "documents", grant=a["grant"], error="denied")
    await resize(right, b, 16)
    await asyncio.gather(check(right, b, 16), check(main, direct, 10), check(viewer, view, 10))
    print("Stop closed one helper. The other branch stayed writable and Main was unchanged.")


async def run(tmp, app):
    async with AsyncExitStack() as stack:
        await exercise(tmp, app, stack)


if __name__ == "__main__":
    if sys.platform not in ("darwin", "linux"):
        raise SystemExit("Use a native Unix debug build with the isolated driver.")
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="cadara-clients-") as directory:
        tmp = Path(directory)
        (tmp / "projects").mkdir()
        process = subprocess.Popen(
            ["target/debug/hinagata"],
            env={**os.environ, "CADARA_PROJECTS_DIR": str(tmp / "projects"),
                 "CADARA_BACKGROUND": "1", "CADARA_DEBUG_DRIVER": str(tmp / "driver"),
                 "CADARA_MCP_DIR": str(tmp / "ipc")},
        )
        try:
            asyncio.run(run(tmp, process))
        finally:
            process.terminate()
            process.wait()
