"""Compare two enclosure recipes against the same debug binaries and fixture.

From the repository root, after building hinagata and hinagata-mcp, run
uv run --python 3.14 --no-project --with mcp==1.26.0 --with tiktoken python crates/desktop-mcp/tests/efficient_client.py

Count each workflow's tools/call params (name and arguments including grant and
request_id) and one structuredContent result as compact, sorted JSON. Exclude
the common setup, discovery, approval, transport, duplicate text, image bytes and the
separate verification and resize checks. Random UUIDs cause small run-to-run
token differences. The totals cover tool payloads only.
"""

import asyncio
import json
import math
import os
import subprocess
import sys
import tempfile
import uuid
from dataclasses import dataclass
from pathlib import Path

import tiktoken

from desktop_client import enclosure_workflow, exercise


def tokens(value):
    text = json.dumps(value, ensure_ascii=False, separators=(",", ":"), sort_keys=True)
    return len(tiktoken.get_encoding("o200k_base").encode_ordinary(text))


@dataclass
class Cost:
    calls: int = 0
    inputs: int = 0
    replies: int = 0

    def track(self, call):
        async def measured(tool, /, **args):
            # Supply the UUID ourselves and count the grant injected by exercise.
            if "revision" in args and "request_id" not in args:
                args["request_id"] = str(uuid.uuid4())
            reply = await call(tool, **args)
            args["grant"] = reply["grant"]
            self.calls += 1
            self.inputs += tokens({"name": tool, "arguments": args})
            self.replies += tokens(reply)
            return reply

        return measured

    @property
    def total(self):
        return self.inputs + self.replies

    def report(self, name):
        print(f"{name:<16} {self.calls:>5} {self.inputs:>8} {self.replies:>8} {self.total:>8}")


def op(group, doc, action, alias=None, **fields):
    item = dict(op=group + "_edit", document=doc, edit=dict(action=action, **fields))
    if alias:
        item["as"] = alias
    return item


async def thickness(call, case, *, all_walls=False):
    faces = await call("geometry", document=case, query="faces", detail="compact")
    page = faces["result"]
    assert page["next_offset"] is None
    for axis in (range(3) if all_walls else [2]):
        planes = sorted((f for f in page["items"] if abs(f["geometry"]["normal"][axis]) > .99),
                        key=lambda f: f["centroid_mm"][axis])
        # Each side wall has two faces. In Z the third plane is the open rim.
        assert len(planes) == (3 if axis == 2 else 4)
        picks = [page["selection_base"] | f["selection"] for f in planes]
        for first, second in zip(picks[::2], picks[1::2]):
            read = await call("geometry", document=case, query="measure",
                              snapshot=faces["snapshot"], first=first, second=second)
            assert any(math.isclose(q.get("distance_mm", 0), 2, abs_tol=1e-6)
                       for q in read["result"]["quantities"])


async def efficient_enclosure(call):
    async def create(tool, revision=None, **fields):
        if revision is None:
            revision = (await call("documents", detail="revision"))["revision"]
        return (await call(tool, revision=revision, **fields))["result"]["document"]

    async def batch(read, *operations):
        done = await call("batch", revision=read["revision"], operations=list(operations),
                          detail="compact")
        result = done["result"]
        assert not result["diagnostics"], result["diagnostics"]
        return result

    size = dict(width_mm=80, depth_mm=50)
    case = await create("create_box", name="Case", **size, height_mm=20)
    steps = await call("inspect", document=case, section="steps", detail="compact")
    footprint = steps["result"]["items"][0]["step"]
    lid = await create("create_box", steps["revision"], name="Lid", **size, height_mm=2)
    assembly = await create("create_document", kind="assembly", name="Enclosure")
    drawing = await create("create_document", kind="drawing", name="Case drawing")
    start = await call("documents", detail="revision")
    position = dict(translation_mm=[0, 0, 0], rotation_deg=[0, 0, 0])
    joint = dict(joint={"ref": "hinge"}, field="angle_deg")
    result = await batch(
        start,
        op("sketch", case, "offset", sketch=footprint, offset_mm=-20),
        op("sketch", case, "create", "pocket", name="Pocket", plane="xy", offset_mm=-18),
        op("sketch", case, "rectangle", sketch={"ref": "pocket"}, anchor="corner",
           xy_mm=[2, 2], width_mm="width - 4 mm", height_mm="depth - 4 mm"),
        op("part", case, "extrude", sketch={"ref": "pocket"}, name="Hollow",
           mode="subtract", depth_mm=20),
        op("assembly", assembly, "insert", "base", source_document=case, **position),
        op("assembly", assembly, "insert", "cover", source_document=lid, **position),
        op("assembly", assembly, "create_joint", "hinge", first={"ref": "cover"},
           second={"ref": "base"}, kind="revolute", axis="x", flip=True),
        op("assembly", assembly, "set_limit", **joint, bound="min", value=0),
        op("assembly", assembly, "set_limit", **joint, bound="max", value=90),
        op("drawing", drawing, "start_sheet", source_document=assembly, direction="front"),
    )
    ids = {key: obj["id"] for key, obj in result["aliases"].items()}
    front = result["operations"][-1]
    shape = await call("inspect", document=case, section="geometry", detail="compact")
    solid, = shape["result"]["items"]
    assert solid["bodies"] == 1 and math.isclose(solid["volume_mm3"], 80 * 50 * 20 - 76 * 46 * 18)
    await thickness(call, case)
    await call("render", document=case, view="front", section=dict(normal=[0, -1, 0], offset_mm=-25))
    motion = dict(joint=ids["hinge"], field="angle_deg", values=[0, 45, 90],
                  check_pair=[ids["base"], ids["cover"]])
    page = await call("sample_motion", document=assembly, motion=motion, detail="compact")
    assert not page["result"]["continuous"]
    for angle, pose in zip(motion["values"], page["result"]["samples"], strict=True):
        assert math.isclose(pose["motion"]["reached"], angle, abs_tol=1e-6)
        assert pose["comparison"]["status"] == "contact"

    def draw(action, **fields):
        return op("drawing", drawing, action, sheet=front["sheet"], **fields)

    async def drive(read, angle, *edits):
        done = await batch(read, op("assembly", assembly, "drive_joint", joint=ids["hinge"],
                                    field="angle_deg", value=angle), *edits)
        reached = done["operations"][0]["motion"]["reached"]
        assert math.isclose(reached, angle, abs_tol=1e-6)
        return await call("render", document=assembly, view="isometric",
                          focus=dict(mode="highlight", path=[ids["cover"]]))

    opened = await drive(page, 60)
    await drive(opened, 0,
                draw("set_title", field="number", text="ENC-01"),
                draw("add_side", parent=front["view"], side="right", gap_mm=15))

    async def read():
        return await call("inspect", document=drawing, section="drawing", detail="compact")

    # Use the same positions as enclosure_workflow, including its label offsets.
    projected = await read()
    views = [r for r in projected["result"]["items"] if r["type"] == "view"]
    assert len(views) == 2 and all(v["status"] == "projected" for v in views)
    await batch(projected, *(draw("add_dimension", view=v["view"], picks={"overall": "width"},
                                  at_mm=label_position(v)) for v in views))
    check_drawing((await read())["result"]["items"], assembly, 80)
    return assembly, drawing


def label_position(view):
    low, high = view["bounds_mm"]
    return [(low[0] + high[0]) / 2, low[1] - 12]


def check_drawing(rows, assembly, width):
    sheet, = [r for r in rows if r["type"] == "sheet"]
    assert sheet["projection_angle"] == "first"
    views = [r for r in rows if r["type"] == "view"]
    dimensions = [r for r in rows if r["type"] == "dimension"]
    assert len(views) == len(dimensions) == 2
    front, = [v for v in views if v.get("direction") == "front"]
    side, = [v for v in views if v.get("parent") == front["view"]]
    assert side["side"] == side["effective_direction"] == "right"
    assert side["effective_scale"] == front["effective_scale"]
    # In first angle the right-hand view appears to the left of the front.
    assert side["gap_mm"] == 15 and side["at_mm"][1] == front["at_mm"][1]
    assert math.isclose(front["bounds_mm"][0][0] - side["bounds_mm"][1][0], 15, abs_tol=.001)
    for view, span in [(front, width), (side, 50)]:
        assert view["source_document"] == assembly and view["status"] == "projected"
        mark, = [d for d in dimensions if d["view"] == view["view"]]
        assert view["collision"] is None and mark["collision"] is None
        assert mark["trust"] == "sure" and mark["export"] == "included"
        assert mark["kind"] == "aligned" and math.isclose(mark["value_mm"], span, abs_tol=1e-6)
        assert math.dist(mark["at_mm"], label_position(view)) < .001
    return front, side


async def resize(call, case, lid, assembly, drawing, original):
    edits = []
    for doc in (case, lid):
        page = await call("inspect", document=doc, section="parameters", detail="compact")
        width, = [p for p in page["result"]["items"] if p["name"] == "width"]
        edits.append(op("part", doc, "edit_parameter", parameter=width["parameter"], expression="100 mm"))
    await call("batch", revision=page["revision"], operations=edits, detail="compact")
    await thickness(call, case, all_walls=True)
    rows = (await call("inspect", document=drawing, section="drawing", detail="compact"))["result"]["items"]
    front, side = check_drawing(rows, assembly, 100)
    old_front, old_side = original
    assert (front["view"], side["view"]) == (old_front["view"], old_side["view"])
    assert front["at_mm"] == old_front["at_mm"]
    paper, model = front["effective_scale"]
    assert math.isclose(old_side["at_mm"][0] - side["at_mm"][0], 10 * paper / model, abs_tol=.001)


async def benchmark(call, workflow):
    cost = Cost()
    assembly, drawing = await workflow(cost.track(call))
    docs = (await call("documents"))["result"]["items"]
    case, lid = [next(d["document"] for d in docs if d["name"] == name) for name in ("Case", "Lid")]
    # Check both recipes after the last drive. Keep verification outside the cost.
    measures = []
    for doc in (case, lid, assembly):
        shape, = (await call("inspect", document=doc, section="geometry"))["result"]["items"]
        assert shape["issue_count"] == 0
        measures.extend([shape["bodies"], shape["volume_mm3"], shape["area_mm2"],
                         *shape["centroid_mm"], *shape["bounds"]["min_mm"], *shape["bounds"]["max_mm"]])
    rows = (await call("inspect", document=drawing, section="drawing"))["result"]["items"]
    sheet, = [r for r in rows if r["type"] == "sheet"]
    assert sheet["title_block"]["number"] == "ENC-01"
    views = check_drawing(rows, assembly, 80)
    for view in views:
        measures.extend([*view["at_mm"], *view["bounds_mm"][0], *view["bounds_mm"][1]])
    extra = Cost()
    if workflow is efficient_enclosure:
        await resize(extra.track(call), case, lid, assembly, drawing, views)
        print("Resized to 100 mm. Four walls and the base each measured 2 mm.")
        guide = await call("capabilities", guide="sketch")
        single = await call("capabilities", guide="sketch", action="rectangle")
        print(f"Sketch discovery reply tokens, full guide {tokens(guide)}, rectangle {tokens(single)}.")
    return cost, measures, extra


def run(workflow):
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="cadara-cost-") as directory:
        tmp = Path(directory)
        (tmp / "projects").mkdir()
        app = subprocess.Popen(
            ["target/debug/hinagata"], stdout=sys.stderr,
            env={**os.environ, "CADARA_PROJECTS_DIR": str(tmp / "projects"),
                 "CADARA_BACKGROUND": "1", "CADARA_DEBUG_DRIVER": str(tmp / "driver"),
                 "CADARA_MCP_DIR": str(tmp / "ipc")},
        )
        try:
            return asyncio.run(exercise(tmp, app, extra_workflow=lambda call: benchmark(call, workflow)))
        finally:
            app.terminate()
            app.wait()


if __name__ == "__main__":
    if sys.platform not in ("darwin", "linux"):
        raise SystemExit("Use a native Unix debug build with the isolated driver.")
    old, before, _ = run(enclosure_workflow)
    new, after, extra = run(efficient_enclosure)
    assert all(math.isclose(a, b, rel_tol=1e-7, abs_tol=1e-6) for a, b in zip(before, after, strict=True))
    print("Matching body counts, volumes, areas, centroids, bounds, linked views and dimensions.")
    print("o200k_base tokens for compact JSON params and one structured reply per design call.")
    print("Excludes setup, discovery, approval, images, transport and separate checks.")
    print("Workflow         Calls    Input    Reply    Total")
    old.report("Original")
    new.report("Efficient")
    extra.report("Resize only")
    assert new.calls < old.calls and new.total < old.total
    print(f"{old.calls - new.calls} fewer calls, {1 - new.total / old.total:.1%} fewer tokens.")
