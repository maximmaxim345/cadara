"""Run from the root with freshly built native debug binaries and Python 3.11+ with MCP 1.26.0.

The driver sets up disposable models and approves connections and exports.
The client inspects and edits the design through the example stdio configuration.
"""

import asyncio
import base64
import json
import math
import os
import struct
import subprocess
import sys
import tempfile
import uuid
import zlib
from pathlib import Path
from xml.etree import ElementTree
from zipfile import ZipFile

from jsonschema import Draft202012Validator
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

from assembly_client import assembly_tools_workflow, inline_part_workflow, new_part_workflow
from pattern_client import pattern_workflow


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
    return doc


async def exact_geometry(call, doc):
    async def read(query, **fields):
        return await call("geometry", document=doc, query=query, **fields)

    bodies = await read("bodies")
    snapshot = bodies["snapshot"]
    body, = bodies["result"]["items"]
    compact, = (await read("bodies", snapshot=snapshot, detail="compact"))["result"]["items"]
    assert isinstance(body["name"], str) and body["name"] and compact["name"] == body["name"]
    assert compact["step"] == body["step"]
    props = (await read("properties", snapshot=snapshot, first=body["selection"]))["result"]
    assert math.isclose(props["volume_mm3"], 12000)
    assert "mass_g" in props or "mass_unavailable" in props
    assert (await read("dependencies"))["result"]["items"]
    assert not (await read("datums"))["result"]["items"]
    assert not (await read("lost"))["result"]["items"]
    steps = (await call("inspect", document=doc, section="steps"))["result"]["items"]
    profile = steps[0]["step"]
    region, = (await read("regions", sketch=profile))["result"]["items"]
    assert region["sketch"] == profile and region["holes"] == 0
    assert not (await read("diagnostics"))["result"]["items"]
    for query, count in (("faces", 6), ("edges", 12), ("vertices", 8)):
        page = await read(query, snapshot=snapshot)
        assert len(page["result"]["items"]) == count
        assert page["result"]["next_offset"] is None
    faces = (await read("faces", snapshot=snapshot))["result"]["items"]
    ends = [f for f in faces if math.isclose(f["area_mm2"], 1000)]
    assert len(ends) == 2
    first, second = [f["selection"] for f in ends]
    single = await read("measure", snapshot=snapshot, first=first)
    assert any(math.isclose(q.get("area_mm2", 0), 1000) for q in single["result"]["quantities"])
    pair = await read("measure", snapshot=snapshot, first=first, second=second)
    assert any(math.isclose(q.get("distance_mm", 0), 12) for q in pair["result"]["quantities"])
    print("exact_geometry passed. Measured the two 1000 mm² faces 12 mm apart.")


async def render_views(call, doc):
    async def render(**options):
        return await call("render", document=doc, width_px=480, height_px=320, **options)

    front = await render(view="front")
    assert front["result"]["eye"] == [0, -1, 0]
    assert math.isclose(front["result"]["mm_per_px"], 40 / 432)
    tile = dict(full_width_px=1920, full_height_px=1280, x_px=480, y_px=320)
    for crop in [None, dict(center_mm=[18, 12, 6], width_mm=24)]:
        options = dict(crop=crop) if crop else {}
        tile_reply = await render(view="front", tile=tile, **options)
        assert tile_reply["revision"] == front["revision"]
        detail = tile_reply["result"]
        scale = crop["width_mm"] / 1920 if crop else front["result"]["mm_per_px"] / 4
        x, y, z = (crop or front["result"])["center_mm"]
        assert detail["tile"] == tile and math.isclose(detail["mm_per_px"], scale)
        assert (detail["width_px"], detail["height_px"]) == (480, 320)
        # This tile's center is 240 pixels left and 160 pixels above canvas center.
        assert math.dist(detail["center_mm"], [x - 240 * scale, y, z + 160 * scale]) < 1e-6
    outside = await render(view="front", tile=dict(tile, x_px=1441), expect_error=True)
    assert outside["code"] == "invalid"
    bodies = await call("geometry", document=doc, query="bodies")
    step = bodies["result"]["items"][0]["step"]
    for mode in ("highlight", "isolate", "fit"):
        focused = await render(view="right", focus={"mode": mode, "body_step": step})
        assert focused["result"]["focus"]["body_step"] == step
    faces = await call("geometry", document=doc, query="faces")
    normal = faces["result"]["items"][0]["geometry"]["normal"]
    up = [0, 0, 1] if abs(normal[2]) < 0.9 else [0, 1, 0]
    detail = await render(view={"eye": normal, "up": up},
                          crop={"center_mm": [20, 12, 6], "width_mm": 8})
    assert math.isclose(detail["result"]["mm_per_px"], 8 / 480)
    for flip in (False, True):
        image = await render(view={"eye": [1, -2, -3 if flip else 3], "up": [0, 1, 0]},
                             section={"normal": [0, 0, 1], "offset_mm": 6, "flip": flip})
        assert image["revision"] == front["revision"]
        assert image["result"]["section"]["hatch"]
    print("render_views passed. Checked views, tiles, body focus, crop and two section directions.")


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
    assert result["request_id"] == request and result["revision"] != rev
    assert result["result"]["operations"][1]["distance_mm"] == 11
    fresh = await call("snapshot", document=doc, lookup=request)
    assert fresh["result"]["committed"] and fresh["snapshot"] != page["snapshot"]
    restored = await call("batch", revision=fresh["revision"],
                          operations=[dict(first, step=pick["step"], distance_mm=9)])
    assert restored["revision"] != result["revision"]
    # The answer to a write is enough for the next one.
    again = await call("batch", revision=restored["revision"],
                       operations=[dict(first, step=pick["step"], distance_mm=9.5)])
    late = await call("batch", expect_error=True, revision=restored["revision"],
                      operations=[dict(first, step=pick["step"], distance_mm=9)])
    assert late["code"] == "stale" and "Your own last write" in late["error"], late
    await call("batch", revision=again["revision"],
               operations=[dict(first, step=pick["step"], distance_mm=9)])
    print("edit_batch passed. Trial, cancellation, staged commit and direct edit.")


async def assembly_drawing(call):
    docs = (await call("documents"))["result"]["items"]
    plate, = [d["document"] for d in docs if d["kind"] == "Part" and d["name"] != "Traced"]
    workshop, = [d["document"] for d in docs if d["name"] == "Workshop"]
    populated, empty = {}, {}
    for doc in docs:
        if doc["kind"] in ("Assembly", "Drawing") and doc["document"] != workshop:
            rows = await call("inspect", document=doc["document"], section="items")
            group = populated if rows["result"]["items"] else empty
            group[doc["kind"]] = doc["document"]
    assembly, drawing = populated["Assembly"], populated["Drawing"]

    async def items(section):
        return (await call("inspect", document=assembly, section=section))["result"]["items"]

    rows = await items("items")
    placements = [r["placement"] for r in rows if "placement" in r]
    assert len(set(placements)) == 2 and any("joint" in r for r in rows), rows
    faces = await call("geometry", document=assembly, query="faces", path=[placements[0]])
    pick = faces["result"]["items"][0]["selection"]
    assert pick["path"] == [placements[0]]
    measured = await call("geometry", document=assembly, query="measure",
                          snapshot=faces["snapshot"], first=pick)
    assert any(q.get("area_mm2", 0) > 0 for q in measured["result"]["quantities"])
    assert isinstance(await items("parameters"), list)
    assert (await items("geometry"))[0]["volume_mm3"] > 0
    assert not await items("issues")
    await call("inspect", document=assembly, section="image")
    for mode in ("highlight", "isolate", "fit"):
        options = {} if mode == "highlight" else {
            "section": {"normal": [0, 0, 1], "offset_mm": 4}
        }
        focused = await call("render", document=assembly, view="isometric",
                             focus={"path": [placements[0]], "mode": mode}, **options)
        assert focused["result"]["focus"]["mode"] == mode
    await discussion(call, assembly, placement=placements[0])
    sheet = (await call("inspect", document=drawing, section="items"))["result"]["items"]
    assert any(r.get("source_document") == assembly for r in sheet)
    assert any("paper_mm" in r for r in sheet)
    print("assembly_drawing passed. Checked joint, placement pin and drawing source.")
    return plate, assembly, drawing, empty, workshop


async def nested_workflow(call, source, empty):
    """Populate an existing Assembly and the first sheet of an empty Drawing together."""
    assembly, drawing = empty["Assembly"], empty["Drawing"]

    async def items(doc, section):
        return await call("inspect", document=doc, section=section)

    before = await items(assembly, "assembly")
    assert not before["result"]["items"] and not (await items(drawing, "drawing"))["result"]["items"]
    insert = dict(op="assembly_edit", document=assembly,
                  edit=dict(action="insert", source_document=source,
                            translation_mm=[0, 0, 0], rotation_deg=[0, 0, 0]))
    sheet = dict(op="drawing_edit", document=drawing,
                 edit=dict(action="start_sheet", source_document=assembly, direction="front"))
    # A second first sheet fails. Neither of the preceding edits may be delivered.
    failed = await call("batch", revision=before["revision"], operations=[insert, sheet, sheet],
                        expect_error=True)
    assert failed["operation_index"] == 2, failed
    assert (await items(assembly, "assembly"))["result"] == before["result"]
    assert not (await items(drawing, "drawing"))["result"]["items"]
    await call("batch", revision=before["revision"], operations=[insert, sheet])
    instance, = (await items(assembly, "assembly"))["result"]["items"]
    assert instance["grounded"] and instance["source_document"] == source
    view, = [r for r in (await items(drawing, "drawing"))["result"]["items"] if r["type"] == "view"]
    assert view["source_document"] == assembly and view["status"] == "projected"
    print("nested_workflow passed. Checked atomic failure, nested placement and first sheet.")


async def assembly_workflow(call, doc, assembly, box):

    async def read():
        return await call("inspect", document=assembly, section="assembly")

    def op(action, alias=None, **fields):
        item = {"op": "assembly_edit", "document": assembly,
                "edit": {"action": action, **fields}}
        if alias:
            item["as"] = alias
        return item

    async def batch(page, *operations, preview=False):
        result = await call("batch", revision=page["revision"], operations=list(operations),
                            preview=preview)
        return result["result"]["operations"]

    before = await read()
    rows = before["result"]["items"]
    original, = [row for row in rows if "joint" in row]
    assert original["kind"] == "rigid" and not original["error"]
    base, = [row for row in rows if row.get("grounded") and row["source_document"] == doc]
    moving, = [row for row in rows if "instance" in row and not row["grounded"]]
    for placement in [moving, base]:
        assert len(placement["stored"]["translation_mm"]) == 3 and placement["solved"]
    assert not any("link" in row for row in rows)
    joint = original["joint"]
    pair = [moving["instance"], base["instance"]]
    assert before["result"]["solves_together"]
    # A legacy assembly can be upgraded once. A new one already solves together.
    refused = await call("batch", revision=before["revision"], expect_error=True,
                         operations=[op("solve_together", joint=joint)])
    assert refused["operation_index"] == 0 and refused["code"] == "design"
    bounds = {"joint": joint, "field": "angle_deg"}
    edits = [op("change_joint_kind", joint=joint, kind="revolute"),
             op("set_limit", **bounds, bound="min", value=0),
             op("set_limit", **bounds, bound="max", value=90),
             op("drive_joint", **bounds, value=120, check_pair=pair)]
    for kind, field, value in [("planar", "first_across_mm", 5), ("ball", "tilt_deg", 30)]:
        poses = await batch(before, op("change_joint_kind", joint=joint, kind=kind),
                            op("drive_joint", joint=joint, field=field, value=value), preview=True)
        assert math.isclose(poses[-1]["motion"]["reached"], value)
    trial = await batch(before, *edits, preview=True)
    assert math.isclose(trial[-1]["motion"]["reached"], 90)
    fresh = await read()
    assert fresh["result"]["items"] == rows
    applied = await batch(fresh, *edits)
    assert applied[-1]["motion"]["requested"] == 120
    assert math.isclose(applied[-1]["motion"]["reached"], 90)
    assert moving["instance"] in applied[-1]["changed_ids"]
    actual = await read()
    hinge, = [row for row in actual["result"]["items"] if row.get("joint") == joint]
    assert hinge["kind"] == "revolute" and hinge["moving_instance"] == moving["instance"]
    assert hinge["limits"]["angle_deg"] == {"min": 0, "max": 90}
    assert math.isclose(hinge["angle_deg"], 90)
    samples = (await call("sample_motion", document=assembly,
                          motion=dict(**bounds, values=[0, 45, 120], check_pair=pair)))["result"]
    assert not samples["continuous"]
    for pose, value in zip(samples["samples"], [0, 45, 90], strict=True):
        assert math.isclose(pose["motion"]["reached"], value, abs_tol=1e-6)
        assert pose["comparison"]["placements"] == pair
        assert pose["comparison"]["status"] in ("gap", "contact", "interference")
    current = await read()
    assert current["result"] == actual["result"]

    # Exercise a separate pair of plates without modifying the original joint.
    first, second = {"ref": "first"}, {"ref": "second"}
    screw, ratio = {"ref": "screw"}, {"ref": "ratio"}
    part = dict(source_document=doc, rotation_deg=[0, 0, 0])
    linked = await batch(
        current,
        op("insert", "first", **part, translation_mm=[200, 0, 0]),
        op("ground", instance=first, grounded=True),
        op("insert", "second", **part, translation_mm=[300, 0, 0]),
        op("move", instance=second, translation_mm=[200, 0, 0], rotation_deg=[0, 0, 30]),
        op("create_joint", "screw", first=second, second=first, kind="cylindrical",
           axis="z", flip=True),
        op("set_limit", joint=screw, field="offset_mm", bound="max", value=3),
        op("create_link", "ratio", sides=[dict(joint=screw, field="angle_deg", per=360),
                                          dict(joint=screw, field="offset_mm", per=2)],
           reversed=False),
        op("drive_joint", joint=screw, field="angle_deg", value=900),
        op("reverse_link", link=ratio),
        op("remove_link", link=ratio),
        op("drive_joint", joint=screw, field="offset_mm", value=1),
        op("set_axis", joint=screw, axis="x"),
        op("flip_joint", joint=screw),
        op("remove_joint", joint=screw),
        op("ground", instance=first, grounded=False),
        op("remove_instance", instance=first),
        preview=True,
    )
    screw_pose, slide = [item for item in linked if "motion" in item]
    assert math.isclose(slide["motion"]["reached"], 1)
    assert math.isclose(screw_pose["motion"]["reached"], 540)
    assert math.isclose(screw_pose["joints"][0]["offset_mm"], 3)
    current = await read()
    assert current["result"] == actual["result"]
    await batch(current, op("drive_joint", **bounds, value=0),
                op("clear_limit", **bounds, bound="max"),
                op("clear_limit", **bounds, bound="min"),
                op("change_joint_kind", joint=joint, kind="rigid"))
    final = await read()
    restored, = [row for row in final["result"]["items"] if row.get("joint") == joint]
    assert restored["kind"] == "rigid" and not restored["error"]
    assert math.isclose(restored["angle_deg"], 0, abs_tol=1e-6)

    # Override the Bracket on just this placement. The source stays 40 x 25 x 12 mm.
    params = await call("inspect", document=box, section="parameters")
    height, = [p["parameter"] for p in params["result"]["items"] if p["name"] == "height"]
    placed = await batch(params,
                         op("insert", "block", source_document=box,
                            translation_mm=[200, 0, 0], rotation_deg=[0, 0, 0]),
                         op("rename_instance", instance={"ref": "block"}, name="Carriage"),
                         op("set_override", instance={"ref": "block"}, parameter=height,
                            expression="16 mm"))
    block = placed[0]["id"]

    async def volume():
        bodies = await call("geometry", document=assembly, query="bodies", path=[block])
        body, = bodies["result"]["items"]
        props = await call("geometry", document=assembly, query="properties",
                           snapshot=bodies["snapshot"], first=body["selection"])
        return props["result"]["volume_mm3"]

    changed = await read()
    rows = changed["result"]["items"]
    carriage, = [r for r in rows if r.get("instance") == block]
    assert carriage["name"] == "Carriage" and carriage["override_count"] == 1
    override, = [r for r in rows if r.get("override_of") == block]
    assert override["parameter"] == height and override["expression"] == "16 mm"
    assert math.isclose(await volume(), 16000)
    source = await call("inspect", document=box, section="geometry")
    assert math.isclose(source["result"]["items"][0]["volume_mm3"], 12000)
    await batch(changed, op("reset_override", instance=block, parameter=height))
    reset = (await read())["result"]["items"]
    assert not any(r.get("override_of") == block for r in reset)
    assert math.isclose(await volume(), 12000)

    # A parameter of the Assembly places the block and keeps doing so under another name.
    lift = {"ref": "lift"}
    added = await batch(
        await read(),
        op("add_parameter", "lift", name="lift", expression="30 mm"),
        op("set_expression", item=block, field="z_mm", expression="lift + 5 mm"),
        op("edit_parameter", parameter=lift, expression="40 mm"),
        op("rename_parameter", parameter=lift, name="height"),
    )
    lifted = added[0]["id"]
    assert added[3]["parameter"]["used_by"] == [block]
    raised = await read()
    rows = raised["result"]["items"]
    parameter, = [r for r in rows if r.get("parameter") == lifted]
    assert parameter["name"] == "height" and parameter["value"] == 40
    placed, = [r for r in rows if r.get("instance") == block]
    assert math.isclose(placed["stored"]["translation_mm"][2], 45)
    assert placed["formulas"][0]["expression"] == "height + 5 mm"
    await batch(raised, op("clear_expression", item=block, field="z_mm"),
                op("remove_parameter", parameter=lifted))
    rows = (await read())["result"]["items"]
    assert not any(r.get("parameter") == lifted or "formulas" in r for r in rows)

    # Join the block to a circular rim on the plate, then move that snap to a face.
    fixed = base["instance"]
    faces = await call("geometry", document=assembly, query="faces", path=[block])
    bottom = min(faces["result"]["items"], key=lambda f: f["centroid_mm"][2])
    edges = await call("geometry", document=assembly, query="edges", path=[fixed],
                       snapshot=faces["snapshot"])
    rim = next(e for e in edges["result"]["items"] if e["geometry"]["type"] == "circle")
    joined = await batch(
        edges,
        op("create_joint", "screw", first=block, second=fixed, kind="cylindrical",
           axis="z", flip=False, picks=[bottom["selection"], rim["selection"]]),
        op("rename_joint", joint=screw, name="Feed screw"),
        op("create_link", "ratio", sides=[dict(joint=screw, field="angle_deg", per=360),
                                          dict(joint=screw, field="offset_mm", per=2)],
           reversed=False),
        op("rename_link", link=ratio, name="Pitch"),
    )
    screw_id, link_id = joined[0]["id"], joined[2]["id"]
    linked = await read()
    rows = linked["result"]["items"]
    feed, = [r for r in rows if r.get("joint") == screw_id]
    pitch, = [r for r in rows if r.get("link") == link_id]
    assert feed["name"] == "Feed screw" and not feed["error"]
    assert pitch["name"] == "Pitch" and not pitch["failed"]
    assert feed["first"]["kind"] == "face_center" and feed["second"]["kind"] == "circle_center"
    assert math.dist(feed["second"]["frame"]["translation_mm"], rim["centroid_mm"]) < 1e-6
    stale = await call("batch", revision=linked["revision"], expect_error=True, operations=[
        op("repick_snap", joint=screw_id, side="second", instance=fixed, picks=[rim["selection"]])])
    assert stale["code"] == "stale" and stale["operation_index"] == 0
    faces = await call("geometry", document=assembly, query="faces", path=[fixed])
    top = max(faces["result"]["items"], key=lambda f: f["centroid_mm"][2])
    await batch(faces, op("repick_snap", joint=screw_id, side="second", instance=fixed,
                          picks=[top["selection"]]))
    repicked = await read()
    moved, = [r for r in repicked["result"]["items"] if r.get("joint") == screw_id]
    assert not moved["error"] and moved["second"]["kind"] == "face_center"
    assert moved["first"]["instance"] == block and moved["second"]["instance"] == fixed
    assert moved["axis"] == feed["axis"] and moved["flip"] == feed["flip"]
    assert math.dist(moved["second"]["frame"]["translation_mm"], top["centroid_mm"]) < 1e-6
    await batch(repicked, op("remove_link", link=link_id), op("remove_joint", joint=screw_id),
                op("remove_instance", instance=block))
    assert (await read())["result"] == final["result"]
    print("assembly_workflow passed. Checked hinge poses, linked motion, overrides, parameters and snaps.")


async def drawing_workflow(call, doc, part):
    async def read():
        return await call("inspect", document=doc, section="drawing")

    first = await read()
    rows = first["result"]["items"]
    sheet, = [r for r in rows if r["type"] == "sheet"]
    base, = [r for r in rows if r["type"] == "view"]
    assert sheet["paper_mm"] == [297, 210] and base["status"] == "projected"
    assert base["direction"] == "front" and base["source_document"]
    assert base["at_mm"] == [153.5, 116]
    docs = (await call("documents"))["result"]["items"]
    assert any(row["document"] == part and row["kind"] == "Part" for row in docs)

    def change(action, **fields):
        return {"op": "drawing_edit", "document": doc,
                "edit": {"action": action, "sheet": sheet["sheet"], **fields}}

    trial = change("set_title", field="number", text="Trial")
    await call("batch", revision=first["revision"], operations=[trial], preview=True)
    unchanged = await read()
    assert unchanged["result"]["items"] == rows
    await call("batch", revision=unchanged["revision"], operations=[
        change("set_sheet", paper="a3", landscape=False, scale=[1, 4],
               projection_angle="third", length_unit="inch"),
        change("set_title", field="number", text="EB-02"),
        {**change("add_note", text="Gauge"), "as": "inspection_note"},
        change("edit_note", note={"ref": "inspection_note"},
               text="Gauge\n\nAfter bending", at_mm=[50, 70]),
        change("add_base", source_document=base["source_document"],
               direction="top", at_mm=[150, 320]),
        change("add_side", parent=base["view"], side="right", gap_mm=20),
    ])
    updated = await read()
    rows = updated["result"]["items"]
    paper, = [r for r in rows if r["type"] == "sheet"]
    assert paper["paper_mm"] == [297, 420] and paper["scale"] == [1, 4]
    assert paper["projection_angle"] == "third" and paper["length_unit"] == "inch"
    assert paper["title_block"]["number"] == "EB-02"
    front, = [r for r in rows if r.get("direction") == "front"]
    side, = [r for r in rows if r.get("parent") == base["view"]]
    top, = [r for r in rows if r.get("direction") == "top"]
    assert side["effective_scale"] == [1, 4] and side["gap_mm"] == 20
    assert side["source_document"] == front["source_document"]
    assert side["effective_direction"] == "right"
    assert side["at_mm"][0] > front["at_mm"][0]
    assert side["at_mm"][1] == front["at_mm"][1]
    assert abs(side["bounds_mm"][0][0] - front["bounds_mm"][1][0] - 20) < .001
    note, = [r for r in rows if r["type"] == "note"]
    assert note["text"] == "Gauge\n\nAfter bending" and note["at_mm"] == [50, 70]
    assert note["bounds_mm"] and note["collision"] is None
    await call("batch", revision=updated["revision"], operations=[
        change("edit_view", view=top["view"], source_document=part,
               direction="back", at_mm=[101, 305], scale=[1, 2],
               hidden=True, tangent=True, centers=False, center_lines=True),
        change("edit_view", view=side["view"], side="above", gap_mm=25),
    ])
    revised = await read()
    rows = revised["result"]["items"]
    moved, = [r for r in rows if r.get("view") == top["view"]]
    assert moved["source_document"] == part and moved["direction"] == "back"
    assert moved["effective_scale"] == [1, 2] and moved["at_mm"] == [101, 305]
    assert moved["hidden"] and moved["tangent"] and not moved["centers"]
    assert moved["center_lines"] and not front["center_lines"]
    shifted, = [r for r in rows if r.get("view") == side["view"]]
    assert shifted["side"] == "above" and shifted["gap_mm"] == 25
    assert shifted["at_mm"][1] > front["at_mm"][1]
    # The Part fixture has four 8 mm holes. Top exposes their actual rims.
    await call("batch", revision=revised["revision"], operations=[
        change("edit_view", view=top["view"], direction="top", hidden=False)
    ])

    async def rims():
        page = await call("drawing_items", document=doc)
        snapshot = page["snapshot"]
        candidates = []
        while True:
            candidates.extend(r for r in page["result"]["items"]
                              if r["view"] == top["view"] and "diameter" in r["single_kinds"])
            offset = page["result"]["next_offset"]
            if offset is None:
                break
            page = await call("drawing_items", document=doc,
                              snapshot=snapshot, offset=offset)
            assert page["snapshot"] == snapshot
        assert len(candidates) >= 4
        candidates.sort(key=lambda r: r["bounds_mm"][0])
        assert all(r["selection"]["snapshot"] == snapshot for r in candidates)
        return page["revision"], candidates

    revision, choices = await rims()
    await call("batch", revision=revision, operations=[
        change("add_dimension", view=top["view"], picks=[choices[-1]["selection"]],
               kind="diameter", at_mm=[123, 317])
    ])
    annotated = await read()
    dim, = [r for r in annotated["result"]["items"] if r["type"] == "dimension"]
    assert dim["trust"] == "sure" and math.isclose(dim["value_mm"], 8)
    assert dim["display_unit"] == "inch" and dim["kind"] == "diameter"
    # Confirmation is reserved for repaired references.
    refused = await call("batch", revision=annotated["revision"], expect_error=True,
                         operations=[change("confirm_dimension", dimension=dim["dimension"])])
    assert refused["operation_index"] == 0 and refused["code"] == "invalid"
    await call("batch", revision=annotated["revision"], operations=[
        change("edit_dimension", dimension=dim["dimension"], kind="radius",
               decimals=4, at_mm=[120, 315])
    ])
    radius, = [r for r in (await read())["result"]["items"] if r["type"] == "dimension"]
    assert radius["dimension"] == dim["dimension"] and radius["decimals"] == 4
    assert radius["kind"] == "radius" and math.isclose(radius["value_mm"], 4)
    assert all(abs(a - b) < .01 for a, b in zip(radius["at_mm"], [120, 315]))
    # A tolerance and own text leave the measured value readable.
    async def written(**fields):
        revision = (await read())["revision"]
        await call("batch", revision=revision, operations=[
            change("edit_dimension", dimension=dim["dimension"], **fields)])
        row, = [r for r in (await read())["result"]["items"] if r["type"] == "dimension"]
        return row
    number = radius["label"]
    row = await written(tolerance={"symmetric_mm": 0.254}, text={"before": "2x "})
    assert row["label"] == f"2x {number} ±0.0100" and row["measured_label"] == number
    assert math.isclose(row["tolerance"]["symmetric_mm"], .254)
    row = await written(text={"instead": "see note"})
    assert row["label"] == "see note" and row["measured_label"] == number
    assert math.isclose(row["value_mm"], 4) and "tolerance" not in row
    row = await written(text="measured")
    assert row["label"] == number and "measured_label" not in row
    revision, choices = await rims()
    await call("batch", revision=revision, operations=[
        change("repick_dimension", dimension=dim["dimension"],
               picks=[choices[0]["selection"]], kind="diameter")
    ])
    fixed = await read()
    restored, = [r for r in fixed["result"]["items"] if r["type"] == "dimension"]
    assert restored["dimension"] == dim["dimension"] and restored["trust"] == "sure"
    assert math.isclose(restored["value_mm"], 8) and restored["at_mm"] != radius["at_mm"]
    # Overall spans stay in model millimeters on this half-scale, inch-labelled view.
    await call("batch", revision=fixed["revision"], operations=[
        change("add_dimension", view=top["view"], picks={"overall": "width"}),
        change("repick_dimension", dimension=dim["dimension"], picks={"overall": "height"},
               at_mm=[135, 305]),
        change("add_base", source_document=part, direction="right", at_mm="auto"),
    ])
    spans = await read()
    rows = spans["result"]["items"]
    width, = [r for r in rows if r["type"] == "dimension" and r["dimension"] != dim["dimension"]]
    height, = [r for r in rows if r.get("dimension") == dim["dimension"]]
    for mark, length in [(width, 80), (height, 50)]:
        assert mark["view"] == top["view"] and math.isclose(mark["value_mm"], length)
        assert mark["trust"] == "sure" and mark["display_unit"] == "inch"
        assert mark["label_bounds_mm"] and mark["collision"] is None
    assert math.dist(height["at_mm"], [135, 305]) < .01
    auto, = [r for r in rows if r.get("direction") == "right"]
    assert auto["source_document"] == part and auto["collision"] is None
    image = await call("render_sheet", document=doc, sheet=sheet["sheet"], width_px=600, height_px=840)
    assert image["revision"] == spans["revision"]
    assert image["result"]["sheet"] == sheet["sheet"]
    assert image["result"]["paper_mm"] == [297, 420]
    assert image["result"]["mm_per_px"] >= .5
    await call("render_sheet", document=doc, sheet=str(uuid.uuid4()), expect_error=True)
    # A second sheet gets a name and goes first, which leaves the first sheet as it is.
    await call("batch", revision=spans["revision"], operations=[
        {"op": "drawing_edit", "document": doc, "as": "holes",
         "edit": {"action": "add_sheet", "source_document": part, "direction": "top"}},
        change("rename_sheet", sheet={"ref": "holes"}, name="Hole pattern"),
        change("move_sheet", sheet={"ref": "holes"}, position=1),
    ])
    spans = await read()
    pages = [r for r in spans["result"]["items"] if r["type"] == "sheet"]
    assert [r["name"] for r in pages] == ["Hole pattern", sheet["name"]]
    assert pages[0]["paper_mm"] == [297, 420] and pages[1]["sheet"] == sheet["sheet"]
    low, high = auto["bounds_mm"]
    for row in rows:
        if row != auto and "bounds_mm" in row:
            a, b = row["bounds_mm"]
            assert any(high[i] <= a[i] or low[i] >= b[i] for i in (0, 1))
    await call("batch", revision=spans["revision"], operations=[
        change("delete_view", view=auto["view"]),
        change("delete_dimension", dimension=width["dimension"]),
        change("delete_dimension", dimension=dim["dimension"]),
        change("delete_view", view=top["view"]), change("delete_note", note=note["note"])
    ])
    final = (await read())["result"]["items"]
    assert all(r.get("view") != top["view"] and r.get("note") != note["note"] for r in final)
    assert any(r.get("view") == side["view"] for r in final)
    assert not any(r["type"] == "dimension" for r in final)
    print("drawing_workflow passed. Checked sheet, views, title, notes, dimensions and paper placement.")


async def part_commands(call, doc):
    """Apply each finish to the same 40 x 25 x 12 mm Bracket, resize it and remove it."""
    def part(action, **fields):
        return dict(op="part_edit", document=doc, edit=dict(action=action, **fields))

    async def volume(expected):
        size = await call("inspect", document=doc, section="geometry")
        solid, = size["result"]["items"]
        assert solid["bodies"] == 1 and math.isclose(solid["volume_mm3"], expected), solid
        assert not (await call("inspect", document=doc, section="issues"))["result"]["items"]

    for action, field, removed in [
        ("fillet", "radius", lambda r: 12 * (1 - math.pi / 4) * r**2),
        ("chamfer", "distance", lambda d: 12 * d**2 / 2),
        ("shell", "thickness", lambda t: (40 - 2 * t) * (25 - 2 * t) * (12 - t)),
    ]:
        query = "faces" if action == "shell" else "edges"
        page = await call("geometry", document=doc, query=query)
        # Open the top or finish the upright edge at the origin.
        center = [20, 12.5, 12] if query == "faces" else [0, 0, 6]
        pick, = [r["selection"] for r in page["result"]["items"]
                 if math.dist(r["centroid_mm"], center) < 1e-6]
        create = part(action, name="Finish", **{query: [pick], field + "_mm": 1})
        result = await call("batch", revision=page["revision"], operations=[create])
        step = result["result"]["operations"][0]["object"]
        await volume(12000 - removed(1))
        steps = await call("inspect", document=doc, section="steps")
        feature = steps["result"]["items"][-1]
        assert feature["step"] == step and feature["kind"].lower() == action
        number, = [d for d in feature["dimensions"] if d.get("field") == field]
        assert number["value"] == 1 and number["field_unit"] == "mm"
        stale = await call("batch", revision=steps["revision"], operations=[create],
                           expect_error=True)
        assert stale["code"] == "stale" and stale["operation_index"] == 0
        await call("batch", revision=steps["revision"], operations=[
            part("number", step=step, field=field, unit=number["field_unit"], value=2)])
        await volume(12000 - removed(2))
        fresh = await call("inspect", document=doc, section="steps")
        await call("batch", revision=fresh["revision"], operations=[part("remove", step=step)])
        await volume(12000)
    print("part_commands passed. Resized a fillet, chamfer and shell and rejected stale picks.")


async def part_tree_workflow(call, doc):
    """Sort the steps of the Bracket, change its units and lay it flat, then put all of it back."""
    def part(action, alias=None, **fields):
        return op("part", doc, action, alias, **fields)

    async def steps():
        return await call("inspect", document=doc, section="steps")

    before = await steps()
    ids = [row["step"] for row in before["result"]["items"]]
    sketch, solid = ids[:2]
    dependents = await call("geometry", document=doc, query="dependents", step=sketch)
    assert {"step": solid, "direct": True}.items() <= dependents["result"]["items"][0].items()

    # Two guide sketches make a folder that can move without breaking a feature.
    first, second = [op("sketch", doc, "create", name, name=name, plane="xy") for name in ("Low", "High")]
    result = await apply_edits(
        call, before, first, second,
        part("group", "folder", steps=[{"ref": "Low"}], name="Guides"),
        part("join_folder", step={"ref": "High"}, folder={"ref": "folder"}),
        part("move_folder", folder={"ref": "folder"}, before=sketch))
    low, high, folder = [result["aliases"][name]["id"] for name in ("Low", "High", "folder")]
    moved = (await steps())["result"]["items"]
    assert [row["step"] for row in moved] == [low, high, *ids]
    assert all(row["folder"]["id"] == folder for row in moved[:2])
    await apply_edits(call, await steps(), part("leave_folder", step=high))
    left = (await steps())["result"]["items"]
    assert [bool(row.get("folder")) for row in left[:2]] == [True, False]
    await apply_edits(call, await steps(), part("remove", step=low), part("remove", step=high))
    assert [row["step"] for row in (await steps())["result"]["items"]] == ids

    for length, angle in [("in", "rad"), ("mm", "deg")]:
        result = await apply_edits(call, await steps(), part("set_units", length=length, angle=angle))
        assert result["operations"][0]["shown_units"] == {"length": length, "angle": angle}
        shown = await call("inspect", document=doc, section="parameters")
        assert shown["result"]["shown_units"] == {"length": length, "angle": angle}

    result = await apply_edits(call, await steps(), part("set_flat_pattern", body_step=solid, k_factor=0.4))
    assert result["operations"][0]["bend_count"] == 0
    body, = (await call("geometry", document=doc, query="bodies"))["result"]["items"]
    assert body["flat_pattern"] == {"k_factor": 0.4, "base": "largest"}

    # Nobody put a material into the project yet, so there is none to give.
    materials = await call("inspect", document=doc, section="materials")
    assert not any(row["in_project"] for row in materials["result"]["items"])
    refused = await call("batch", revision=materials["revision"], expect_error=True, operations=[
        part("set_material", body_steps=[solid], material=str(uuid.uuid4()))])
    assert refused["code"] == "design" and "does not have this material" in refused["error"]
    result = await apply_edits(
        call, materials, part("rename_body", body_step=solid, name="Plate"),
        part("mirror", "copy", name="Copy", source="body", step=solid, plane="yz"),
        part("remove_material", body_steps=[{"ref": "copy"}]))
    copy = result["aliases"]["copy"]["id"]
    bodies = {row["step"]: row for row in (await call("geometry", document=doc, query="bodies"))["result"]["items"]}
    assert bodies[solid]["name"] == "Plate" and "material" not in bodies[solid]
    assert bodies[copy]["material"] is None
    await apply_edits(call, await steps(), part("remove", step=copy))
    print("part_tree_workflow passed. Sorted steps into a folder, changed the units, saved a flat pattern and named a body.")


async def material_workflow(call, doc):
    """Make the Bracket of brushed brass, change the material and take it out of the project."""
    def part(action, alias=None, **fields):
        return op("part", doc, action, alias, **fields)

    async def read():
        page = await call("inspect", document=doc, section="materials")
        return page, {row["name"]: row for row in page["result"]["items"]}

    page, rows = await read()
    brass = rows["Brass"]
    assert not brass["in_project"] and brass["metalness"] == 1 and rows["Glass"]["draws_opaque"]
    steps = await call("inspect", document=doc, section="steps")
    solid = steps["result"]["items"][1]["step"]
    result = await apply_edits(
        call, page,
        part("add_material", "brushed", name="Brushed brass", color=brass["color"], metalness=1,
             roughness=0.4, density_kg_m3=brass["density_kg_m3"]),
        part("set_material", body_steps=[solid], material={"ref": "brushed"}))
    brushed = result["aliases"]["brushed"]["id"]
    page, rows = await read()
    assert rows["Brushed brass"].items() >= {
        "material": brushed, "in_project": True, "used_in_documents": 1, "roughness": 0.4}.items()

    result = await apply_edits(call, page, part("edit_material", material=brushed, roughness=0.25))
    assert result["operations"][0]["documents"] == [doc]
    body, = (await call("geometry", document=doc, query="bodies"))["result"]["items"]
    assert body["material"] == {"id": brushed, "name": "Brushed brass", "inherited": False}
    # The Rust tests compare its colors.
    await call("render", document=doc)
    page, _ = await read()
    result = await apply_edits(
        call, page, part("delete_material", material=brushed),
        part("use_material", "steel", material=rows["Steel"]["material"]))
    assert result["operations"][0]["documents"] == [doc]
    body, = (await call("geometry", document=doc, query="bodies"))["result"]["items"]
    assert body["material"] is None
    page, rows = await read()
    assert "Brushed brass" not in rows and rows["Steel"]["in_project"]
    await apply_edits(call, page, part("delete_material", material=result["aliases"]["steel"]["id"]))
    print("material_workflow passed. Gave a body a new material, changed it and took it out again.")


async def datum_workflow(call, doc):
    """Put guides on the 40 x 25 x 12 mm Bracket, move one and remove them."""
    def part(action, alias=None, **fields):
        return op("part", doc, action, alias, **fields)

    faces = await call("geometry", document=doc, query="faces")
    top, = [row["selection"] for row in faces["result"]["items"]
            if math.dist(row["centroid_mm"], [20, 12.5, 12]) < 1e-6]
    low = part("datum", "low", name="Low", kind="offset_plane", offset_mm=3,
               inputs=[{"kind": "plane", "plane": "xy"}])
    stale = await call("batch", revision=faces["revision"], expect_error=True, operations=[
        low, part("datum", name="High", kind="offset_plane", offset_mm=5,
                  inputs=[{"kind": "pick", "pick": top}])])
    assert stale["code"] == "stale" and stale["operation_index"] == 1
    result = await apply_edits(
        call, faces,
        part("datum", "high", name="High", kind="offset_plane", offset_mm=5,
             inputs=[{"kind": "pick", "pick": top}]),
        low,
        part("datum", "axis", name="Along", kind="line_axis", inputs=[{"kind": "axis", "axis": "y"}]),
        part("datum", "point", name="Crossing", kind="line_and_plane_point",
             inputs=[{"kind": "axis", "axis": "z"}, {"kind": "datum", "step": {"ref": "low"}}]))
    ids = {name: result["aliases"][name]["id"] for name in ("high", "low", "axis", "point")}

    async def read():
        page = await call("geometry", document=doc, query="datums")
        return page, {row["step"]: row for row in page["result"]["items"]}

    page, rows = await read()
    assert rows[ids["high"]]["origin_mm"][2] == 17 and rows[ids["high"]]["normal"] == [0, 0, 1]
    assert rows[ids["axis"]]["direction"] == [0, 1, 0]
    assert rows[ids["point"]]["point_mm"] == [0, 0, 3]
    # The offset stays 3 mm, now from the lowered plane's new base.
    await apply_edits(call, page, part("edit_datum", step=ids["low"], kind="offset_plane",
                                       inputs=[{"kind": "datum", "step": ids["high"]}]))
    page, rows = await read()
    assert rows[ids["point"]]["point_mm"] == [0, 0, 20]
    await apply_edits(call, page, *[part("remove", step=ids[name]) for name in ("point", "axis", "low", "high")])
    assert not (await read())[1]
    print("datum_workflow passed. Placed planes, an axis and a point, moved them and refused a stale pick.")


async def step_commands(call, doc):
    """Add each step to the same 40 x 25 x 12 mm Bracket, check its volume and remove it."""
    top, side = [20, 12.5, 12], [40, 12.5, 6]

    def tan(degrees):
        return math.tan(math.radians(degrees))

    async def add(action, fields):
        page = await call("geometry", document=doc, query="faces")
        edges = await call("geometry", document=doc, query="edges", snapshot=page["snapshot"])

        def near(rows):
            def pick(center):
                found, = [r["selection"] for r in rows["result"]["items"]
                          if math.dist(r["centroid_mm"], center) < 1e-6]
                return found
            return pick

        edit = dict(action=action, name="Step", **fields(near(page), near(edges)))
        result = await call("batch", revision=page["revision"], operations=[
            dict(op="part_edit", document=doc, edit=edit)])
        return result["result"]["operations"][0]["object"]

    async def check(action, expected):
        size = await call("inspect", document=doc, section="geometry")
        volume = sum(r["volume_mm3"] for r in size["result"]["items"])
        assert math.isclose(volume, expected, rel_tol=1e-6), (action, volume, expected)
        assert not (await call("inspect", document=doc, section="issues"))["result"]["items"]
        return size["revision"]

    async def edit_step(revision, *edits):
        await call("batch", revision=revision, operations=[
            dict(op="part_edit", document=doc, edit=edit) for edit in edits])

    # The inputs of a step, the volume it leaves, and a number of it with the volume that leaves.
    cases = [
        ("offset_face", lambda face, edge: dict(faces=[face(top)], offset_mm=3), 15000,
         ("offset", "mm", -2, 10000)),
        ("move_face", lambda face, edge: dict(faces=[face(side)], movement=dict(
            kind="along", distance_mm=5, direction=dict(kind="origin", axis="x"))), 13500,
         ("travel", "mm", -4, 10800)),
        ("draft", lambda face, edge: dict(
            faces=[face(side)], neutral=dict(kind="origin", plane="xy"), angle_deg=5),
         12000 - 1800 * tan(5), ("draft_angle", "deg", 10, 12000 - 1800 * tan(10))),
        ("thicken", lambda face, edge: dict(faces=[face(top)], mode="new_body", thickness_mm=2),
         14000, ("thickness", "mm", 1, 13000)),
    ]
    for action, fields, expected, (field, unit, value, changed) in cases:
        step = await add(action, fields)
        revision = await check(action, expected)
        await edit_step(revision, dict(
            action="number", step=step, field=field, unit=unit, value=value))
        revision = await check(action, changed)
        await edit_step(revision, dict(action="remove", step=step))

    async def rebuild(*edits):
        page = await call("inspect", document=doc, section="steps")
        result = await call("batch", revision=page["revision"], operations=[
            dict(op=op, document=doc, edit=edit, **({"as": alias} if alias else {}))
            for op, alias, edit in edits])
        # Creating a sketch reports just the sketch.
        return [row.get("object", row.get("sketch")) for row in result["result"]["operations"]]

    def sketch(action, alias=None, **fields):
        return "sketch_edit", alias, dict(action=action, **fields)

    def part(action, alias=None, **fields):
        return "part_edit", alias, dict(action=action, name="Step", **fields)

    async def total():
        size = await call("inspect", document=doc, section="geometry")
        assert not (await call("inspect", document=doc, section="issues"))["result"]["items"]
        return sum(r["volume_mm3"] for r in size["result"]["items"])

    async def drop(*steps):
        await rebuild(*[("part_edit", None, dict(action="remove", step=step)) for step in steps])
        assert math.isclose(await total(), 12000, rel_tol=1e-9)

    def about(volume, expected, tolerance):
        assert abs(volume - expected) <= tolerance * expected, (volume, expected)

    around_z = dict(kind="origin", axis="z")
    bore = await add("hole", lambda face, edge: dict(
        place=dict(kind="face", face=face(top), at_mm=[10, 10, 12], from_edges=[
            dict(edge=edge([0, 12.5, 12]), distance_mm=8)]),
        shape=dict(kind="round", diameter_mm=6), end=dict(kind="through")))
    await check("hole", 12000 - math.pi * 9 * 12)
    turns = await add("thread", lambda face, edge: dict(faces=[face([8, 10, 6])]))
    assert await total() != 12000 - math.pi * 9 * 12
    await rebuild(("part_edit", None, dict(action="remove", step=turns)))
    closed = await add("delete_face", lambda face, edge: dict(faces=[face([8, 10, 6])]))
    await check("delete_face", 12000)
    await drop(closed, bore)

    # A wire of 1 mm wound twice around 20 mm, and a gear with 20 teeth of module 1.
    spring, = await rebuild(part("coil", mode="new_body", axis=around_z, revolutions=2,
                                 section=dict(kind="circle", diameter_mm=1, coil_diameter_mm=20),
                                 rise=dict(kind="pitch", pitch_mm=3)))
    about(await total() - 12000, 2 * math.hypot(20 * math.pi, 3) * math.pi / 4, 0.02)
    await drop(spring)
    wheel, = await rebuild(part("gear", new_body=True, center=dict(kind="origin"),
                                form=dict(kind="outside"), teeth=20, module_mm=1, width_mm=5))
    about(await total() - 12000, math.pi * 100 * 5, 0.1)
    await drop(wheel)

    # A plate on the origin, cut in half.
    made = await rebuild(
        sketch("create", "outline", name="Outline", plane="xy"),
        sketch("rectangle", sketch=dict(ref="outline"), anchor="center", xy_mm=[0, -40],
               width_mm=20, height_mm=10),
        part("extrude", "plate", sketch=dict(ref="outline"), mode="new_body", depth_mm=4),
        part("split", body_steps=[dict(ref="plate")], by=dict(kind="origin", plane="yz")))
    size = await call("inspect", document=doc, section="geometry")
    assert sum(r["bodies"] for r in size["result"]["items"]) == 3
    await drop(made[3], made[2], made[0])

    def line(plane, start, end):
        return [sketch("create", "stroke", name="Stroke", plane=plane),
                sketch("point", "start", sketch=dict(ref="stroke"), xy_mm=start),
                sketch("point", "end", sketch=dict(ref="stroke"), xy_mm=end),
                sketch("line", "line", sketch=dict(ref="stroke"), start=dict(ref="start"),
                       end=dict(ref="end"))]

    chain = dict(sketch=dict(ref="stroke"), curve=dict(ref="line"))
    made = await rebuild(*line("xy", [0, -60], [30, -60]), part(
        "contour_flange", mode="new_body", width_mm=20, thickness_mm=2, bend_radius_mm=2, **chain))
    about(await total() - 12000, 1200, 1e-6)
    await drop(made[4], made[0])

    # A wall 20 mm high on the back edge of the top, and a rib across their corner.
    made = await rebuild(
        sketch("create", "wall", name="Wall", plane="yz"),
        sketch("rectangle", sketch=dict(ref="wall"), anchor="corner", xy_mm=[23, 0],
               width_mm=2, height_mm=32),
        part("extrude", sketch=dict(ref="wall"), mode="add", depth_mm=40),
        *line("yz", [8, 14], [21, 27]), part("rib", thickness_mm=3, side="one", **chain))
    walled = 12000 + 40 * 2 * 20
    assert walled < await total() < walled + 3 * 13 * 13
    await drop(made[7], made[3], made[2], made[0])

    hollow = await add("shell", lambda face, edge: dict(faces=[face(top)], thickness_mm=2))
    cup = await total()
    cover = await add("lid", lambda face, edge: dict(rim=face(top)))
    assert await total() > cup + 40 * 25 * 1
    await drop(cover, hollow)

    walls = await add("shell", lambda face, edge: dict(faces=[face(top)], thickness_mm=0.5))
    bent = await add("convert_to_sheet", lambda face, edge: dict(face=face(side)))
    await total()
    await drop(bent, walls)

    # A sheet 2 mm thick with a wall bent up at its front edge.
    made = await rebuild(
        sketch("create", "sheet", name="Sheet", plane="xy"),
        sketch("rectangle", sketch=dict(ref="sheet"), anchor="corner", xy_mm=[0, -60],
               width_mm=40, height_mm=25),
        part("extrude", sketch=dict(ref="sheet"), mode="new_body", depth_mm=2))
    wall = await add("flange", lambda face, edge: dict(
        edges=[edge([20, -60, 2])], length_mm=20, angle_deg=90, bend_radius_mm=2))
    about(await total() - 14000, 40 * (math.pi / 2 * 3 + 16) * 2, 1e-6)
    await drop(wall, made[2], made[0])
    print("step_commands passed. Added, checked, changed and removed each step.")


async def sketch_workflow(call, doc):
    """Continue desktop_workflow on the 40 x 25 x 12 mm Bracket."""
    async def read(section, **kwargs):
        if section == "sketch":
            return await call("sketch", document=doc, **kwargs)
        return await call("inspect", document=doc, section=section, **kwargs)

    async def volume(expected):
        size = await read("geometry")
        actual = size["result"]["items"][0]["volume_mm3"]
        assert math.isclose(actual, expected, rel_tol=1e-8), (actual, expected)
        assert not (await read("issues"))["result"]["items"]

    def sketch(action, **fields):
        return dict(op="sketch_edit", document=doc, edit=dict(action=action, **fields))

    def part(action, **fields):
        return dict(op="part_edit", document=doc, edit=dict(action=action, **fields))

    async def apply(*operations, preview=False):
        revision = (await read("steps"))["revision"]
        return await call("batch", revision=revision, operations=list(operations), preview=preview)

    steps = (await read("steps"))["result"]["items"]
    profile, extrude = [s["step"] for s in steps]
    before = (await read("sketch", sketch=profile))["result"]
    assert before["solver"]["state"] == "fully_constrained"
    width, = [c for c in before["items"] if c.get("expression") == "width"]
    assert not width["automatic"]
    refused = await call("batch", revision=(await read("steps"))["revision"], expect_error=True,
                         operations=[sketch("keep", sketch=profile, constraint=width["id"])])
    assert refused["operation_index"] == 0 and refused["code"] == "invalid"
    args = dict(sketch=profile, constraint=width["id"], unit="mm")
    await apply(sketch("dimension", **args, value=45, replace_expression=True), preview=True)
    await volume(12000)
    await apply(sketch("expression", **args, expression="width + 2 mm"))
    await volume(12600)
    after = (await read("sketch", sketch=profile))["result"]
    assert {i["id"] for i in after["items"]} == {i["id"] for i in before["items"]}
    updated, = [i for i in after["items"] if i["id"] == width["id"]]
    assert updated["expression"] == "width + 2 mm" and updated["value"] == 42
    assert after["solver"]["dof"] == 0
    await apply(part("add_parameter", name="clearance", expression="2 mm"))
    table = (await read("parameters"))["result"]["items"]
    clearance, = [p["parameter"] for p in table if p["name"] == "clearance"]
    await apply(part("edit_parameter", parameter=clearance, expression="3 mm"),
                part("rename_parameter", parameter=clearance, name="allowance"),
                part("expression", step=extrude, field="depth", unit="mm",
                     expression="height + allowance"))
    await volume(15750)
    await apply(part("remove_parameter", parameter=clearance),
                part("number", step=extrude, field="depth", unit="mm",
                     value=12, replace_expression=True))
    await volume(12600)
    await apply(part("number", step=extrude, field="taper", unit="deg", value=2), preview=True)
    await volume(12600)
    await apply(part("through_hole", name="Clearance", plane="xy",
                     centers_mm=[[10, 10]], diameter_mm=4))
    await volume(12600 - math.pi * 48)
    hole, = [s["step"] for s in (await read("steps"))["result"]["items"]
             if s["name"] == "Clearance"]
    await apply(part("number", step=hole, field="diameter", unit="mm", value=6))
    await volume(12600 - math.pi * 108)
    await apply(part("number", step=hole, field="diameter", unit="mm", value=4))
    await volume(12600 - math.pi * 48)
    await apply(part("rename", step=hole, name="Mount"),
                part("suppress", step=hole, suppressed=True))
    await volume(12600)
    await apply(part("suppress", step=hole, suppressed=False))
    await volume(12600 - math.pi * 48)
    await apply(part("remove", step=hole))
    await volume(12600)

    def named(name, operation):
        return {**operation, "as": name}

    ref = {"ref": "boss"}
    await apply(named("boss", sketch("create", name="Boss profile", plane="xy")),
                named("center", sketch("point", sketch=ref, xy_mm=[55, 10], fixed=True)),
                named("rim", sketch("circle", sketch=ref, center={"ref": "center"}, radius_mm=5)),
                part("extrude", sketch=ref, name="Boss", mode="new_body", depth_mm=4))
    await volume(12600 + 100 * math.pi)
    boss, = [s["step"] for s in (await read("steps"))["result"]["items"]
             if s["name"] == "Boss profile"]
    result = (await read("sketch", sketch=boss))["result"]
    assert result["solver"]["state"] == "under_constrained"
    quality = result["diagnostics"]
    assert result["solver"]["dof"] == 1 and quality["dof_without_fixes"] == 3
    assert quality["free_points"]["count"] == 0 and quality["free_entities"]["count"] == 1
    assert quality["hints"]
    assert any(r["kind"] == "dependent_step" for r in result["items"])
    assert all(not r["conflicting"] for r in result["items"] if "conflicting" in r)
    print("sketch_workflow passed. Preserved IDs, linked dimensions, cut a hole and built a boss.")


async def profile_workflow(call, doc):
    """Build a ring from a dimensioned profile, then organize the Part tree."""
    async def steps():
        return await call("inspect", document=doc, section="steps")

    def part(action, **fields):
        return dict(op="part_edit", document=doc, edit=dict(action=action, **fields))

    def sketch(action, alias=None, **fields):
        if action != "create":
            fields["sketch"] = {"ref": "section"}
        op = dict(op="sketch_edit", document=doc, edit=dict(action=action, **fields))
        if alias:
            op["as"] = alias
        return op

    initial = await call("inspect", document=doc, section="geometry")
    before = await steps()
    common = dict(revision=before["revision"], request_id=str(uuid.uuid4()))
    chunks = [
        [sketch("create", "section", name="Ring section", plane="xz"),
         sketch("plane", plane="xy"), sketch("offset", offset_mm=2),
         sketch("point", "center", xy_mm=[75, 0], fixed=True),
         sketch("circle", "rim", center={"ref": "center"}, radius_mm=3)],
        [sketch("constrain", "size", relation=dict(kind="radius", entity={"ref": "rim"},
                                                    radius_mm=3)),
         sketch("place_dimension", constraint={"ref": "size"}, along_mm=2, across_mm=4),
         part("revolve", name="Ring", mode="new_body", axis="y",
              sketch={"ref": "section"}, angle_deg=360)]]
    trial = await call("batch", revision=before["revision"],
                       operations=chunks[0] + chunks[1], preview=True)
    assert trial["result"]["preview"]
    for index, chunk in enumerate(chunks):
        staged = await call("stage_chunk", index=index, operations=chunk, **common)
    assert (await steps())["result"] == before["result"]
    job = staged["result"]["job"]
    await call("finalize_batch", job=job, chunks=len(chunks), **common)
    async with asyncio.timeout(20):
        while (await call("job_status", job=job))["result"]["state"] == "running":
            await asyncio.sleep(.05)
    result = (await call("job_result", job=job))["result"]
    profile = result["aliases"]["section"]["id"]
    section = (await call("sketch", document=doc, sketch=profile))["result"]
    assert section["plane"]["plane"] == "xy" and section["offset_mm"] == 2
    dim, = [r for r in section["items"] if r["kind"] == "constraint"]
    assert dim["label"] == {"along_mm": 2, "across_mm": 4}
    assert dim["relation"] == "radius" and dim["id"] == result["aliases"]["size"]["id"]
    updated = await steps()
    items = updated["result"]["items"]
    assert items[-2]["step"] == profile and items[-1]["kind"] == "Revolve"
    ring = items[-1]["step"]
    geometry = await call("inspect", document=doc, section="geometry")
    expected = initial["result"]["items"][0]["volume_mm3"] + 2 * math.pi**2 * 75 * 3**2
    assert math.isclose(geometry["result"]["items"][0]["volume_mm3"], expected)
    group = part("group", steps=[profile, ring], name="Ring")
    created = await call("batch", revision=updated["revision"], operations=[{**group, "as": "set"}])
    folder = created["result"]["aliases"]["set"]["id"]
    grouped = await steps()
    for item in grouped["result"]["items"][-2:]:
        assert item["folder"] == {"id": folder, "name": "Ring"}
    angle, = [d for d in items[-1]["dimensions"] if d.get("field") == "angle"]
    await call("batch", revision=grouped["revision"], operations=[
        part("rename_folder", folder=folder, name="Turned")])
    renamed = await steps()
    assert renamed["result"]["items"][-1]["folder"]["name"] == "Turned"
    await call("batch", revision=renamed["revision"], operations=[
        part("ungroup", folder=folder),
        part("reorder", step=profile, before=items[-3]["step"]),
        part("number", step=ring, field=angle["field"], value=180, unit=angle["field_unit"])])
    final = (await steps())["result"]["items"]
    assert final[-3]["step"] == profile and final[-1]["folder"] is None
    assert any(d["unit"] == "deg" and d["value"] == 180 for d in final[-1]["dimensions"])
    print("profile_workflow passed. Staged a dimensioned ring, organized steps and edited its angle.")


async def curve_workflow(call, doc):
    """Edit a layout sketch and try each relation on the same unconstrained geometry."""
    def edit(action, alias=None, **fields):
        op = dict(op="sketch_edit", document=doc, edit=dict(action=action, **fields))
        if alias:
            op["as"] = alias
        return op

    def ref(name):
        return {"ref": name}

    points = {"a": [0, 0], "b": [5, 0], "c": [10, -5], "d": [10, 5],
              "e": [30, 0], "f": [35, 0], "g": [30, 5], "h": [50, 0],
              "i": [0, 15], "j": [12, 15], "k": [45, 12], "m": [65, 12]}
    root = ref("layout")
    setup = [edit("create", "layout", name="Layout", plane="xy")]
    setup.extend(edit("point", name, sketch=root, xy_mm=xy) for name, xy in points.items())
    for line, start, end in [("run", "a", "b"), ("stop", "c", "d"), ("guide", "i", "j")]:
        setup.append(edit("line", line, sketch=root, start=ref(start), end=ref(end)))
    setup.extend([
        edit("arc", sketch=root, center=ref("e"), start=ref("f"), end=ref("g")),
        edit("ellipse", sketch=root, center=ref("h"), major=ref("f"), minor_mm=3),
        edit("circle", "left", sketch=root, center=ref("k"), radius_mm=4),
        edit("circle", "right", sketch=root, center=ref("m"), radius_mm=2),
        edit("construction", sketch=root, entity=ref("guide"), construction=True),
        edit("extend", sketch=root, entity=ref("run"), endpoint=ref("b")),
        edit("trim", sketch=root, entity=ref("stop"), at_mm=[10, 4]),
    ])
    page = await call("inspect", document=doc, section="steps")
    result = await call("batch", revision=page["revision"], operations=setup)
    ids = {key: obj["id"] for key, obj in result["result"]["aliases"].items()}

    async def read():
        return await call("sketch", document=doc, sketch=ids["layout"])

    page = await read()
    rows = {r["id"]: r for r in page["result"]["items"]}
    assert rows[ids["guide"]]["construction"]
    assert rows[ids["b"]]["xy_mm"] == [10, 0]
    assert rows[ids["stop"]]["curve"]["end"] == ids["b"]
    assert {"arc", "ellipse"} <= {r["curve"]["kind"] for r in rows.values() if "curve" in r}
    pair = dict(a=ids["run"], b=ids["guide"])
    circles = dict(a=ids["left"], b=ids["right"])
    for kind, args in [
        ("horizontal", dict(line=ids["run"])), ("vertical", dict(line=ids["stop"])),
        ("horizontal_points", dict(a=ids["k"], b=ids["m"])),
        ("vertical_points", dict(a=ids["a"], b=ids["i"])),
        ("parallel", pair), ("collinear", pair), ("equal_length", pair),
        ("perpendicular", dict(a=ids["run"], b=ids["stop"])),
        ("angle", dict(a=ids["run"], b=ids["stop"], angle_deg=90, reversed=False)),
        ("equal_radius", circles), ("concentric", circles), ("tangent", circles),
        ("symmetric", dict(a=ids["a"], b=ids["e"], axis=ids["stop"])),
        ("midpoint_between", dict(point=ids["h"], a=ids["k"], b=ids["m"])),
        ("equal_distance", dict(a=[ids["a"], ids["b"]], b=[ids["i"], ids["j"]])),
        ("fix", dict(geometry=ids["guide"])),
        ("coincident", dict(a=ids["a"], b=ids["i"])),
        ("midpoint", dict(point=ids["i"], line=ids["run"])),
        ("point_on_entity", dict(point=ids["i"], entity=ids["run"])),
        ("point_line_distance", dict(point=ids["i"], line=ids["run"], distance_mm=15)),
    ]:
        relation = edit("constrain", sketch=ids["layout"], relation=dict(kind=kind, **args))
        trial = await call("batch", revision=page["revision"], operations=[relation], preview=True)
        assert trial["result"]["operations"][0]["solver"]["status"] == "converged", kind
    assert (await read())["result"] == page["result"]
    distance = dict(kind="distance", a=ids["i"], b=ids["j"], axis="aligned", distance_mm=12)
    relation = edit("constrain", sketch=ids["layout"], relation=distance)
    added = await call("batch", revision=page["revision"], operations=[relation])
    constraint = added["result"]["operations"][0]["object"]
    updated = await read()
    assert any(r["id"] == constraint and r["value"] == 12 for r in updated["result"]["items"])
    remove = edit("remove_constraint", sketch=ids["layout"], constraint=constraint)
    await call("batch", revision=updated["revision"], operations=[remove])
    assert all(r["id"] != constraint for r in (await read())["result"]["items"])
    print("curve_workflow passed. Checked trim, extend, construction and sketch relations.")


async def rectangle_workflow(call):
    """Resize both profiles of a tray through one parameter and remeasure every wall."""
    docs = await call("documents")
    created = await call("create_document", revision=docs["revision"], kind="part", name="Tray")
    doc = created["result"]["document"]

    def part(action, **fields):
        return dict(op="part_edit", document=doc, edit=dict(action=action, **fields))

    def profile(name, offset, width, depth, mode):
        ref = {"ref": name}
        return [
            {"op": "sketch_edit", "document": doc, "as": name,
             "edit": dict(action="create", plane="xy", name=name, offset_mm=offset)},
            dict(op="sketch_edit", document=doc,
                 edit=dict(action="rectangle", sketch=ref, anchor="center", xy_mm=[0, 0],
                           width_mm=width, height_mm=depth)),
            part("extrude", sketch=ref, name=mode, mode=mode, depth_mm=20),
        ]

    start = await call("inspect", document=doc, section="steps")
    built = await call("batch", revision=start["revision"], operations=[
        part("add_parameter", name="width", expression="80 mm"),
        part("add_parameter", name="depth", expression="50 mm"),
        part("add_parameter", name="wall", expression="2 mm"),
        *profile("Outside", 0, "width", "depth", "new_body"),
        *profile("Pocket", 2, "width - 2 * wall", "depth - 2 * wall", "subtract"),
    ])
    profiles = [op for op in built["result"]["operations"] if "corners" in op]

    async def check(width):
        for name, outline, inset in zip(["Outside", "Pocket"], profiles, [0, 2], strict=True):
            step = built["result"]["aliases"][name]["id"]
            sketch = (await call("sketch", document=doc, sketch=step))["result"]
            assert sketch["solver"]["state"] == "fully_constrained"
            quality = sketch["diagnostics"]
            assert quality["anchors"]["count"] == quality["fix_constraints"]["count"] == 0
            assert quality["dof_without_fixes"] == 0 and quality["formula_dimensions"] == 2
            rows = {r["id"]: r for r in sketch["items"]}
            size = rows[outline["width_constraint"]]
            assert size["expression"] == ("width - 2 * wall" if inset else "width")
            assert not size["driven"] and math.isclose(size["value"], width - 2 * inset)
            x, y = width / 2 - inset, 25 - inset
            corners = [(-x, -y), (x, -y), (x, y), (-x, y)]
            for point, xy in zip(outline["corners"], corners, strict=True):
                assert not rows[point]["fixed"] and math.dist(rows[point]["xy_mm"], xy) < 1e-6
        shape = await call("inspect", document=doc, section="geometry")
        solid, = shape["result"]["items"]
        expected = width * 50 * 20 - (width - 4) * 46 * 18
        assert solid["bodies"] == 1 and math.isclose(solid["volume_mm3"], expected, rel_tol=1e-7)
        faces = await call("geometry", document=doc, query="faces")
        for axis in range(3):
            planes = sorted((f for f in faces["result"]["items"]
                             if abs(f["geometry"]["normal"][axis]) > .99),
                            key=lambda f: f["centroid_mm"][axis])
            # X and Y each have two walls. In Z the third face is the open rim.
            assert len(planes) == (3 if axis == 2 else 4)
            for i in range(0, len(planes) - 1, 2):
                measured = await call("geometry", document=doc, query="measure",
                                      snapshot=faces["snapshot"], first=planes[i]["selection"],
                                      second=planes[i + 1]["selection"])
                assert any(math.isclose(q.get("distance_mm", 0), 2, abs_tol=1e-6)
                           for q in measured["result"]["quantities"])

    await check(80)
    params = await call("inspect", document=doc, section="parameters")
    width, = [p for p in params["result"]["items"] if p["name"] == "width"]
    await call("change_parameter", document=doc, revision=params["revision"],
               parameter=width["parameter"], unit="mm", value=100)
    await check(100)
    print("rectangle_workflow passed. Widened a tray from 80 to 100 mm and kept its 2 mm walls.")


def op(group, doc, action, alias=None, **fields):
    item = {"op": group + "_edit", "document": doc, "edit": dict(action=action, **fields)}
    if alias:
        item["as"] = alias
    return item


async def apply_edits(call, read, *operations):
    reply = await call("batch", revision=read["revision"], operations=list(operations))
    result = reply["result"]
    assert not result["preview"] and not result["diagnostics"], result["diagnostics"]
    for edit, changed in zip(operations, result["operations"], strict=True):
        if "as" in edit:
            key = "object" if edit["op"] in ("sketch_edit", "part_edit") else "id"
            if edit["op"] == "sketch_edit" and edit["edit"]["action"] == "create":
                key = "sketch"
            # All documents of a branch share a material.
            shared = edit["edit"]["action"] in ("add_material", "use_material")
            place = {} if shared else {"document": edit["document"]}
            assert result["aliases"][edit["as"]] == {**place, "id": changed[key]}
    return result


async def round_profile_workflow(call):
    """Make a tapered bushing, then resize its bore through the original sketch."""
    docs = await call("documents", detail="revision")
    created = await call("create_document", revision=docs["revision"], kind="part",
                         name="Tapered bushing")
    doc = created["result"]["document"]

    def part(action, alias=None, **fields):
        return op("part", doc, action, alias, **fields)

    def profile(name, height, radius, x=0):
        return [
            op("sketch", doc, "create", name, name=name, plane="xy", offset_mm=height),
            op("sketch", doc, "round_profile", name + "_center", sketch={"ref": name},
               x_mm=x, y_mm=0, radius_mm=radius),
        ]

    start = await call("inspect", document=doc, section="steps")
    stock = await apply_edits(
        call, start,
        part("add_parameter", "bore", name="bore", expression="8 mm"),
        *profile("Wide", 0, 16), *profile("Narrow", 24, 10),
        part("loft", "blank", name="Taper", mode="new_body",
             sections=[{"ref": "Wide"}, {"ref": "Narrow"}]),
        *profile("Drill", -1, "bore / 2", x="-bore / 2"),
        op("sketch", doc, "point", "mark", sketch={"ref": "Drill"}, xy_mm=[2, 1], fixed=True),
    )
    ids = {key: obj["id"] for key, obj in stock["aliases"].items()}
    drill, = [r for r in stock["operations"] if r.get("center") == ids["Drill_center"]]

    def edit(action, **fields):
        return op("sketch", doc, action, sketch=ids["Drill"], **fields)

    async def sketch():
        return await call("sketch", document=doc, sketch=ids["Drill"])

    before = await sketch()
    initial = {r["id"]: r for r in before["result"]["items"]}
    assert initial[drill["center"]]["xy_mm"] == [-4, 0]
    assert initial[drill["x_constraint"]]["expression"]
    assert initial[drill["y_constraint"]]["automatic"] and initial[ids["mark"]]["fixed"]
    release = edit("release_fix", geometry=ids["mark"])
    center = dict(constraint=drill["x_constraint"], offset_mm=0)
    # Refusing to replace an expression must also undo the preceding release.
    refused = await call("batch", revision=before["revision"], expect_error=True,
                         operations=[release, edit("set_coordinate", **center)])
    assert refused["code"] == "design" and refused["operation_index"] == 1
    assert (await sketch())["result"] == before["result"]

    # Check the free point before constraints can move it to the rim.
    positioned = await apply_edits(
        call, before,
        edit("set_coordinate", **center, replace_expression=True),
        edit("keep", constraint=drill["y_constraint"]),
        release, edit("move_point", point=ids["mark"], xy_mm=[4, 0]),
    )
    assert [r["object"] for r in positioned["operations"]] == [
        drill["x_constraint"], drill["y_constraint"], ids["mark"], ids["mark"]]
    moved = await sketch()
    mark, = [r for r in moved["result"]["items"] if r["id"] == ids["mark"]]
    assert not mark["fixed"] and math.dist(mark["xy_mm"], [4, 0]) < 1e-6

    # Keep the mark on the right rim as the bore changes.
    cut = await apply_edits(
        call, moved,
        edit("constrain", relation=dict(kind="horizontal_points", a=drill["center"], b=ids["mark"])),
        edit("constrain", relation=dict(kind="point_on_entity", point=ids["mark"],
                                        entity=drill["circle"])),
        part("extrude", "cutter", name="Drill tool", sketch=ids["Drill"], mode="new_body", depth_mm=26),
        part("combine", "cut", name="Through bore", target_step=ids["blank"],
             tool_steps=[{"ref": "cutter"}], mode="subtract", keep_tools=False),
        part("move", "move", name="Center on XY", body_step=ids["blank"], translation_mm=[0, 0, -12]),
        part("scale", "scale", name="Enlarge", body_steps=[ids["blank"]], center="origin", factor=1.25),
    )
    ids.update({key: obj["id"] for key, obj in cut["aliases"].items()})

    def volume(diameter):
        # A 24 mm frustum of radii 16 and 10, minus the bore, then scaled in all axes.
        return math.pi * 24 * ((16**2 + 16 * 10 + 10**2) / 3 - (diameter / 2)**2) * 1.25**3

    async def verify(diameter):
        profile = (await sketch())["result"]
        assert profile["resolved"] and profile["solver"]["state"] == "fully_constrained"
        assert profile["diagnostics"]["dof_without_fixes"] == 0
        rows = {r["id"]: r for r in profile["items"]}
        assert rows.keys() >= initial.keys()
        alignment = rows[drill["x_constraint"]]
        assert alignment["relation"] == "vertical_points" and "expression" not in alignment
        assert not rows[drill["y_constraint"]]["automatic"]
        assert math.dist(rows[drill["center"]]["xy_mm"], [0, 0]) < 1e-6
        assert not rows[ids["mark"]]["fixed"]
        assert math.dist(rows[ids["mark"]]["xy_mm"], [diameter / 2, 0]) < 1e-6
        circle = rows[drill["circle"]]["curve"]
        assert circle["center"] == drill["center"] and math.isclose(circle["radius_mm"], diameter / 2)
        size = rows[drill["radius_constraint"]]
        assert size["diameter"] and not size["driven"] and "bore" in size["expression"]
        assert math.isclose(size["value"], diameter)
        steps = (await call("inspect", document=doc, section="steps"))["result"]["items"]
        assert [(s["step"], s["kind"]) for s in steps] == [
            (ids["Wide"], "Sketch"), (ids["Narrow"], "Sketch"), (ids["blank"], "Loft"),
            (ids["Drill"], "Sketch"), (ids["cutter"], "Extrude"), (ids["cut"], "Combine"),
            (ids["move"], "Move"), (ids["scale"], "Scale")]
        assert not (await call("inspect", document=doc, section="issues"))["result"]["items"]
        solid, = (await call("inspect", document=doc, section="geometry"))["result"]["items"]
        assert solid["bodies"] == 1 and math.isclose(solid["volume_mm3"], volume(diameter), rel_tol=1e-6)
        body, = (await call("geometry", document=doc, query="bodies"))["result"]["items"]
        assert body["step"] == ids["blank"] and not body["split_piece"]
        faces = (await call("geometry", document=doc, query="faces"))["result"]["items"]
        wall, = [f for f in faces if f["geometry"]["type"] == "cylinder"]
        assert math.isclose(wall["geometry"]["radius_mm"], diameter / 2 * 1.25)
        assert math.dist(wall["centroid_mm"], [0, 0, 0]) < 1e-6
        image = await call("render_sketch", document=doc, sketch=ids["Drill"],
                           width_px=480, height_px=320)
        result = image["result"]
        assert result["sketch"] == ids["Drill"] and result["document"] == doc
        assert (result["width_px"], result["height_px"]) == (480, 320)
        assert math.dist(result["center_mm"], [0, 0]) < 1e-6 and result["mm_per_px"] > 0
        return image

    original = await verify(8)
    stale = await call("batch", revision=original["revision"], expect_error=True, operations=[
        part("move", name="Consumed tool", body_step=ids["cutter"], translation_mm=[1, 0, 0])])
    assert stale["code"] == "stale" and stale["operation_index"] == 0
    report = await call("check_design", document=doc, parameter=ids["bore"])
    result = report["result"]
    assert result["parameter"] == ids["bore"] and result["value_mm"] == 8
    sketches = result["sketches"]
    assert sketches["total"] == 3 and not sketches["omitted"]
    assert sketches["counts"] == {"fully_constrained": 3}
    assert [s["step"] for s in sketches["items"]] == [ids["Wide"], ids["Narrow"], ids["Drill"]]
    assert all(s["dof"] == s["dof_without_fixes"] == 0 for s in sketches["items"])
    for trial, percent in zip(result["trials"], [-10, 10], strict=True):
        value = 8 * (1 + percent / 100)
        assert trial["percent"] == percent and math.isclose(trial["value_mm"], value)
        assert trial["status"] == "ok" and not trial["diagnostics"], trial
        assert trial["affected_documents"] == [doc] and not trial["introduced"]
        assert math.isclose(trial["geometry"]["volume_mm3"], volume(value), rel_tol=1e-6)
    fresh = await call("check_design", document=doc)
    assert fresh["revision"] == report["revision"] == original["revision"]
    assert fresh["result"]["trials"] == [] and fresh["result"]["geometry"] == result["geometry"]
    assert math.isclose(fresh["result"]["geometry"]["volume_mm3"], volume(8), rel_tol=1e-6)
    await call("change_parameter", document=doc, revision=fresh["revision"],
               parameter=ids["bore"], unit="mm", value=10)
    resized = await verify(10)
    assert math.isclose(resized["result"]["mm_per_px"] / original["result"]["mm_per_px"], 10 / 8)
    print("round_profile_workflow passed. Resized a through bore and checked the loft and both trials.")
    return dict(document=doc, sketch=ids["Drill"])


async def new_profile_part(call, name):
    docs = await call("documents", detail="revision")
    created = await call("create_document", revision=docs["revision"], kind="part", name=name)
    doc = created["result"]["document"]
    return doc, await call("inspect", document=doc, section="steps")


async def constrained_sketch(call, doc, sketch):
    page = (await call("sketch", document=doc, sketch=sketch, detail="compact"))["result"]
    assert page["resolved"] and page["next_offset"] is None
    solver, quality = page["solver"], page["diagnostics"]
    assert solver["status"] == "converged" and solver["state"] == "fully_constrained", solver
    assert solver["dof"] == quality["dof_without_fixes"] == 0
    assert quality["anchors"]["count"] == quality["fix_constraints"]["count"] == 0
    return {row["id"]: row for row in page["items"]}


async def refused_profile(call, doc, before, reason, *operations):
    """The last operation must explain the failure and leave the earlier edits unapplied."""
    failed = await call("batch", revision=before["revision"], operations=list(operations),
                        expect_error=True)
    assert (failed["code"], failed["operation_index"]) == ("design", len(operations) - 1), failed
    assert reason in failed["error"].lower() and failed["next"] and "result" not in failed, failed
    fresh = await call("inspect", document=doc, section="steps")
    assert fresh["revision"] == before["revision"] and fresh["result"] == before["result"]


async def sketch_rows(call, doc, sketch):
    """What every page of a sketch holds by ID, and its last page."""
    page = await call("sketch", document=doc, sketch=sketch)
    rows = page["result"]["items"]
    while (offset := page["result"]["next_offset"]) is not None:
        page = await call("sketch", document=doc, sketch=sketch, offset=offset)
        rows += page["result"]["items"]
    return {row["id"]: row for row in rows}, page


async def sketch_modify_workflow(call):
    """Round, repeat, move and label a bracket outline, changing each result once."""
    doc, start = await new_profile_part(call, "Bracket outline")
    outline = {"ref": "outline"}
    made = await apply_edits(
        call, start,
        op("sketch", doc, "create", "outline", name="Outline", plane="xy"),
        op("sketch", doc, "rectangle", "corner", sketch=outline, anchor="corner",
           xy_mm=[0, 0], width_mm=60, height_mm=40),
        op("sketch", doc, "point", "center", sketch=outline, xy_mm=[10, 10], fixed=False),
        op("sketch", doc, "circle", "bore", sketch=outline, center={"ref": "center"}, radius_mm=2),
        op("sketch", doc, "resize", sketch=outline, entity={"ref": "bore"}, radius_mm=3),
    )
    ids = {key: obj["id"] for key, obj in made["aliases"].items()}
    sketch = ids["outline"]
    frame, = [r for r in made["operations"] if "corners" in r]
    axes = (await call("sketch", document=doc, sketch=sketch))["result"]

    async def edit(action, alias=None, **fields):
        read = await call("inspect", document=doc, section="steps")
        done = await apply_edits(call, read, op("sketch", doc, action, alias, sketch=sketch, **fields))
        result, = done["operations"]
        assert result["solver"]["status"] == "converged", result
        return result

    async def rows():
        return (await sketch_rows(call, doc, sketch))[0]

    offset = await edit("pattern", "rim", curves=frame["lines"],
                        layout=dict(kind="offset", distance_mm=5))
    assert offset["copies"] == 1 and offset["sources"] == frame["lines"]
    changed = await edit("edit_pattern", pattern=offset["object"],
                         layout=dict(kind="offset", distance_mm=-4))
    assert changed["object"] == offset["object"] and not changed["removed"]
    holes = await edit("pattern", curves=[ids["bore"]],
                       layout=dict(kind="linear", line=axes["x_axis"], count=3, spacing_mm=20))
    assert holes["copies"] == 2 and holes["solver"]["dof"] == 3, holes
    held = await rows()
    copies = [r["curve"] for r in held.values() if (r.get("pattern") or {}).get("id") == holes["object"]]
    assert sorted(round(held[c["center"]]["xy_mm"][0]) for c in copies) == [30, 50], copies
    ring = await edit("pattern", curves=[ids["bore"]],
                      layout=dict(kind="circular", center=axes["origin"], count=2, angle_deg=360))
    mirror = await edit("pattern", curves=[ids["bore"]],
                        layout=dict(kind="mirror", line=axes["y_axis"]))
    for pattern in [ring, mirror, offset]:
        gone = await edit("delete", geometry=[pattern["object"]])
        assert gone["removed"]["patterns"]["ids"] == [pattern["object"]], gone

    rounded = await edit("corner", corners=frame["corners"][:2], shape=dict(kind="fillet", radius_mm=4))
    assert len(rounded["corners"]) == 2 and rounded["solver"]["dof"] == 3
    await edit("edit_corner", fillet=rounded["object"], shape=dict(kind="fillet", radius_mm=6))
    radius, = [r for r in (await rows()).values()
               if r["id"] == rounded["sizes"]["radius_constraints"][0]]
    assert math.isclose(radius["value"], 12 if radius["diameter"] else 6, abs_tol=1e-6), radius
    await edit("release_corner", fillet=rounded["object"])
    chamfer = await edit("corner", corners=frame["corners"][2:3],
                         shape=dict(kind="chamfer_distances", first_mm=3, second_mm=6))
    assert chamfer["sizes"]["second_distance_constraints"]

    width = await edit("driven_dimension", measure=dict(
        kind="distance", a=frame["corners"][3], b=frame["corners"][1], axis="aligned"))
    assert (await rows())[width["object"]]["driven"]
    moved = await edit("transform", geometry=[ids["bore"]], move_mm=[0, 5], angle_deg=90, copy=True)
    assert moved["copies"] == [{"source": ids["bore"], "copy": moved["object"]}]
    base = await edit("point", xy_mm=[0, -20], fixed=False)
    end = await edit("point", xy_mm=[60, -20], fixed=False)
    line = await edit("line", start=base["object"], end=end["object"])
    label = await edit("text", curve=line["object"], content="M6", height_mm=5)
    await edit("edit_text", text=label["object"], content="M6 x 3", align="center")
    gone = await edit("delete", geometry=[line["object"]])
    assert label["object"] in gone["removed"]["curves"]["ids"], gone
    await projected_outline(call)


async def projected_outline(call):
    """Take the edges of a block into a sketch above it and move one of them with the block."""
    doc, start = await new_profile_part(call, "Projected outline")
    base = {"ref": "base"}
    made = await apply_edits(
        call, start,
        op("sketch", doc, "create", "base", name="Base", plane="xy"),
        op("sketch", doc, "rectangle", "corner", sketch=base, anchor="corner",
           xy_mm=[0, 0], width_mm=30, height_mm=20),
        op("part", doc, "extrude", "block", sketch=base, name="Block", mode="new_body", depth_mm=10),
        op("sketch", doc, "create", "above", name="Above", plane="xy", offset_mm=15),
    )
    above = made["aliases"]["above"]["id"]
    width, = {r["width_constraint"] for r in made["operations"] if "width_constraint" in r}
    faces = await call("geometry", document=doc, query="faces")
    top = max(faces["result"]["items"], key=lambda f: f["centroid_mm"][2])
    project = op("sketch", doc, "project", "edge", sketch=above, picks=[top["selection"]])
    done = await apply_edits(call, faces, project)
    result, = done["operations"]
    assert result["curve_count"] == 4 and result["curves"][0] == result["object"], result

    async def across():
        rows, page = await sketch_rows(call, doc, above)
        xs = [row["xy_mm"][0] for row in rows.values() if "xy_mm" in row]
        return max(xs) - min(xs), page

    size, page = await across()
    assert math.isclose(size, 30, abs_tol=1e-6)
    # The pick is from before the projection.
    await call("batch", expect_error=True, revision=page["revision"], operations=[project])
    await apply_edits(call, page, op("sketch", doc, "dimension", sketch=made["aliases"]["base"]["id"],
                                     constraint=width, unit="mm", value=45))
    size, _ = await across()
    assert math.isclose(size, 45, abs_tol=1e-6)


async def selected_region_workflow(call):
    """Select the material between two concentric circles, keeping the bore open."""
    for action, travel in [("extrude", 10), ("revolve", 24 * math.pi)]:
        doc, start = await new_profile_part(call, "Hollow " + action)
        outline = {"ref": "contours"}
        made = await apply_edits(
            call, start,
            op("sketch", doc, "create", "contours", plane="xy", name="Collar"),
            op("sketch", doc, "round_profile", "center", sketch=outline,
               x_mm=0, y_mm=12, radius_mm=4),
            op("sketch", doc, "circle", "bore", sketch=outline,
               center={"ref": "center"}, radius_mm=3),
            op("sketch", doc, "constrain", sketch=outline,
               relation=dict(kind="radius", entity={"ref": "bore"}, radius_mm=3)),
        )
        sketch = made["aliases"]["contours"]["id"]
        await constrained_sketch(call, doc, sketch)
        detail = "compact" if action == "extrude" else "full"
        regions = await call("geometry", document=doc, query="regions", sketch=sketch, detail=detail)
        page = regions["result"]
        ring, = [r for r in page["items"] if r["holes"] == 1]
        pick = page.get("selection_base", {}) | ring["selection"]
        fields = dict(depth_mm=10) if action == "extrude" else dict(axis="x", angle_deg=360)
        feature = op("part", doc, action, "wall", name="Wall", mode="new_body",
                     sketch=sketch, regions=[pick], **fields)
        await apply_edits(call, regions, feature)
        steps = (await call("inspect", document=doc, section="steps"))["result"]["items"]
        assert steps[-1]["profile"] == dict(sketch=sketch, regions="selected", pick_count=1)
        body, = (await call("inspect", document=doc, section="geometry"))["result"]["items"]
        assert math.isclose(body["volume_mm3"], 7 * math.pi * travel, rel_tol=1e-7), body
    print("selected_region_workflow passed. Checked both hollow volumes and fully constrained sketches.")


async def slotted_plate_workflow(call):
    """Keep the slot centered as one parameter resizes the hexagon and both slot dimensions."""
    doc, start = await new_profile_part(call, "Slotted plate")
    built = await apply_edits(
        call, start,
        op("part", doc, "add_parameter", "span", name="span", expression="24 mm"),
        op("sketch", doc, "create", "outline", name="Hexagon", plane="xy"),
        op("sketch", doc, "regular_polygon", "hex", sketch={"ref": "outline"},
           x_mm=0, y_mm=0, radius_mm="span", sides=6, fit="circumscribed"),
        op("part", doc, "extrude", "plate", name="Plate", mode="new_body",
           sketch={"ref": "outline"}, depth_mm=6),
        op("sketch", doc, "create", "opening", name="Opening", plane="xy", offset_mm=-1),
        op("sketch", doc, "slot", "slot", sketch={"ref": "opening"},
           x_mm="-span / 2", y_mm=0, spacing_mm="span", width_mm="span / 4"),
        op("part", doc, "extrude", "cut", name="Through slot", mode="subtract",
           sketch={"ref": "opening"}, depth_mm=8),
    )
    ids = {key: obj["id"] for key, obj in built["aliases"].items()}
    polygon, = [r for r in built["operations"] if r.get("object") == ids["hex"]]
    slot, = [r for r in built["operations"] if r.get("object") == ids["slot"]]
    assert slot["center"] == ids["slot"]

    async def verify(span):
        width = span / 4
        outline = await constrained_sketch(call, doc, ids["outline"])
        circle = outline[polygon["circle"]]
        assert circle["polygon"] == ids["hex"] and circle["polygon_fit"] == "circumscribed"
        assert circle["sides"] == len(polygon["lines"]) == 6
        assert circle["construction"] and circle["first_corner"] == polygon["corners"][0]
        assert math.isclose(circle["curve"]["radius_mm"], span, abs_tol=1e-6)
        assert outline[polygon["radius_constraint"]]["diameter"]
        assert all(outline[line]["polygon"] == ids["hex"] for line in polygon["lines"])
        opening = await constrained_sketch(call, doc, ids["opening"])
        centers = [slot["center"], slot["second_center"]]
        assert [opening[arc]["curve"]["center"] for arc in slot["arcs"]] == centers
        for center, x in zip(centers, [-span / 2, span / 2], strict=True):
            assert math.dist(opening[center]["xy_mm"], [x, 0]) < 1e-6
        for row, value in [(outline[polygon["radius_constraint"]], 2 * span),
                           (opening[slot["x_constraint"]], span / 2),
                           (opening[slot["spacing_constraint"]], span),
                           (opening[slot["width_constraint"]], width)]:
            assert row["unit"] == "mm" and not row["driven"] and "span" in row["expression"], row
            assert math.isclose(row["value"], value, abs_tol=1e-6), row

        solid, = (await call("inspect", document=doc, section="geometry"))["result"]["items"]
        area = 2 * math.sqrt(3) * span**2 - span * width - math.pi * (width / 2)**2
        assert solid["bodies"] == 1 and not solid["issue_count"]
        assert math.isclose(solid["volume_mm3"], area * 6, rel_tol=1e-6), solid
        faces = await call("geometry", document=doc, query="faces")
        # Only the two hex flats face along X and only the slot walls face along Y.
        planes = [f for f in faces["result"]["items"] if f["geometry"]["type"] == "plane"]
        for axis, expected in enumerate([2 * span, width]):
            first, second = [f["selection"] for f in planes if abs(f["geometry"]["normal"][axis]) > .99]
            measured = await call("geometry", document=doc, query="measure",
                                  snapshot=faces["snapshot"], first=first, second=second)
            assert any(math.isclose(q.get("distance_mm", 0), expected, abs_tol=1e-6)
                       for q in measured["result"]["quantities"]), measured

    await verify(24)
    steps = await call("inspect", document=doc, section="steps")
    assert [(s["step"], s["kind"]) for s in steps["result"]["items"]] == [
        (ids["outline"], "Sketch"), (ids["plate"], "Extrude"),
        (ids["opening"], "Sketch"), (ids["cut"], "Extrude")]
    resize = op("part", doc, "edit_parameter", parameter=ids["span"], expression="32 mm")
    await refused_profile(call, doc, steps, "expression", resize,
                          op("sketch", doc, "regular_polygon", sketch=ids["outline"],
                             x_mm=0, y_mm=0, radius_mm="missing_size", sides=6, fit="inscribed"))
    await refused_profile(call, doc, steps, "coordinate", resize,
                          op("sketch", doc, "slot", sketch=ids["opening"],
                             x_mm="span - span", y_mm=0, spacing_mm=12, width_mm=4))
    await apply_edits(call, steps, resize)
    await verify(32)
    print("slotted_plate_workflow passed. Resized a hexagonal plate and measured its 6 and 8 mm slots.")


async def spline_sweep_workflow(call):
    """Raise the middle of a smooth path and increase the diameter of the rod following it."""
    doc, start = await new_profile_part(call, "Bent rod")
    created = await apply_edits(call, start,
                                op("sketch", doc, "create", "path", name="Path", plane="xy"))
    path = created["aliases"]["path"]["id"]
    frame = await call("sketch", document=doc, sketch=path)

    def fit_point(name, axis, offset):
        pair = dict(a=frame["result"]["origin"], b={"ref": name})
        xy = [offset, 0] if axis == "horizontal" else [0, offset]
        return [
            op("sketch", doc, "point", name, sketch=path, xy_mm=xy),
            op("sketch", doc, "constrain", sketch=path, relation=dict(kind=axis + "_points", **pair)),
            op("sketch", doc, "constrain", name + "_size", sketch=path,
               relation=dict(kind="distance", axis=axis, distance_mm=abs(offset), **pair)),
        ]

    built = await apply_edits(
        call, frame,
        *fit_point("left", "horizontal", -30),
        *fit_point("peak", "vertical", 10),
        *fit_point("right", "horizontal", 30),
        op("sketch", doc, "spline", "bend", sketch=path,
           through=[{"ref": name} for name in ("left", "peak", "right")]),
        op("part", doc, "sweep", "rod", name="Rod", mode="new_body", path_sketch=path,
           path=[{"ref": "bend"}], profile=dict(kind="round", diameter_mm=4)),
    )
    ids = {key: obj["id"] for key, obj in built["aliases"].items()}

    async def verify(rise, diameter):
        rows = await constrained_sketch(call, doc, path)
        curve = rows[ids["bend"]]["curve"]
        assert curve["kind"] == "spline" and not curve["closed"] and curve["point_count"] == 3
        assert curve["through"] == [ids["left"], ids["peak"], ids["right"]]
        assert math.dist(rows[ids["peak"]]["xy_mm"], [0, rise]) < 1e-6
        height = rows[ids["peak_size"]]
        assert not height["driven"] and height["unit"] == "mm" and height["value"] == rise
        steps = await call("inspect", document=doc, section="steps")
        sketch, rod = steps["result"]["items"]
        assert sketch["step"] == path and (rod["step"], rod["kind"]) == (ids["rod"], "Sweep")
        assert rod["sweep"] == dict(mode="new_body", path_sketch=path, path=[ids["bend"]],
                                    profile=dict(kind="round", diameter_mm=diameter), partial=False)
        size, = rod["dimensions"]
        assert (size["field"], size["field_unit"], size["value"]) == ("diameter", "mm", diameter)

        # The left half of this symmetric natural cubic has x = 30(t - 1), y = rise(3t - t³)/2.
        # Integrate its speed independently of the sweep and double the length.
        length = 2 * sum(math.hypot(30, 1.5 * rise * (1 - ((i + .5) / 512)**2))
                         for i in range(512)) / 512
        area = math.pi * (diameter / 2)**2
        solid, = (await call("inspect", document=doc, section="geometry"))["result"]["items"]
        assert solid["bodies"] == 1 and not solid["issue_count"]
        assert math.isclose(solid["volume_mm3"], area * length, rel_tol=1e-3), solid
        faces = (await call("geometry", document=doc, query="faces"))["result"]["items"]
        for x in (-30, 30):
            cap, = [f for f in faces if math.dist(f["centroid_mm"], [x, 0, 0]) < 1e-3]
            assert math.isclose(cap["area_mm2"], area, rel_tol=1e-4), cap
        return steps

    steps = await verify(10, 4)
    trial = op("sketch", doc, "create", "trial", name="Trial profile", plane="yz")
    profile = {"ref": "trial"}
    # Distinct IDs, but the curve would silently skip the second point and build a straight line.
    await refused_profile(
        call, doc, steps, "distinct fit points", trial,
        op("sketch", doc, "point", "a", sketch=profile, xy_mm=[0, 0]),
        op("sketch", doc, "point", "b", sketch=profile, xy_mm=[0, 1e-8]),
        op("sketch", doc, "point", "c", sketch=profile, xy_mm=[20, 10]),
        op("sketch", doc, "spline", sketch=profile, through=[{"ref": name} for name in "abc"]),
    )
    await refused_profile(
        call, doc, steps, "closed", trial,
        op("part", doc, "sweep", name="Empty sweep", mode="new_body", path_sketch=path,
           path=[ids["bend"]], profile=dict(kind="sketch", sketch=profile)),
    )
    await apply_edits(
        call, steps,
        op("part", doc, "number", step=ids["rod"], field="diameter", unit="mm", value=6),
        op("sketch", doc, "dimension", sketch=path, constraint=ids["peak_size"], unit="mm", value=15),
    )
    await verify(15, 6)
    print("spline_sweep_workflow passed. Raised the bend and measured the 4 and 6 mm rods.")


async def enclosure_workflow(call):
    """Build the case below the hinge plane, with the lid above it."""
    async def write(tool, **fields):
        revision = (await call("documents"))["revision"]
        return (await call(tool, revision=revision, **fields))["result"]

    size = dict(width_mm=80, depth_mm=50)
    case = (await write("create_box", name="Case", **size, height_mm=20))["document"]
    lid = (await write("create_document", kind="part", name="Lid"))["document"]
    steps = await call("inspect", document=case, section="steps")
    footprint = steps["result"]["items"][0]["step"]

    def rectangle(doc, alias, inset, height):
        profile = {"ref": alias}
        sketch = [op("sketch", doc, "create", alias, name=alias, plane="xy", offset_mm=height)]
        corners = [(inset, inset), (80 - inset, inset), (80 - inset, 50 - inset), (inset, 50 - inset)]
        for corner, xy in zip("abcd", corners, strict=True):
            sketch.append(op("sketch", doc, "point", corner, sketch=profile, xy_mm=list(xy), fixed=True))
        for start, end in zip("abcd", "bcda", strict=True):
            sketch.append(op("sketch", doc, "line", sketch=profile,
                             start={"ref": start}, end={"ref": end}))
        return sketch

    await write("batch", operations=[
        op("sketch", case, "offset", sketch=footprint, offset_mm=-20),
        *rectangle(case, "Pocket", 2, -18),
        op("part", case, "extrude", sketch={"ref": "Pocket"}, name="Hollow",
           mode="subtract", depth_mm=20),
    ])
    await write("batch", operations=[
        *rectangle(lid, "Outline", 0, 0),
        op("part", lid, "extrude", sketch={"ref": "Outline"}, name="Cover",
           mode="new_body", depth_mm=2),
    ])
    shape = await call("inspect", document=case, section="geometry")
    solid, = shape["result"]["items"]
    assert solid["bodies"] == 1 and math.isclose(solid["volume_mm3"], 80 * 50 * 20 - 76 * 46 * 18)
    faces = await call("geometry", document=case, query="faces")

    def floor(area):
        face, = [f for f in faces["result"]["items"] if math.isclose(f["area_mm2"], area)]
        return face["selection"]

    thickness = await call("geometry", document=case, snapshot=faces["snapshot"],
                           query="measure", first=floor(80 * 50), second=floor(76 * 46))
    assert any(math.isclose(q.get("distance_mm", 0), 2)
               for q in thickness["result"]["quantities"])
    await call("render", document=case, view="front",
               section=dict(normal=[0, -1, 0], offset_mm=-25))
    assembly = (await write("create_document", kind="assembly", name="Enclosure"))["document"]
    drawing = (await write("create_document", kind="drawing", name="Case drawing"))["document"]
    position = dict(translation_mm=[0, 0, 0], rotation_deg=[0, 0, 0])
    joint = dict(joint={"ref": "hinge"}, field="angle_deg")
    result = await write("batch", operations=[
        op("assembly", assembly, "insert", "base", source_document=case, **position),
        op("assembly", assembly, "insert", "cover", source_document=lid, **position),
        op("assembly", assembly, "create_joint", "hinge", first={"ref": "cover"},
           second={"ref": "base"}, kind="revolute", axis="x", flip=True),
        op("assembly", assembly, "set_limit", **joint, bound="min", value=0),
        op("assembly", assembly, "set_limit", **joint, bound="max", value=90),
        op("drawing", drawing, "start_sheet", source_document=assembly, direction="front"),
    ])
    ids = {key: obj["id"] for key, obj in result["aliases"].items()}
    motion = dict(joint=ids["hinge"], field="angle_deg", values=[0, 45, 90],
                  check_pair=[ids["base"], ids["cover"]])
    poses = await call("sample_motion", document=assembly, motion=motion)
    for angle, pose in zip(motion["values"], poses["result"]["samples"], strict=True):
        assert math.isclose(pose["motion"]["reached"], angle, abs_tol=1e-6)
        assert pose["comparison"]["status"] == "contact", pose
    for angle in [60, 0]:
        await write("batch", operations=[
            op("assembly", assembly, "drive_joint", joint=ids["hinge"], field="angle_deg", value=angle)
        ])
        await call("render", document=assembly, view="isometric",
                   focus=dict(mode="highlight", path=[ids["cover"]]))
    page = await call("inspect", document=drawing, section="drawing")
    sheet, = [r["sheet"] for r in page["result"]["items"] if r["type"] == "sheet"]
    front, = [r for r in page["result"]["items"] if r["type"] == "view"]
    assert front["source_document"] == assembly and front["status"] == "projected"
    await write("batch", operations=[
        op("drawing", drawing, "set_title", sheet=sheet, field="number", text="ENC-01"),
        op("drawing", drawing, "add_side", sheet=sheet, parent=front["view"], side="right",
           gap_mm=15),
    ])
    revised = await call("inspect", document=drawing, section="drawing")
    views = [r for r in revised["result"]["items"] if r["type"] == "view"]
    assert len(views) == 2 and all(r["status"] == "projected" for r in views)
    page = await call("drawing_items", document=drawing)
    edges = list(page["result"]["items"])
    while (offset := page["result"]["next_offset"]) is not None:
        page = await call("drawing_items", document=drawing, snapshot=page["snapshot"], offset=offset)
        edges.extend(page["result"]["items"])

    def width(view):
        low, high = view["bounds_mm"]
        bottom, = [e for e in edges if e["view"] == view["view"]
                   and "aligned" in e["single_kinds"]
                   and math.dist(e["bounds_mm"][0], low) < .001
                   and math.dist(e["bounds_mm"][1], [high[0], low[1]]) < .001]
        return op("drawing", drawing, "add_dimension", sheet=sheet, view=view["view"],
                  picks=[bottom["selection"]], kind="aligned",
                  at_mm=[(low[0] + high[0]) / 2, low[1] - 12])

    await call("batch", revision=page["revision"], operations=[width(view) for view in views])
    annotated = await call("inspect", document=drawing, section="drawing")
    dims = [r for r in annotated["result"]["items"] if r["type"] == "dimension"]
    assert all(r["trust"] == "sure" for r in dims)
    assert sorted(round(r["value_mm"], 6) for r in dims) == [50, 80]
    print("enclosure_workflow passed. Measured a 2 mm base, checked three lid poses and dimensioned two views.")
    return assembly, drawing


async def branch_workflow(call, plate, box):
    first = (await call("status"))["branch"]
    steps = await call("inspect", document=plate, section="steps")
    step, = [s for s in steps["result"]["items"] if s["editable_distance_mm"] == 9]
    edit = dict(document=plate, step=step["step"])
    thin = await call("create_branch", name="thin plate")
    assert thin["branch_name"].endswith(": thin plate")
    thick = await call("create_branch", name="thick plate", **{"from": first})
    thin, thick = thin["branch"], thick["branch"]
    assert (await call("status"))["branch"] == thick

    async def distance(branch):
        read = await call("inspect", document=plate, section="steps", branch=branch)
        assert read["branch"] == branch
        found, = [s for s in read["result"]["items"] if s["step"] == step["step"]]
        return read["revision"], found["editable_distance_mm"]

    # The thin idea starts from the shared design, the thick one from the first branch.
    here, there = await distance(thin), await distance(thick)
    assert (here[1], there[1]) == (8, 9)
    refused = await call("change_extrude", branch=thin, revision=there[0], distance_mm=3,
                         expect_error=True, **edit)
    assert refused["code"] == "stale"
    assert "from your branch" in refused["error"], refused
    thinner = await call("change_extrude", branch=thin, revision=here[0], distance_mm=5, **edit)
    # The current branch wasn't touched, so its revision still holds.
    await call("change_extrude", revision=there[0], distance_mm=14, **edit)
    # The answer to a write is enough for the next one on its branch.
    await call("change_extrude", branch=thin, revision=thinner["revision"], distance_mm=4, **edit)
    assert [(await distance(b))[1] for b in (first, thin, thick)] == [9, 4, 14]
    # The box was made on the first branch, after the design was shared.
    await call("inspect", document=box, section="steps", branch=thin, expect_error=True)
    await call("inspect", document=box, section="steps", branch=thick)
    for branch in (thin, thick):
        shown = await call("render", document=plate, branch=branch,
                           view={"eye": [1, -2, 3], "up": [0, 0, 1]})
        assert shown["branch"] == branch

    differ = (await call("compare_branches", branch=thick, **{"with": thin}))["result"]
    assert differ["only_there"]["count"] == 2 and differ["only_here"]["count"] > 1
    assert differ["only_here"]["changes"][0]["documents"] == [plate]
    rows = (await call("branches"))["result"]["items"]
    assert {r["branch"]: r["from"] for r in rows} == {
        first: "shared", thin: "shared", thick: first}
    assert [r["branch"] for r in rows if r["current"]] == [thick]
    back = await call("switch_branch", branch=first)
    assert back["branch"] == first == (await call("status"))["branch"]
    print("branch_workflow passed. Two ideas edited, rendered and compared next to the first.")


async def exploded_workflow(call, assembly, drawing):
    """Keep the dimensioned enclosure sheet assembled and show lid removal on sheet two."""
    async def read_assembly():
        return await call("inspect", document=assembly, section="assembly")

    async def read_drawing():
        return await call("inspect", document=drawing, section="drawing")

    def explode(action, alias=None, **fields):
        return op("assembly", assembly, action, alias, **fields)

    def draw(action, alias=None, **fields):
        return op("drawing", drawing, action, alias, **fields)

    placed = (await read_assembly())["result"]["items"]
    hinge, = [r for r in placed if "joint" in r]
    lid = hinge["moving_instance"]
    assert lid == hinge["first"]["instance"] and not hinge["error"]
    original = await read_drawing()
    first = original["result"]["items"]
    added = await apply_edits(
        call, original,
        explode("create_explosion", "apart", name="Lift", instances=[lid], translation_mm=[0, 0, 20]),
        explode("add_step", "slide", explosion={"ref": "apart"}, instances=[lid],
                translation_mm=[10, 0, 0]),
        draw("add_sheet", "service", source_document=assembly, direction="front", name="Lid removal"),
        draw("set_title", sheet={"ref": "service"}, field="number", text="ENC-02"),
    )
    lift, slide, paper, _ = added["operations"]
    explosion = lift["explosion"]
    assert lift["id"] == explosion == slide["explosion"] and slide["step"] == slide["id"]
    assert lift["step"] != slide["step"] and lift["trails"] and slide["step_count"] == 2
    sheet, base = paper["sheet"], paper["view"]
    assert sheet == paper["id"] and paper["source_document"] == assembly
    assert paper["name"] == "Lid removal" and sheet != first[0]["sheet"]

    def show(value):
        return draw("set_explosion", "front", sheet=sheet, view=base,
                    source_document=assembly, explosion=value)

    linked = await apply_edits(
        call, await read_drawing(), show(explosion),
        draw("add_side", "side", sheet=sheet, parent={"ref": "front"}, side="right", gap_mm=15),
    )
    front, side = linked["operations"]
    assert front["id"] == base and front["explosion"] == explosion

    # Render the saved view independently of what the drawing shows.
    camera = dict(document=assembly, view="front", width_px=480, height_px=320)
    closed = (await call("render", **camera))["result"]
    assert "explosion" not in closed and math.isclose(closed["mm_per_px"], 80 / 432)
    missing = await call("render", explosion=str(uuid.uuid4()), **camera, expect_error=True)
    assert missing["code"] == "stale"

    async def check(name, trails, shift, *, assembled=False):
        rows = (await read_assembly())["result"]["items"]
        assert [r for r in rows if "explosion" not in r] == placed
        header, *steps = [r for r in rows if r.get("explosion") == explosion]
        assert header["name"] == name and header["trails"] == trails
        expected = [(lift["step"], [0, 0, 20])]
        if shift:
            expected.append((slide["step"], [shift, 0, 0]))
        assert header["step_count"] == len(expected)
        for row, (step, delta) in zip(steps, expected, strict=True):
            assert row["step"] == step and row["instances"] == [lid]
            assert row["translation_mm"] == delta and not row["evenly"]

        page = await read_drawing()
        rows = page["result"]["items"]
        assert [r for r in rows if r["sheet"] != sheet] == first
        apart = await call("render", **camera, explosion=explosion)
        assert apart["revision"] == page["revision"]
        image = apart["result"]
        assert image["explosion"] == explosion
        assert math.isclose(image["mm_per_px"], (80 + shift) / 432)
        x, y, z = closed["center_mm"]
        assert math.dist(image["center_mm"], [x + shift / 2, y, z + 10]) < .001
        assert (await call("render", **camera))["result"] == closed
        service, face, end = [r for r in rows if r["sheet"] == sheet]
        assert service["name"] == paper["name"] and service["title_block"]["number"] == "ENC-02"
        assert face["view"] == end["parent"] == base and end["view"] == side["id"]
        selected = None if assembled else explosion
        assert face["explosion"] == selected
        # A horizontal slide widens only the front. Both projections see the lift.
        height = 22 if assembled else 42
        for view, width in [(face, 80 if assembled else 80 + shift), (end, 50)]:
            assert view["source_document"] == assembly and view["effective_explosion"] == selected
            assert view["status"] == "projected" and view["collision"] is None
            if not assembled:
                assert view["explosion_name"] == name and view["explosion_trails"] == trails
                assert view["explosion_step_count"] == len(expected)
            low, high = view["bounds_mm"]
            n, d = view["effective_scale"]
            extent = [(b - a) * d / n for a, b in zip(low, high, strict=True)]
            assert math.dist(extent, [width, height]) < .001, extent
        return page

    page = await check("Lift", True, 10)
    adjust = explode("edit_step", explosion=explosion, step=slide["step"],
                     instances=[lid], translation_mm=[16, 0, 0])
    # A missing explosion on a later drawing edit must roll back the assembly edit.
    failed = await call("batch", revision=page["revision"], expect_error=True,
                        operations=[adjust, show(str(uuid.uuid4()))])
    assert failed["operation_index"] == 1 and failed["code"] == "stale"
    assert (await check("Lift", True, 10))["revision"] == page["revision"]
    updated = await apply_edits(
        call, page, adjust,
        explode("rename_explosion", explosion=explosion, name="Lid off"),
        explode("set_trails", explosion=explosion, trails=False),
    )
    assert [r["id"] for r in updated["operations"]] == [slide["step"], explosion, explosion]
    page = await check("Lid off", False, 16)
    cleared = await apply_edits(call, page, show("assembled"))
    assert cleared["operations"][0]["explosion"] is None
    page = await check("Lid off", False, 16, assembled=True)

    # Leave the lid out of both views, then put it back.
    def leave(parts):
        return draw("edit_view", sheet=sheet, view=base, left_out=parts)

    alone = await apply_edits(call, page, leave([lid]))
    assert alone["operations"][0]["left_out"] == [lid]
    rows = [r for r in (await read_drawing())["result"]["items"] if r["sheet"] == sheet]
    assert [r.get("left_out") for r in rows] == [None, [lid], [lid]]
    page = await read_drawing()
    unknown = await call("batch", revision=page["revision"], expect_error=True,
                         operations=[leave([str(uuid.uuid4())])])
    assert unknown["code"] == "stale"
    everything = await call("batch", revision=page["revision"], expect_error=True,
                            operations=[leave([r["instance"] for r in placed
                                               if "instance" in r and "joint" not in r])])
    assert everything["code"] == "design"
    await apply_edits(call, page, leave([]))
    page = await check("Lid off", False, 16, assembled=True)
    removed = await apply_edits(call, page, explode("remove_step", explosion=explosion,
                                                    step=slide["step"]), show(explosion))
    assert removed["operations"][0]["id"] == slide["step"]
    page = await check("Lid off", False, 0)
    last = explode("remove_step", explosion=explosion, step=lift["step"])
    refused = await call("batch", revision=page["revision"], operations=[last], expect_error=True)
    assert refused["code"] == "design" and refused["operation_index"] == 0
    image = await call("render_sheet", document=drawing, sheet=sheet)
    assert image["revision"] == page["revision"] and image["result"]["sheet"] == sheet

    # List both parts, then cut the case and the lifted lid through the middle.
    async def on_sheet(kind):
        rows = (await read_drawing())["result"]["items"]
        return [r for r in rows if r["sheet"] == sheet and r["type"] == kind]

    added = await apply_edits(call, page, draw("add_parts_list", "parts", sheet=sheet, view=base))
    parts = added["operations"][0]["id"]
    listed, = await on_sheet("parts_list")
    assert listed["parts_list"] == parts and listed["view"] == base and listed["status"] == "listed"
    assert [(r["number"], r["quantity"]) for r in listed["parts"]] == [(1, 1), (2, 1)]
    assert {r["name"] for r in listed["parts"]} == {"Case", "Lid"} and not listed["left_over"]
    assert [r["number"] for r in listed["balloon_places"]] == [1, 2]
    low, high = listed["bounds_mm"]
    for view in await on_sheet("view"):
        a, b = view["bounds_mm"]
        assert any(high[i] <= a[i] or low[i] >= b[i] for i in (0, 1))
    await apply_edits(call, await read_drawing(),
                      draw("edit_parts_list", sheet=sheet, parts_list=parts, balloons=False))
    plain, = await on_sheet("parts_list")
    assert plain["parts"] == listed["parts"] and not plain["balloon_places"]
    cut = await apply_edits(call, await read_drawing(), draw(
        "add_section", "cut", sheet=sheet, parent=base, line_mm=[[40, -30], [40, 30]]))
    assert cut["operations"][0]["letter"] == "A"
    section, = [r for r in await on_sheet("view") if r["view"] == cut["operations"][0]["id"]]
    assert section["parent"] == base and section["status"] == "projected"
    assert section["line_mm"] == [[40, -30], [40, 30]] and section["collision"] is None
    n, d = section["effective_scale"]
    extent = [(b - a) * d / n for a, b in zip(*section["bounds_mm"], strict=True)]
    assert math.dist(extent, [50, 42]) < .001, extent
    await apply_edits(call, await read_drawing(),
                      draw("delete_parts_list", sheet=sheet, parts_list=parts),
                      draw("delete_view", sheet=sheet, view=section["view"]))
    assert not await on_sheet("parts_list")
    await check("Lid off", False, 0)
    print("exploded_workflow passed. Checked the exploded model, both lid views, a parts list, "
          "a section and the original sheet.")


def enclosure_mesh(path):
    """Read the actual triangles, including both placements, in millimeters."""
    if path.suffix == ".stl":
        data = path.read_bytes()
        count, = struct.unpack_from("<I", data, 80)
        assert count and len(data) == 84 + 50 * count
        for xyz in struct.iter_unpack("<12x9f2x", data[84:]):
            yield xyz[:3], xyz[3:6], xyz[6:]
    elif path.suffix == ".3mf":
        with ZipFile(path) as package:
            model = ElementTree.fromstring(package.read("3D/3dmodel.model"))
        assert model.get("unit") == "millimeter"
        objects = {o.get("id"): o for o in model.findall("{*}resources/{*}object")}
        items = model.findall("{*}build/{*}item")
        assert len(items) == 2
        for item in items:
            mesh = objects[item.get("objectid")].find("{*}mesh")
            vertices = [tuple(float(v.get(k)) for k in "xyz")
                        for v in mesh.findall("{*}vertices/{*}vertex")]
            for face in mesh.findall("{*}triangles/{*}triangle"):
                indices = [int(face.get(k)) for k in ("v1", "v2", "v3")]
                assert min(indices) >= 0
                yield tuple(vertices[i] for i in indices)
    else:
        assert path.suffix == ".obj"
        vertices = []
        for line in path.read_text().splitlines():
            if line.startswith("v "):
                vertices.append(tuple(map(float, line.split()[1:])))
            elif line.startswith("f "):
                indices = [int(corner.split("/")[0]) for corner in line.split()[1:]]
                assert min(indices) >= 1
                yield tuple(vertices[i - 1] for i in indices)


def check_enclosure_mesh(path):
    # The hollow case and its lid have only flat faces, so tessellation preserves volume.
    triangles = list(enclosure_mesh(path))
    vertices = [p for triangle in triangles for p in triangle]
    sizes = [max(axis) - min(axis) for axis in zip(*vertices, strict=True)]
    assert math.dist(sizes, [80, 50, 22]) < 1e-5, sizes
    volume = 0
    for (x, y, z), (a, b, c), (u, v, w) in triangles:
        volume += x * (b * w - c * v) + y * (c * u - a * w) + z * (a * v - b * u)
    assert math.isclose(volume / 6, 80 * 50 * 22 - 76 * 46 * 18, rel_tol=1e-6), volume / 6


async def export_workflow(call, command, label, tmp, assembly, drawing):
    for fmt in ("step", "stl", "3mf", "obj", "pdf"):
        document = drawing if fmt == "pdf" else assembly
        revision = (await call("documents"))["revision"]
        request = await call("request_export", document=document, revision=revision, format=fmt)
        assert request["result"]["state"] == "pending" and request["result"]["format"] == fmt
        handle = request["result"]["handle"]
        path = tmp / f"enclosure.{fmt}"
        assert (await call("export_file", handle=handle))["result"]["state"] == "pending"
        assert not path.exists()
        await command(f"msg assistants:export={label}={path}")
        receipt = (await call("export_file", handle=handle))["result"]
        assert receipt["state"] == "exported" and receipt["document"] == document
        assert receipt["format"] == fmt and receipt["bytes"] == path.stat().st_size
        if fmt in ("step", "pdf"):
            assert path.read_bytes().startswith(b"%PDF-" if fmt == "pdf" else b"ISO-10303-21")
        else:
            check_enclosure_mesh(path)
        spent = await call("export_file", handle=handle, expect_error=True)
        assert spent["code"] == "stale"
    print("export_workflow passed. Checked STEP, STL, 3MF, OBJ, PDF and one approval per file.")


def inline_targets(schema):
    """Compare single actions with the complete guide, including every referenced field."""
    definitions = schema.get("$defs", {})
    refs = dict.fromkeys(definitions, 0)

    def inline(node):
        if isinstance(node, list):
            return [inline(value) for value in node]
        if isinstance(node, dict):
            if "$ref" in node:
                name = node["$ref"].removeprefix("#/$defs/")
                assert node == {"$ref": f"#/$defs/{name}"}
                refs[name] += 1
                return inline(definitions[name])
            return {key: inline(value) for key, value in node.items() if key != "$defs"}
        return node

    result = inline(schema)
    assert all(refs.values()), refs
    return result


def check_angle_schemas(editors, tools):
    """Check both sides of each conditional bound in the advertised schemas."""
    document, item = str(uuid.uuid4()), str(uuid.uuid4())

    def accepts(op, **edit):
        return editors[op].is_valid(dict(op=op, document=document, edit=edit))

    dim = dict(action="dimension", sketch=item, constraint=str(uuid.uuid4()))
    assert accepts("sketch_edit", **dim, unit="mm", value=181)
    assert accepts("sketch_edit", **dim, unit="deg", value=180)
    assert not accepts("sketch_edit", **dim, unit="deg", value=181)
    for value in (-360, -180, -0.001, -0.0009, 0, 0.0009, 0.001, 180, 360, 361):
        relation = dict(kind="angle", a=item, b=document, angle_deg=value, reversed=False)
        assert accepts("sketch_edit", action="constrain", sketch=item,
                       relation=relation) == (0.001 <= abs(value) <= 180), value
        assert accepts("part_edit", action="revolve", name="Ring", sketch=item,
                       axis="y", mode="new_body", angle_deg=value) == (0.001 <= abs(value) <= 360), value
    drive = dict(action="drive_joint", joint=item)
    sample = Draft202012Validator(tools["sample_motion"].inputSchema["properties"]["motion"])
    assert accepts("assembly_edit", **drive, field="angle_deg", value=-1)
    assert sample.is_valid(dict(joint=item, field="angle_deg", values=[-1]))
    for value, valid in [(-1, False), (0, True), (180, True), (181, False)]:
        assert accepts("assembly_edit", **drive, field="tilt_deg", value=value) == valid
        motion = dict(joint=item, field="tilt_deg", values=[90, value])
        assert sample.is_valid(motion) == valid


# The drawn plate in the photo, 60 x 30 mm at 5 px per mm, with a round hole of 10 mm.
PLATE_PX, HOLE_PX, PX_PER_MM = (50, 40, 350, 190), (260, 115), 5


def photo(tmp):
    """A made picture of a plate with a hole on a light table, as a PNG file."""
    def pixel(x, y):
        left, top, right, bottom = PLATE_PX
        inside = left <= x < right and top <= y < bottom
        if inside and math.dist((x + .5, y + .5), HOLE_PX) > 5 * PX_PER_MM:
            return bytes((70, 110 + x // 8, 150))
        return bytes((226, 214 - y // 16, 190))

    width, height = 400, 240
    rows = b"".join(b"\0" + b"".join(pixel(x, y) for x in range(width)) for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    path = tmp / "plate on a table.png"
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    return path


async def photo_workflow(call):
    """Size the designer's photo, build the plate it shows from pixels of a render and compare."""
    docs = (await call("documents"))["result"]["items"]
    doc, = [d["document"] for d in docs if d["name"] == "Traced"]

    async def read():
        page = await call("inspect", document=doc, section="steps")
        rows = {row["name"]: row for row in page["result"]["items"]}
        return page, rows["plate on a table"]

    page, step = await read()
    assert step["image"]["pixels"] == [400, 240] and not step["image"]["flipped"]
    onto = dict(document=doc, view={"image": step["step"]}, width_px=1000, height_px=600)

    async def look(**fields):
        # A tool with a look at the PNG would read these points off it.
        seen = await call("render", **onto, **fields)
        row, = seen["result"]["images"]
        assert row["step"] == step["step"] and row["pixels"] == [400, 240]
        at, right, down = (row["image_px"][k] for k in ("at_top_left", "per_px_right", "per_px_down"))
        assert abs(right[1]) < 1e-9 and abs(down[0]) < 1e-9

        def shown(px):
            return (px[0] - at[0]) / right[0], (px[1] - at[1]) / down[1]

        def sketch(point):
            at, right, down = (row["sketch_mm"][k] for k in ("at_top_left", "per_px_right", "per_px_down"))
            return [at[i] + point[0] * right[i] + point[1] * down[i] for i in (0, 1)]

        return lambda px: sketch(shown(px))

    await look()
    left, top, right, bottom = PLATE_PX
    result = await apply_edits(call, page, op(
        "part", doc, "edit_reference_image", step=step["step"], rotation_deg=12, opacity_percent=60,
        calibrate={"first_px": [left, top], "second_px": [right, top], "distance_mm": 60}))
    assert math.isclose(result["operations"][0]["width_mm"], 400 / PX_PER_MM)
    # Turned about its middle and then sized about the corner. Put it straight and the hole at the origin.
    page, step = await read()
    at = (await look(images="over"))(HOLE_PX)
    result = await apply_edits(call, page, op(
        "part", doc, "edit_reference_image", step=step["step"], rotation_deg=0))
    page, step = await read()
    at = (await look())(HOLE_PX)
    here = result["operations"][0]
    await apply_edits(call, page, op("part", doc, "edit_reference_image", step=step["step"],
                                     x_mm=here["x_mm"] - at[0], y_mm=here["y_mm"] - at[1]))
    page, step = await read()
    sketch = await look(images="outlines")
    assert math.dist(sketch(HOLE_PX), (0, 0)) < 1e-6
    low, high = sketch((left, bottom)), sketch((right, top))
    assert math.dist(low, (-42, -15)) < 1e-6 and math.dist(high, (18, 15)) < 1e-6
    made = await apply_edits(
        call, page,
        op("sketch", doc, "create", "plate", name="Plate", plane="xy"),
        op("sketch", doc, "rectangle", sketch={"ref": "plate"}, anchor="corner", xy_mm=low,
           width_mm=high[0] - low[0], height_mm=high[1] - low[1]),
        op("sketch", doc, "point", "center", sketch={"ref": "plate"}, xy_mm=[0, 0]),
        op("sketch", doc, "circle", sketch={"ref": "plate"}, center={"ref": "center"}, radius_mm=5))
    plate = made["aliases"]["plate"]["id"]
    regions = await call("geometry", document=doc, query="regions", sketch=plate)
    around, = [r["selection"] for r in regions["result"]["items"] if r["holes"] == 1]
    await apply_edits(call, regions, op("part", doc, "extrude", name="Body", sketch=plate, regions=[around],
                                        mode="new_body", depth_mm=4))
    await look(images="outlines")
    solid = (await call("inspect", document=doc, section="geometry"))["result"]["items"][0]
    assert math.isclose(solid["volume_mm3"], (60 * 30 - math.pi * 25) * 4, rel_tol=1e-6)
    print("photo_workflow passed. Sized the designer's photo and built the plate it shows.")


async def exercise(tmp, app, extra_workflow=None):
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
                  "msg newdrawing\nwait", "msg newassembly\nwait", "msg newemptydrawing\nwait",
                  # What only the designer makes: a joint on edges and a gear modeled in the Assembly.
                  "msg newassembly\nwait", "msg docrename\nmsg docname:Workshop\nmsg doccommit",
                  "msg insertsrc:0\nwait", "msg accept\nwait",
                  "msg insertsrc:0\nwait", "msg value:x=100\nmsg value:y=20\nmsg accept\nwait",
                  "msg view:iso\nmsg fit\nwait", "msg add:joint\nwait",
                  "click world 0 -25 8", "click world 100 -5 8", "msg accept\nwait",
                  "msg newpart\nwait", "msg add:gear\nwait", "msg accept\nwait", "msg backtohost\nwait",
                  # A photo to model from, which only the designer brings in.
                  "msg newdoc\nwait", "msg docrename\nmsg docname:Traced\nmsg doccommit",
                  f"msg image:{photo(tmp)}\nwait", "msg plane:xy\nmsg value:opacity=80\nmsg accept\nwait",
                  "msg assistants", "msg assistants:on"]:
        await command(block)

    config = json.loads(Path("crates/desktop-mcp/examples/client.json").read_text())
    server = config["mcpServers"]["hinagata"]
    assert server["command"] == "/absolute/path/to/hinagata-mcp"
    server["command"] = str(Path("target/debug/hinagata-mcp").absolute())
    params = StdioServerParameters(**server, env={"CADARA_MCP_DIR": str(tmp / "ipc")})
    async with stdio_client(params) as streams, ClientSession(*streams) as client:
        initialized = await client.initialize()
        assert "Preview is optional" in initialized.instructions
        tools = {t.name: t for t in (await client.list_tools()).tools}
        for tool in tools.values():
            Draft202012Validator.check_schema(tool.inputSchema)
        schemas = {name: Draft202012Validator(t.inputSchema) for name, t in tools.items()}
        editors = {}
        accepted, rejected = set(), set()
        grant = None

        async def call(tool, /, *, expect_error=False, **args):
            if tool not in ("status", "capabilities"):
                args["grant"] = grant
            if tool != "request_export" and "revision" in args and "request_id" not in args:
                args["request_id"] = str(uuid.uuid4())
            schemas[tool].validate(args)
            for op in args.get("operations", []):
                if op["op"] != "change_extrude":
                    editors[op["op"]].validate(op)
            result = await asyncio.wait_for(client.call_tool(tool, args), 20)
            assert bool(result.isError) == expect_error, (tool, result.content)
            if tool == "batch":
                for op in args["operations"]:
                    if "edit" in op:
                        (rejected if expect_error else accepted).add((op["op"], op["edit"]["action"]))
            if not expect_error and (tool in ("render", "render_sheet", "render_sketch")
                                     or args.get("section") == "image"):
                image, = [c for c in result.content if c.type == "image"]
                assert image.mimeType == "image/png" and "image_png" not in result.structuredContent["result"]
                png = base64.b64decode(image.data, validate=True)
                assert png.startswith(b"\x89PNG\r\n\x1a\n")
                for i, key in enumerate(("width_px", "height_px")):
                    assert int.from_bytes(png[16+4*i:20+4*i], "big") == result.structuredContent["result"][key]
            return result.structuredContent

        overview = await call("capabilities")
        assert set(overview["tools"]) == set(tools)
        actions = []
        for group in overview["groups"]:
            guide = await call("capabilities", guide=group)
            assert guide["steps"]
            if "operation_schema" in guide:
                schema = guide["operation_schema"]
                Draft202012Validator.check_schema(schema)
                expanded = inline_targets(schema)
                variants = expanded["properties"]["edit"]["oneOf"]
                for at, variant in enumerate(variants):
                    action = variant["properties"]["action"]["const"]
                    single = await call("capabilities", guide=group, action=action)
                    if {} in variant["properties"].values():
                        # A long guide only names the inputs of this action.
                        whole, = inline_targets(single["operation_schema"])[
                            "properties"]["edit"]["oneOf"]
                        assert whole["properties"].keys() == variant["properties"].keys()
                        assert whole["required"] == variant["required"]
                        variants[at] = whole
                        continue
                    expected = {**expanded, "properties": {**expanded["properties"], "edit": {
                        **expanded["properties"]["edit"], "oneOf": [variant]}}}
                    assert inline_targets(single["operation_schema"]) == expected
                editors[f"{group}_edit"] = Draft202012Validator(expanded)
            offset = 0
            while offset is not None:
                page = await call("capabilities", group=group, offset=offset)
                actions.extend(item for item in page["items"] if "tool" in item)
                if page["next_offset"] is not None:
                    assert page["next_offset"] == offset + overview["page_size"]
                offset = page["next_offset"]
        check_angle_schemas(editors, tools)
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
        if extra_workflow is not None:
            return await extra_workflow(call)

        # Match every advertised design route to actual successful client calls.
        exercised = {"stdio"}
        async def run_case(case, *args):
            seen = set()

            async def record(tool, /, **fields):
                result = await call(tool, **fields)
                if fields.get("expect_error"):
                    return result
                seen.add(tool)
                if tool == "inspect":
                    seen.add(f"{tool}.{fields['section']}")
                return result

            value = await case(record, *args)
            for action in actions:
                if action["test"] == case.__name__:
                    assert {action["tool"], action["inspection"]} <= seen, action["id"]
            exercised.add(case.__name__)
            return value

        plate, assembly, drawing, empty, workshop = await run_case(assembly_drawing)
        await run_case(literal_extrude, plate)
        await run_case(edit_batch, plate)
        box = await run_case(desktop_workflow)
        await run_case(assembly_workflow, plate, assembly, box)
        await run_case(assembly_tools_workflow, plate, workshop)
        await run_case(inline_part_workflow, workshop)
        await run_case(new_part_workflow, workshop)
        await run_case(drawing_workflow, drawing, plate)
        await run_case(nested_workflow, assembly, empty)
        await run_case(exact_geometry, box)
        await run_case(render_views, box)
        await run_case(part_commands, box)
        await run_case(part_tree_workflow, box)
        await run_case(material_workflow, box)
        await run_case(datum_workflow, box)
        await run_case(photo_workflow)
        await run_case(step_commands, box)
        await run_case(sketch_workflow, box)
        await run_case(profile_workflow, box)
        await run_case(curve_workflow, box)
        await run_case(rectangle_workflow)
        private_sketch = await run_case(round_profile_workflow)
        await run_case(selected_region_workflow)
        await run_case(slotted_plate_workflow)
        await run_case(sketch_modify_workflow)
        await run_case(spline_sweep_workflow)
        await run_case(pattern_workflow)
        case, private_drawing = await run_case(enclosure_workflow)
        own = await call("inspect", document=private_drawing, section="drawing")
        private_sheet, = [r["sheet"] for r in own["result"]["items"] if r["type"] == "sheet"]
        private_page = dict(document=private_drawing, sheet=private_sheet)
        await call("render_sheet", **private_page)
        await run_case(exploded_workflow, case, private_drawing)
        await run_case(branch_workflow, plate, box)
        await run_case(export_workflow, command, label, tmp, case, private_drawing)
        assert {a["test"] for a in actions} == exercised
        # These require a legacy joint or a repaired dimension.
        # Their successful paths use purpose-built Rust fixtures.
        special = {("assembly_edit", "solve_together"), ("drawing_edit", "confirm_dimension")}
        advertised = {(op, variant["properties"]["action"]["const"])
                      for op, validator in editors.items()
                      for variant in validator.schema["properties"]["edit"]["oneOf"]}
        assert special | {("sketch_edit", "keep")} <= rejected
        assert advertised == accepted | special, advertised - accepted - special
        print(f"Checked {len(actions)} supported or partial catalog entries. "
              f"{len(accepted)} editor actions succeeded, {len(special)} checked for refusal.")

    # A fresh View grant sees the original plate, never the Own branch's box.
    async with stdio_client(params) as streams, ClientSession(*streams) as viewer:
        await viewer.initialize()
        pending = (await viewer.call_tool("status", {})).structuredContent
        assert not pending["approved"]
        label = pending["label"]
        await command(f"msg assistants:select={label}=1")
        await command(f"msg assistants:view={label}")
        access = (await viewer.call_tool("status", {})).structuredContent
        assert access["role"] == "view" and access["branch"] != status["branch"]
        view = dict(grant=access["grant"], view={"eye": [1, -2, 3], "up": [0, 0, 1]},
                    section={"normal": [0, 0, 1], "offset_mm": 4})
        visible = await viewer.call_tool("render", dict(view, document=plate))
        assert not visible.isError and any(c.type == "image" for c in visible.content)
        public = dict(grant=access["grant"], document=plate)
        report = await viewer.call_tool("check_design", public)
        assert not report.isError
        profile, = report.structuredContent["result"]["sketches"]["items"]
        sketch = await viewer.call_tool("render_sketch", dict(public, sketch=profile["step"]))
        assert not sketch.isError and any(c.type == "image" for c in sketch.content)
        for tool, target in [("render_sketch", private_sketch),
                             ("check_design", {"document": private_sketch["document"]})]:
            denied = await viewer.call_tool(tool, dict(grant=access["grant"], **target))
            assert denied.isError and not any(c.type == "image" for c in denied.content)
            assert "result" not in denied.structuredContent
        read = await viewer.call_tool("inspect", dict(grant=access["grant"], document=drawing, section="drawing"))
        paper, = [r["sheet"] for r in read.structuredContent["result"]["items"] if r["type"] == "sheet"]
        picture = dict(grant=access["grant"], document=drawing, sheet=paper)
        shown = await viewer.call_tool("render_sheet", picture)
        assert not shown.isError and any(c.type == "image" for c in shown.content)
        hidden = await viewer.call_tool("render_sheet", dict(grant=access["grant"], **private_page))
        assert hidden.isError and not any(c.type == "image" for c in hidden.content)
        denied = await viewer.call_tool("create_box", dict(
            grant=access["grant"], revision=visible.structuredContent["revision"],
            request_id=str(uuid.uuid4()), name="Denied", width_mm=1, depth_mm=1, height_mm=1))
        assert denied.isError and denied.structuredContent["code"] == "read_only"
        private = await viewer.call_tool("render", dict(view, document=box))
        assert private.isError and not any(c.type == "image" for c in private.content)
        print("View rendered a section and sketch, refused a write and hid the private designs.")


if __name__ == "__main__":
    if sys.platform not in ("darwin", "linux"):
        raise SystemExit("Use a native Unix debug build with the isolated driver.")
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="cadara-client-") as directory:
        tmp = Path(directory)
        (tmp / "projects").mkdir()
        process = subprocess.Popen(
            ["target/debug/hinagata"],
            env={**os.environ, "CADARA_PROJECTS_DIR": str(tmp / "projects"),
                 "CADARA_BACKGROUND": "1", "CADARA_DEBUG_DRIVER": str(tmp / "driver"),
                 "CADARA_MCP_DIR": str(tmp / "ipc")},
        )
        try:
            asyncio.run(exercise(tmp, process))
        finally:
            process.terminate()
            process.wait()
