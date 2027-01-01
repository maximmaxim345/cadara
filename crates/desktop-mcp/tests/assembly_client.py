"""Assembly checks run by the official desktop client with its current grant."""

import math


async def assembly_tools_workflow(call, plate, workshop):
    """Work on the designer's gear and edge joint, hang a door and fill the holes of a plate."""
    def op(action, alias=None, document=workshop, **fields):
        item = dict(op="assembly_edit", document=document, edit=dict(action=action, **fields))
        if alias:
            item["as"] = alias
        return item

    async def read():
        page = await call("inspect", document=workshop, section="assembly")
        rows = page["result"]["items"]
        while (offset := page["result"]["next_offset"]) is not None:
            page = await call("inspect", document=workshop, section="assembly", offset=offset)
            rows += page["result"]["items"]
        return page, rows

    async def batch(page, *operations):
        reply = await call("batch", revision=page["revision"], operations=list(operations))
        return reply["result"]["operations"]

    async def run(*operations):
        return await batch(await call("documents"), *operations)

    async def one(*operations):
        return (await run(*operations))[-1]

    async def row(key, value):
        found, = [r for r in (await read())[1] if r.get(key) == value]
        return found

    async def create(kind, name):
        revision = (await call("documents"))["revision"]
        made = await call("create_document", revision=revision, kind=kind, name=name)
        return made["result"]["document"]

    still = dict(rotation_deg=[0, 0, 0])
    _, rows = await read()
    base, = [r["instance"] for r in rows if r.get("source_document") == plate and r["grounded"]]
    seat, = [r for r in rows if "joint" in r]
    gear, = [r for r in rows if "instance" in r and "inline_part" in r]
    assert seat["first"]["kind"] == "edge_midpoint", seat

    # The snap of an edge lies on one of the two faces along it.
    async def turned():
        return (await row("joint", seat["joint"]))["first"]["frame"]["rotation_deg"]

    first = await turned()
    await run(op("other_face", joint=seat["joint"], side="first"))
    assert math.dist(await turned(), first) > 1
    await run(op("other_face", joint=seat["joint"], side="first"))
    assert math.dist(await turned(), first) < 1e-6

    # A second gear of the same part turns on a plate 60 mm away, 20 mm too far.
    inline = gear["inline_part"]
    named = await one(op("rename_inline", inline_part=inline, name="Pinion"))
    assert named["inline_part"] == {"inline_part": inline, "name": "Pinion", "placements": 1}
    stand, wheel, ratio = {"ref": "stand"}, {"ref": "wheel"}, {"ref": "ratio"}
    revolute = dict(kind="revolute", axis="z", flip=False)
    made = await run(
        op("insert", "stand", source_document=plate, translation_mm=[60, 0, 0], **still),
        op("ground", instance=stand, grounded=True),
        op("place_inline", "wheel", inline_part=inline, translation_mm=[60, 0, 0], **still),
        op("create_joint", "drive", first=gear["instance"], second=base, **revolute),
        op("create_joint", "driven", first=wheel, second=stand, **revolute),
        op("create_link", "ratio", reversed=False,
           sides=[dict(joint={"ref": name}, field="angle_deg", per=1) for name in ("drive", "driven")]),
        op("edit_link", link=ratio, side="second", per=2.5),
    )
    link = made[-1]["motion_link"]
    assert [side["per"] for side in link["sides"]] == [1, 2.5]
    assert link["gears"]["teeth"] == [20, 20] and link["gears"]["ratio"] == "typed"
    misfit = link["gears"]["misfit"]
    assert misfit["kind"] == "distance" and math.isclose(misfit["distance_mm"], 60), misfit
    assert math.isclose(misfit["needed_mm"], 40)
    fixed = made[0]["id"]
    meshed = (await one(
        op("ground", instance=fixed, grounded=False),
        op("move", instance=fixed, translation_mm=[misfit["needed_mm"], 0, 0], **still),
        op("ground", instance=fixed, grounded=True),
        op("use_teeth", link=link["link"]),
        op("interlock_teeth", link=link["link"]),
    ))["motion_link"]
    assert [side["per"] for side in meshed["sides"]] == [20, 20]
    assert meshed["gears"]["ratio"] == "from_teeth" and meshed["gears"]["misfit"] is None
    assert meshed["gears"]["interlocked"]
    assert (await row("link", link["link"]))["gears"] == meshed["gears"]

    # One placement of a door swings while its document stays closed.
    door = await create("assembly", "Door")
    hinge = (await one(
        op("insert", "frame", door, source_document=plate, translation_mm=[0, 0, 0], **still),
        op("insert", "leaf", door, source_document=plate, translation_mm=[0, 90, 0], **still),
        op("create_joint", "hinge", door, first={"ref": "leaf"}, second={"ref": "frame"}, **revolute),
    ))["id"]
    swing = dict(joint=hinge, field="angle_deg")
    hung = await run(
        op("insert", "door", source_document=door, translation_mm=[0, 200, 0], **still),
        op("set_flexible", instance={"ref": "door"}, flexible=True),
        op("set_position", instance={"ref": "door"}, value=30, **swing),
    )
    door_id = hung[0]["id"]
    assert hung[1]["flexible"] is True
    angle, = hung[2]["position"]["numbers"]
    assert angle["document"] == 0 and angle["set"] == 30
    assert math.isclose(angle["reached"], 30, abs_tol=1e-6)
    assert (await row("position_of", door_id))["numbers"] == [angle]
    angle, = (await one(op("reset_position", instance=door_id, **swing)))["position"]["numbers"]
    assert angle["set"] is None and math.isclose(angle["reached"], 0, abs_tol=1e-6)
    assert (await one(op("set_flexible", instance=door_id, flexible=False)))["flexible"] is False
    assert not any("position_of" in r for r in (await read())[1])

    # A pin in one hole of the plate fills the other three.
    pin = await create("part", "Pin")
    profile = {"ref": "profile"}
    await run(
        dict(op="sketch_edit", document=pin, edit=dict(action="create", name="Profile", plane="xy"),
             **{"as": "profile"}),
        dict(op="sketch_edit", document=pin, edit=dict(
            action="round_profile", sketch=profile, x_mm=0, y_mm=0, radius_mm=3)),
        dict(op="part_edit", document=pin, edit=dict(
            action="extrude", sketch=profile, name="Pin", mode="new_body", depth_mm=12)),
    )
    held, loose = [r["id"] for r in await run(
        op("insert", source_document=pin, translation_mm=[0, -60, 0], **still),
        op("insert", source_document=pin, translation_mm=[0, -80, 0], **still))]
    faces = await call("geometry", document=workshop, query="faces", path=[held])
    foot = min(faces["result"]["items"], key=lambda f: f["centroid_mm"][2])
    edges = await call("geometry", document=workshop, query="edges", path=[base],
                       snapshot=faces["snapshot"])
    rim = next(e for e in edges["result"]["items"] if e["geometry"]["type"] == "circle")
    joined = await batch(
        edges,
        op("create_joint", first=held, second=base, kind="rigid", axis="z", flip=False,
           picks=[foot["selection"], rim["selection"]]))
    assert not joined[0]["joints"][0]["error"], joined
    filled = (await one(op("fill_holes", items=[held])))["pattern"]
    assert filled["kind"] == "holes" and filled["copies"] == 3 and not filled["error"], filled
    taken = filled["copy_ids"][0]
    own = (await one(op("take_out_copy", pattern=filled["pattern"], copy=taken)))["own_parts"]
    assert own["instances"] == [taken] and len(own["joints"]) == 1
    left = await row("pattern", filled["pattern"])
    assert (left["copies"], left["left_out"]) == (2, 1)

    # The loose pin in a row, which becomes a circle, loses a place and gets it back.
    pins = [r["pattern"] for r in await run(
        op("create_linear_pattern", "row", items=[loose], axis="x", count=3, spacing_mm=10),
        op("edit_pattern", pattern={"ref": "row"}, count=4, spacing_mm=12),
        op("flip_pattern", pattern={"ref": "row"}),
        op("rename_pattern", pattern={"ref": "row"}, name="Spare pins"),
    )]
    line, spare = pins[0]["pattern"], pins[-1]
    assert (spare["name"], spare["count"], spare["spacing_mm"]) == ("Spare pins", 4, 12)
    places = [r["solved"]["translation_mm"][0] for r in (await read())[1]
              if r.get("copy_pattern") == line]
    assert [round(x) for x in sorted(places)] == [-36, -24, -12], places
    gone = (await one(op("leave_out_copies", pattern=line, copies=spare["copy_ids"][:1])))["pattern"]
    assert (gone["copies"], gone["left_out"]) == (2, 1)
    back = (await one(op("restore_copies", pattern=line)))["pattern"]
    assert (back["copies"], back["left_out"]) == (3, 0)
    ring = (await one(op("change_pattern_kind", pattern=line, kind="circular")))["pattern"]
    assert ring["kind"] == "circular" and ring["copies"] == ring["count"] - 1
    own = (await one(op("break_up_pattern", pattern=line)))["own_parts"]
    assert len(own["instances"]) == ring["copies"]
    around = (await one(op("create_circular_pattern", items=[loose], axis="z", count=3,
                           angle_deg=360)))["pattern"]
    assert around["copies"] == 2 and not around["error"]
    await run(op("remove_pattern", pattern=around["pattern"]))
    kinds = [r["kind"] for r in (await read())[1] if "pattern" in r]
    assert kinds == ["holes"], kinds

    # The app takes the assembly apart, and a copy of that view changes on its own.
    page = await call("documents")
    suggest = op("suggest_explosion", name="Apart")
    refused = await call("batch", revision=page["revision"], operations=[suggest], expect_error=True)
    assert refused["code"] == "design" and "fills a hole" in refused["error"], refused
    apart = await one(op("remove_pattern", pattern=filled["pattern"]), suggest)
    assert apart["step_count"] == len(apart["step_ids"]) > 0
    copy = await one(op("duplicate_explosion", explosion=apart["explosion"]))
    assert copy["step_count"] == apart["step_count"] and copy["name"] != "Apart"
    assert not set(copy["step_ids"]) & set(apart["step_ids"])
    view = copy["explosion"]
    moved = await run(
        op("add_step", "last", explosion=view, instances=[loose], translation_mm=[0, -20, 0]),
        op("reorder_step", explosion=view, step={"ref": "last"}, before=copy["step_ids"][0]))
    assert moved[-1]["step_ids"] == [moved[0]["step"], *copy["step_ids"]]
    steps = [r["step"] for r in (await read())[1] if r.get("explosion") == apart["explosion"] and "step" in r]
    assert steps == apart["step_ids"]
    print("assembly_tools_workflow passed. Meshed two gears, swung a door, filled three holes and took the assembly apart.")


async def inline_part_workflow(call, workshop):
    """Give the gear modeled in the workshop a hub that follows a parameter of the workshop."""
    async def rows(section, **fields):
        page = await call("inspect", document=workshop, section=section, **fields)
        items = page["result"]["items"]
        while (offset := page["result"]["next_offset"]) is not None:
            page = await call("inspect", document=workshop, section=section, offset=offset, **fields)
            items += page["result"]["items"]
        return items

    placed = [r for r in await rows("assembly") if "instance" in r and "inline_part" in r]
    inline, = {r["inline_part"] for r in placed}
    assert len(placed) == 2

    def around(action, alias=None, **fields):
        item = dict(op="assembly_edit", document=workshop, edit=dict(action=action, **fields))
        return item | ({"as": alias} if alias else {})

    def model(op, action, alias=None, **fields):
        return around(action, alias, **fields) | dict(op=op, inline_part=inline)

    revision = (await call("documents"))["revision"]

    async def run(*operations, **fields):
        nonlocal revision
        reply = await call("batch", revision=revision, operations=list(operations), **fields)
        if fields.get("expect_error"):
            return reply
        revision = reply["revision"]
        return reply["result"]["operations"]

    async def top():
        """The faces of the gear, and how high the highest of them lies."""
        page = await call("geometry", document=workshop, inline_part=inline, query="faces")
        faces = page["result"]["items"]
        while (offset := page["result"]["next_offset"]) is not None:
            page = await call("geometry", document=workshop, inline_part=inline, query="faces",
                              snapshot=page["snapshot"], offset=offset)
            faces += page["result"]["items"]
        highest = max(faces, key=lambda f: f["centroid_mm"][2])
        return page, highest, highest["centroid_mm"][2]

    flat = (await top())[2]
    hub = {"ref": "hub"}
    made = await run(
        around("add_parameter", "height", name="hub_height", expression="25 mm"),
        model("sketch_edit", "create", "hub", name="Hub", plane="xy"),
        model("sketch_edit", "round_profile", sketch=hub, x_mm=0, y_mm=0, radius_mm=4),
        model("part_edit", "extrude", "boss", sketch=hub, name="Hub", mode="add", depth_mm=20),
        model("part_edit", "expression", step={"ref": "boss"}, field="depth", unit="mm",
              expression="hub_height"),
    )
    height = made[0]["id"]
    assert [r["placements"] for r in made[1:]] == [2] * 4, made
    steps = await rows("steps", inline_part=inline)
    assert [s["name"] for s in steps[-2:]] == ["Hub", "Hub"], steps
    parameter, = [r for r in await rows("parameters", inline_part=inline)
                  if r["name"] == "hub_height"]
    assert parameter["of_assembly"] and parameter["value"] == 25
    high = (await top())[2]
    assert math.isclose(high, 25, abs_tol=1e-6) and high > flat, (flat, high)

    # The name belongs to the workshop, and another edit of it puts picks in the gear out of date.
    taken = await run(model("part_edit", "add_parameter", name="hub_height", expression="1 mm"),
                      expect_error=True)
    assert taken["code"] == "design" and '"hub_height"' in taken["error"], taken
    page, face, _ = await top()
    assert page["revision"] == revision
    lower = around("edit_parameter", parameter=height, expression="24 mm")
    shell = model("part_edit", "offset_face", name="Trim", faces=[face["selection"]], offset_mm=-1)
    late = await call("batch", revision=page["revision"], operations=[lower, shell],
                      expect_error=True)
    assert "again after the assembly edit" in late["error"], late
    await call("batch", revision=page["revision"], operations=[shell, lower])
    assert math.isclose((await top())[2], 23, abs_tol=1e-6)
    print("inline_part_workflow passed. Gave a gear inside an assembly a hub that follows it.")


async def new_part_workflow(call, workshop):
    """Make a pin in the workshop, as high as one of its parameters, and place it twice."""
    def around(action, alias=None, **fields):
        item = dict(op="assembly_edit", document=workshop, edit=dict(action=action, **fields))
        return item | ({"as": alias} if alias else {})

    def model(op, action, alias=None, **fields):
        return around(action, alias, **fields) | dict(op=op, inline_part={"ref": "pin"})

    still = dict(rotation_deg=[0, 0, 0])
    outline, body = {"ref": "outline"}, {"ref": "body"}
    page = await call("documents")
    reply = await call("batch", revision=page["revision"], operations=[
        around("create_inline", "pin", name="Pin", translation_mm=[0, 200, 0], **still),
        model("sketch_edit", "create", "outline", name="Outline", plane="xy"),
        model("sketch_edit", "round_profile", sketch=outline, x_mm=0, y_mm=0, radius_mm=2),
        model("part_edit", "extrude", "body", sketch=outline, name="Body", mode="new_body",
              depth_mm=5),
        model("part_edit", "expression", step=body, field="depth", unit="mm",
              expression="hub_height / 2"),
        around("place_inline", "second", inline_part={"ref": "pin"},
               translation_mm=[20, 200, 0], **still),
    ])
    made = reply["result"]["operations"]
    pin, first = made[0]["id"], made[0]["inline_part"]["instance"]
    page = await call("inspect", document=workshop, section="geometry", inline_part=pin)
    size, = page["result"]["items"]
    assert math.isclose(size["volume_mm3"], math.pi * 4 * 12, rel_tol=1e-6), size
    # Its first placement goes by the ID in the result.
    moved = around("move", instance=first, translation_mm=[0, 220, 0], **still)
    await call("batch", revision=page["revision"], operations=[moved])
    page = await call("inspect", document=workshop, section="assembly")
    rows = page["result"]["items"]
    while (offset := page["result"]["next_offset"]) is not None:
        page = await call("inspect", document=workshop, section="assembly", offset=offset)
        rows += page["result"]["items"]
    placed = {r["instance"] for r in rows if r.get("inline_part") == pin and "instance" in r}
    assert placed == {first, made[-1]["id"]}, rows
    print("new_part_workflow passed. Made a pin inside an assembly and placed it twice.")
