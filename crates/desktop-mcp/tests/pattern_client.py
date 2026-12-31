"""Pattern checks run by the official desktop client with its current grant."""

import math


async def pattern_workflow(call):
    """Build a fixture plate with four locating pins and a four-hole bolt circle."""
    docs = await call("documents", detail="revision")
    created = await call("create_document", revision=docs["revision"], kind="part",
                         name="Fixture plate")
    doc = created["result"]["document"]

    def op(group, action, alias=None, **fields):
        item = dict(op=group + "_edit", document=doc, edit=dict(action=action, **fields))
        if alias:
            item["as"] = alias
        return item

    async def inspect(section):
        return await call("inspect", document=doc, section=section)

    async def geometry(query):
        page = (await call("geometry", document=doc, query=query))["result"]
        assert page["next_offset"] is None
        return page["items"]

    operations = [
        op("sketch", "create", "outline", name="Plate outline", plane="xy"),
        op("sketch", "rectangle", sketch={"ref": "outline"}, anchor="center",
           xy_mm=[0, 0], width_mm=80, height_mm=60),
        op("part", "extrude", "plate", name="Plate", mode="new_body",
           sketch={"ref": "outline"}, depth_mm=6),
        op("part", "through_hole", "bore", name="Bolt hole", plane="xy",
           centers_mm=[[18, 0]], diameter_mm=6),
        op("part", "circular_pattern", "ring", name="Bolt circle", source="feature",
           step={"ref": "bore"}, axis="z", count=4, angle_deg=360),
        op("sketch", "create", "profile", name="Pin profile", plane="xy", offset_mm=6),
        op("sketch", "round_profile", sketch={"ref": "profile"}, x_mm=-30, y_mm=24, radius_mm=2),
        op("part", "extrude", "pin", name="Locating pin", mode="new_body",
           sketch={"ref": "profile"}, depth_mm=8),
        op("part", "linear_pattern", "row", name="Pin row", source="body",
           step={"ref": "pin"}, axis="x", count=3, spacing_mm=20),
        op("part", "mirror", "end", name="Last pin", source="body", step={"ref": "pin"}, plane="yz"),
    ]
    start = await inspect("steps")
    for preview in (True, False):
        reply = await call("batch", revision=start["revision"], operations=operations, preview=preview)
        result = reply["result"]
        assert result["preview"] == preview and not result["diagnostics"], result["diagnostics"]
        assert result["affected_documents"] == [doc]
        for edit, change in zip(operations, result["operations"], strict=True):
            if "as" in edit:
                key = "sketch" if edit["op"] == "sketch_edit" else "object"
                assert result["aliases"][edit["as"]] == {"document": doc, "id": change[key]}
        if preview:
            fresh = await inspect("steps")
            assert fresh["revision"] == start["revision"] and fresh["result"] == start["result"]

    ids = {key: obj["id"] for key, obj in result["aliases"].items()}
    built = await inspect("steps")
    steps = built["result"]["items"]
    assert [(s["step"], s["kind"]) for s in steps] == [
        (ids["outline"], "Sketch"), (ids["plate"], "Extrude"), (ids["bore"], "Hole"),
        (ids["ring"], "Pattern"), (ids["profile"], "Sketch"), (ids["pin"], "Extrude"),
        (ids["row"], "Pattern"), (ids["end"], "Pattern")]
    dimensions = {s["step"]: {d["field"]: (d["value"], d["field_unit"]) for d in s["dimensions"]}
                  for s in steps if s["kind"] == "Pattern"}
    assert dimensions == {
        ids["ring"]: {"count": (4, "count"), "angle": (360, "deg")},
        ids["row"]: {"count": (3, "count"), "spacing": (20, "mm")},
        ids["end"]: {},
    }
    inputs = await geometry("dependencies")
    assert {(r["consumer"], r["input"]) for r in inputs if r["consumer"] in dimensions} == {
        (ids["ring"], ids["bore"]), (ids["row"], ids["pin"]), (ids["end"], ids["pin"])}

    async def verify(diameter):
        solid, = (await inspect("geometry"))["result"]["items"]
        plate = (80 * 60 - 4 * math.pi * (diameter / 2)**2) * 6
        pins = 4 * math.pi * 2**2 * 8
        assert solid["bodies"] == 5 and not solid["issue_count"]
        assert math.dist(solid["bounds"]["size_mm"], [80, 60, 14]) < 1e-5
        assert math.isclose(solid["volume_mm3"], plate + pins, rel_tol=1e-7), solid
        bodies = await geometry("bodies")
        assert all(not b["split_piece"] for b in bodies)
        assert sorted(b["step"] for b in bodies) == sorted(
            ids[key] for key in ("plate", "pin", "row", "row", "end"))
        walls = [f for f in await geometry("faces") if f["geometry"]["type"] == "cylinder"]
        assert len(walls) == 8

        def wall(center, radius, height, step, body):
            face, = [f for f in walls if math.dist(f["centroid_mm"], center) < 1e-6]
            assert face["step"] == ids[step] and face["body_step"] == ids[body], face
            assert math.isclose(face["geometry"]["radius_mm"], radius)
            assert math.isclose(face["area_mm2"], 2 * math.pi * radius * height, rel_tol=1e-7)

        for x, y in [(18, 0), (0, 18), (-18, 0), (0, -18)]:
            wall([x, y, 3], diameter / 2, 6, "bore" if x == 18 else "ring", "plate")
        for x, creator in [(-30, "pin"), (-10, "row"), (10, "row"), (30, "end")]:
            wall([x, 24, 10], 2, 8, creator, creator)

    await verify(6)
    resize = op("part", "number", step=ids["bore"], field="diameter", unit="mm", value=4)
    # A rejected second edit must also roll back the valid resize of all four holes.
    for source, target, plane, code in [
        ("body", {"ref": "pin"}, "yz", "invalid"),  # Aliases expire with their batch.
        ("body", ids["bore"], "yz", "stale"),       # A cut created no body.
        ("body", ids["row"], "yz", "design"),       # This step made two bodies.
        ("feature", ids["ring"], "xz", "invalid"),  # A pattern cannot be the source feature.
        ("feature", ids["bore"], "xz", "design"),   # The bore mirrors onto itself.
    ]:
        mirror = op("part", "mirror", name="Extra copy", source=source, step=target, plane=plane)
        refused = await call("batch", revision=built["revision"], operations=[resize, mirror],
                             expect_error=True)
        assert (refused["code"], refused["operation_index"]) == (code, 1), refused
        fresh = await inspect("steps")
        assert fresh["revision"] == built["revision"] and fresh["result"] == built["result"]

    await call("batch", revision=built["revision"], operations=[resize])
    await verify(4)
    print("pattern_workflow passed. Checked four separate pins and resized all four bolt holes.")
