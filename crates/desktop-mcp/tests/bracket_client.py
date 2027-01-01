"""Model and resize a mounting plate through the desktop SDK in a scratch project.

From the repository root with debug builds of hinagata and hinagata-mcp, run
uv run --python 3.14 --no-project --with mcp==1.26.0 --with tiktoken python crates/desktop-mcp/tests/bracket_client.py
"""

import asyncio
import math
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from desktop_client import exercise
from efficient_client import Cost, op


async def batch(call, read, *operations):
    done = await call("batch", revision=read["revision"], operations=list(operations),
                      detail="compact")
    result = done["result"]
    assert not result["diagnostics"], result["diagnostics"]
    return result


async def build(call, doc, drawing):
    sizes = dict(width=96, height=56, thickness=5, inset=10, clearance=6.6, bore=24)
    start = await call("documents", detail="revision")
    built = await batch(
        call, start,
        *(op("part", doc, "add_parameter", key, name=key, expression=f"{value} mm")
          for key, value in sizes.items()),
        op("sketch", doc, "create", "outline", name="Plate outline", plane="xy"),
        op("sketch", doc, "rectangle", sketch={"ref": "outline"}, anchor="center",
           xy_mm=[0, 0], width_mm="width", height_mm="height"),
        op("part", doc, "extrude", "blank", name="Plate", mode="new_body",
           sketch={"ref": "outline"}, depth_mm=5),
        op("part", doc, "expression", step={"ref": "blank"}, field="depth",
           unit="mm", expression="thickness"),
        op("sketch", doc, "create", "pattern", name="Hole layout", plane="xy"),
        op("sketch", doc, "rectangle", sketch={"ref": "pattern"}, anchor="center",
           xy_mm=[0, 0], width_mm="width - 2 * inset", height_mm="height - 2 * inset"),
    )
    ids = {key: obj["id"] for key, obj in built["aliases"].items()}
    guide = built["operations"][-1]
    edges = await call("geometry", document=doc, query="edges", detail="compact")
    page = edges["result"]
    picks = [page["selection_base"] | item["selection"] for item in page["items"]
             if math.isclose(item["centroid_mm"][2], 2.5)]
    assert len(picks) == 4 and page["next_offset"] is None

    def layout(action, alias=None, **fields):
        return op("sketch", doc, action, alias, sketch=ids["pattern"], **fields)

    def diameter(circle, parameter, radius):
        alias = parameter + "_size"
        return [
            layout("constrain", alias, relation=dict(kind="radius", entity={"ref": circle},
                                                     radius_mm=radius)),
            # Circle relations take a radius. Expressions use the displayed diameter.
            layout("expression", constraint={"ref": alias}, unit="mm", expression=parameter),
        ]

    done = await batch(
        call, edges,
        op("part", doc, "fillet", name="Round corners", edges=picks, radius_mm=4),
        *(layout("construction", entity=line, construction=True) for line in guide["lines"]),
        *(layout("circle", f"hole{i}", center=point, radius_mm=3.3)
          for i, point in enumerate(guide["corners"])),
        *diameter("hole0", "clearance", 3.3),
        *(layout("constrain", relation=dict(kind="equal_radius", a={"ref": "hole0"},
                                           b={"ref": f"hole{i}"})) for i in range(1, 4)),
        layout("circle", "center", center=guide["object"], radius_mm=12),
        *diameter("center", "bore", 12),
        op("part", doc, "extrude", "cut", name="Through holes", mode="subtract",
           sketch=ids["pattern"], depth_mm=6),
        op("part", doc, "expression", step={"ref": "cut"}, field="depth",
           unit="mm", expression="thickness + 1 mm"),
        op("drawing", drawing, "start_sheet", "paper", source_document=doc, direction="top"),
        op("drawing", drawing, "set_sheet", sheet={"ref": "paper"}, scale=[1, 1]),
    )
    return ids, done["operations"][-2]


async def check_sketch(call, doc, step, expected):
    sketch = (await call("sketch", document=doc, sketch=step, detail="compact"))["result"]
    assert sketch["resolved"] and sketch["next_offset"] is None
    solver = sketch["solver"]
    assert solver["status"] == "converged" and solver["state"] == "fully_constrained"
    quality = sketch["diagnostics"]
    assert solver["dof"] == quality["dof_without_fixes"] == 0
    for field in ("anchors", "fix_constraints", "conflicts", "free_points", "free_entities"):
        assert quality[field]["count"] == 0, (field, quality[field])
    assert quality["driving_dimensions"] == quality["formula_dimensions"] == len(expected)
    dimensions = {r["expression"]: r for r in sketch["items"] if "expression" in r}
    assert dimensions.keys() == expected.keys()
    for expr, value in expected.items():
        dim = dimensions[expr]
        assert dim["unit"] == "mm" and not dim["driven"] and math.isclose(dim["value"], value)
    return sketch["items"]


async def check_part(call, doc, ids, width):
    await check_sketch(call, doc, ids["outline"], {"width": width, "height": 56})
    layout = await check_sketch(call, doc, ids["pattern"], {
        "width - 2 * inset": width - 20, "height - 2 * inset": 36,
        "clearance": 6.6, "bore": 24,
    })
    assert sum(r.get("relation") == "equal_radius" for r in layout) == 3
    assert sum(r.get("diameter") is True for r in layout) == 2
    assert all(r["construction"] for r in layout if r.get("curve", {}).get("kind") == "line")

    read = await call("inspect", document=doc, section="geometry", detail="compact")
    solid, = read["result"]["items"]
    assert solid["bodies"] == 1 and solid["issue_count"] == 0
    removed = (4 - math.pi) * 4**2 + math.pi * (4 * 3.3**2 + 12**2)
    assert math.isclose(solid["volume_mm3"], (width * 56 - removed) * 5, rel_tol=1e-7)
    assert math.dist(solid["centroid_mm"], (0, 0, 2.5)) < 1e-6

    # Check the final through holes independently of their sketch dimensions.
    faces = (await call("geometry", document=doc, query="faces", detail="compact"))["result"]
    assert faces["next_offset"] is None
    cylinders = [r for r in faces["items"] if r["geometry"]["type"] == "cylinder"]
    assert len(cylinders) == 9  # Four rounded corners and five bores.
    x = width / 2 - 10
    centers = [(u, v, 3.3) for u in (-x, x) for v in (-18, 18)]
    for u, v, radius in [*centers, (0, 0, 12)]:
        wall, = [f for f in cylinders if math.dist(f["centroid_mm"], (u, v, 2.5)) < 1e-6]
        assert math.isclose(wall["geometry"]["radius_mm"], radius)
        assert math.isclose(wall["area_mm2"], 2 * math.pi * radius * 5)
    print(f'{width} mm plate, {solid["volume_mm3"]:.3f} mm³, pitch {width - 20} x 36 mm. '
          "Both sketches have 0 DOF without fixes.")
    return await call("render", document=doc, view="isometric", width_px=800, height_px=520)


async def dimension(call, drawing, top):
    items = await call("drawing_items", document=drawing, detail="compact")
    page = items["result"]
    assert page["next_offset"] is None
    circles = [r for r in page["items"] if r["name"] == "Circle"]
    bore, = [r for r in circles if math.isclose(r["bounds_mm"][1][0] - r["bounds_mm"][0][0], 24)]
    _, tl, br, tr = sorted((r for r in circles if r != bore), key=lambda r: r["bounds_mm"][0])
    edges = [r for r in page["items"] if r["name"] == "Straight edge"]
    left = min(edges, key=lambda r: r["bounds_mm"][0][0])
    bottom = min(edges, key=lambda r: r["bounds_mm"][0][1])
    corner = min((r for r in page["items"] if r["name"] == "Arc"), key=lambda r: r["bounds_mm"][0])

    def draw(action, alias=None, **fields):
        return op("drawing", drawing, action, alias, sheet=top["sheet"], **fields)

    def label(kind, at, *features):
        picks = [page["selection_base"] | r["selection"] for r in features]
        return draw("add_dimension", view=top["view"], picks=picks, kind=kind, at_mm=at)

    # Paper coordinates in mm on a landscape A4 sheet at 1:1, including room to widen.
    await batch(
        call, items,
        label("diameter", [182, 106], bore),
        label("diameter", [222, 164], tr),
        label("radius", [87, 72], corner),
        label("aligned", [154, 156], tl, tr),
        label("aligned", [214, 116], br, tr),
        label("aligned", [98, 156], left, tl),
        label("aligned", [214, 80], bottom, br),
        draw("add_dimension", view=top["view"], picks={"overall": "width"}, at_mm=[154, 68]),
        draw("add_dimension", view=top["view"], picks={"overall": "height"}, at_mm=[80, 116]),
        draw("add_side", "side", parent=top["view"], side="right", gap_mm=40),
        draw("add_dimension", view={"ref": "side"}, picks={"overall": "width"}),
    )


async def check_drawing(call, drawing, top, width):
    read = await call("inspect", document=drawing, section="drawing", detail="compact")
    rows = read["result"]["items"]
    assert read["result"]["next_offset"] is None
    views = [r for r in rows if r["type"] == "view"]
    assert len(views) == 2 and all(r["status"] == "projected" for r in views)
    side, = [r for r in views if r.get("parent") == top["view"]]
    marks = [r for r in rows if r["type"] == "dimension"]
    assert all(r["collision"] is None for r in views + marks)
    assert all(r["trust"] == "sure" and r["export"] == "included" for r in marks)
    actual = sorted((r["view"], r["kind"], round(r["value_mm"], 6)) for r in marks)
    expected = [(top["view"], "aligned", size) for size in (10, 10, 36, 56, width - 20, width)]
    expected += [(top["view"], "diameter", size) for size in (6.6, 24)]
    expected += [(top["view"], "radius", 4), (side["view"], "aligned", 5)]
    assert actual == sorted(expected), actual
    image = await call("render_sheet", document=drawing, sheet=top["sheet"],
                       width_px=1200, height_px=850)
    assert image["revision"] == read["revision"] and image["result"]["sheet"] == top["sheet"]
    return read


async def bracket_workflow(client):
    design, resize, checks = Cost(), Cost(), Cost()
    call = design.track(client)

    async def create(kind, name):
        docs = await call("documents", detail="revision")
        created = await call("create_document", revision=docs["revision"], kind=kind, name=name)
        return created["result"]["document"]

    doc = await create("part", "Motor mount")
    drawing = await create("drawing", "Mount drawing")
    ids, top = await build(call, doc, drawing)
    await dimension(call, drawing, top)

    check = checks.track(client)
    await check_part(check, doc, ids, 96)
    before = await check_drawing(check, drawing, top, 96)
    await resize.track(client)("change_parameter", document=doc, revision=before["revision"],
                               parameter=ids["width"], unit="mm", value=120)
    await check_part(check, doc, ids, 120)
    await check_drawing(check, drawing, top, 120)

    print("Ten trusted drawing dimensions before and after the resize, including pitch and offsets.")
    print("o200k_base tokens for compact JSON params and one structured reply per call.")
    print("Excludes setup, discovery, approval, image bytes, duplicate text and transport.")
    print("Workflow         Calls    Input    Reply    Total")
    design.report("Model and sheet")
    resize.report("Resize only")
    checks.report("Both checks")


if __name__ == "__main__":
    if sys.platform not in ("darwin", "linux"):
        raise SystemExit("Use a native Unix debug build with the isolated driver.")
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="cadara-mount-") as directory:
        tmp = Path(directory)
        (tmp / "projects").mkdir()
        app = subprocess.Popen(
            ["target/debug/hinagata"], stdout=sys.stderr,
            env={**os.environ, "CADARA_PROJECTS_DIR": str(tmp / "projects"),
                 "CADARA_BACKGROUND": "1", "CADARA_DEBUG_DRIVER": str(tmp / "driver"),
                 "CADARA_MCP_DIR": str(tmp / "ipc")},
        )
        try:
            asyncio.run(exercise(tmp, app, extra_workflow=bracket_workflow))
        finally:
            app.terminate()
            app.wait()
