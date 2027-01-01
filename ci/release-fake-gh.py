"""A stand-in for `gh api` that keeps releases and workflow runs in a JSON file.

ci/release-rehearsal.sh puts it on PATH as `gh`. FAKE_GH_STATE names the JSON file and
FAKE_GH_LOG gets one line per request that changes something. Faults to rehearse:
FAKE_GH_FAIL_UPLOAD names an asset whose upload breaks off and leaves the asset in the state
`starter`, as GitHub does. FAKE_GH_CORRUPT_UPLOAD names an asset that is stored with other bytes.
FAKE_GH_STRAY_ASSET names an asset that appears beside SHA256SUMS when that is uploaded.
FAKE_GH_FAIL_PUBLISH makes the request that turns a draft public fail.
The key `lag` of the state hides the release with its `tag` from as many answers as it counts for
`list` and `latest`, since GitHub may show a new release a moment late.
FAKE_GH_FAIL makes every request whose method and path start with it fail, as `GET releases`.
"""

import hashlib
import json
import os
import subprocess
import sys
from urllib.parse import parse_qs, urlparse


def fail(status, message):
    # The real one prints the answer of GitHub where the result goes otherwise.
    print(json.dumps({"message": message, "status": str(status)}), end="")
    print(f"gh: {message} (HTTP {status})", file=sys.stderr)
    sys.exit(1)


def parse(argv):
    if not argv or argv[0] != "api":
        fail(400, f"only `gh api` is faked, not {argv}")
    args = {"method": None, "fields": {}, "input": None, "jq": None, "headers": []}
    rest = argv[1:]
    endpoint = None
    i = 0
    while i < len(rest):
        arg = rest[i]
        if arg in ("-X", "--method"):
            args["method"] = rest[i + 1]
            i += 2
        elif arg in ("-f", "--raw-field", "-F", "--field"):
            key, _, value = rest[i + 1].partition("=")
            args["fields"][key] = value
            i += 2
        elif arg == "--input":
            args["input"] = rest[i + 1]
            i += 2
        elif arg == "--jq":
            args["jq"] = rest[i + 1]
            i += 2
        elif arg in ("-H", "--header"):
            args["headers"].append(rest[i + 1])
            i += 2
        elif arg == "--paginate":
            i += 1
        else:
            endpoint = arg
            i += 1
    if args["method"] is None:
        args["method"] = "POST" if args["fields"] or args["input"] else "GET"
    return endpoint, args


def body_of(args):
    if args["input"] == "-":
        return sys.stdin.buffer.read()
    if args["input"]:
        with open(args["input"], "rb") as file:
            return file.read()
    return json.dumps(args["fields"]).encode()


def main():
    path = os.environ["FAKE_GH_STATE"]
    with open(path) as file:
        state = json.load(file)
    endpoint, args = parse(sys.argv[1:])
    method = args["method"]
    url = urlparse(endpoint)
    parts = url.path.strip("/").split("/")
    query = parse_qs(url.query)
    repo = "/".join(parts[1:3])
    route = parts[3:]
    if os.environ.get("FAKE_GH_FAIL") and f"{method} {'/'.join(route)}".startswith(os.environ["FAKE_GH_FAIL"]):
        fail(502, f"{method} {endpoint} failed")
    releases = state["releases"]

    def release(release_id):
        for item in releases:
            if str(item["id"]) == str(release_id):
                return item
        fail(404, f"no release {release_id}")

    def next_id():
        state["next_id"] += 1
        return state["next_id"]

    def log(line):
        with open(os.environ["FAKE_GH_LOG"], "a") as file:
            file.write(line + "\n")

    def public(item):
        shown = {key: value for key, value in item.items() if key != "assets"}
        shown["html_url"] = f"https://github.com/{repo}/releases/tag/{item['tag_name']}"
        return shown

    def asset_view(asset):
        return {key: asset[key] for key in ("id", "name", "state", "digest", "size")}

    def shown(kind):
        lag = state.get("lag", {})
        if not lag.get(kind):
            return releases
        lag[kind] -= 1
        with open(path, "w") as file:
            json.dump(state, file)
        return [item for item in releases if item["tag_name"] != lag["tag"]]

    result = None
    raw = None
    if url.netloc == "uploads.github.com":
        item = release(route[1])
        name = query["name"][0]
        if any(asset["name"] == name for asset in item["assets"]):
            fail(422, f"an asset named {name} already exists")
        data = body_of(args)
        asset = {"id": next_id(), "name": name, "size": len(data)}
        if os.environ.get("FAKE_GH_FAIL_UPLOAD") == name:
            asset.update(state="starter", digest=None, data="")
            item["assets"].append(asset)
            log(f"upload {name} broken off")
            with open(path, "w") as file:
                json.dump(state, file)
            fail(502, f"the upload of {name} broke off")
        if os.environ.get("FAKE_GH_CORRUPT_UPLOAD") == name:
            data = data + b"corrupted"
        asset.update(state="uploaded", digest="sha256:" + hashlib.sha256(data).hexdigest(), data=data.hex())
        item["assets"].append(asset)
        log(f"upload {name}")
        stray = os.environ.get("FAKE_GH_STRAY_ASSET")
        if name == "SHA256SUMS" and stray:
            item["assets"].append({"id": next_id(), "name": stray, "size": 0, "state": "uploaded", "digest": "sha256:" + hashlib.sha256(b"").hexdigest(), "data": ""})
        result = asset_view(asset)
    elif route == ["actions", "runs"]:
        sha = query["head_sha"][0]
        event = query.get("event", [None])[0]
        result = {
            "workflow_runs": [
                run for run in state["runs"] if run["head_sha"] == sha and (event is None or run["event"] == event)
            ]
        }
    elif route == ["commits", "main"]:
        result = {"sha": state["main"]}
    elif route == ["releases"] and method == "GET":
        result = [public(item) for item in sorted(shown("list"), key=lambda item: -item["id"])]
    elif route == ["releases", "latest"]:
        found = [item for item in shown("latest") if not item["draft"] and not item["prerelease"]]
        if not found:
            fail(404, "Not Found")
        result = public(max(found, key=lambda item: item["id"]))
    elif route == ["releases"] and method == "POST":
        fields = json.loads(body_of(args))
        if any(item["tag_name"] == fields["tag_name"] and not item["draft"] for item in releases):
            fail(422, "tag_name already_exists")
        item = {"id": next_id(), "assets": [], "author": {"login": "github-actions[bot]"}, **fields}
        releases.append(item)
        log(f"create release {item['id']} {fields['tag_name']} draft={fields['draft']} prerelease={fields['prerelease']} target={fields['target_commitish']}")
        result = public(item)
    elif route[:2] == ["releases", "tags"]:
        found = [item for item in releases if item["tag_name"] == route[2] and not item["draft"]]
        if not found:
            fail(404, f"no published release {route[2]}")
        result = public(found[0])
    elif route[:2] == ["releases", "assets"]:
        for item in releases:
            for asset in item["assets"]:
                if str(asset["id"]) == route[2]:
                    if method == "DELETE":
                        item["assets"].remove(asset)
                        log(f"delete asset {asset['name']}")
                    elif "Accept: application/octet-stream" in args["headers"]:
                        raw = bytes.fromhex(asset["data"])
                    else:
                        result = asset_view(asset)
                    break
            else:
                continue
            break
        else:
            fail(404, f"no asset {route[2]}")
    elif route[0] == "releases" and len(route) == 3 and route[2] == "assets":
        result = [asset_view(asset) for asset in release(route[1])["assets"]]
    elif route[0] == "releases" and len(route) == 2:
        item = release(route[1])
        if method == "GET":
            result = public(item)
        elif method == "PATCH":
            fields = json.loads(body_of(args))
            if fields.get("draft") is False and os.environ.get("FAKE_GH_FAIL_PUBLISH"):
                fail(502, "the release was not published")
            item.update(fields)
            if fields.get("draft") is False:
                item["published_at"] = "2026-12-31T12:00:00Z"
                log(f"publish release {item['id']} prerelease={item['prerelease']} latest={fields.get('make_latest')}")
            else:
                log(f"update release {item['id']} target={fields.get('target_commitish')}")
            result = public(item)
        elif method == "DELETE":
            releases.remove(item)
            log(f"delete release {item['id']}")
    else:
        fail(404, f"{method} {endpoint} is not faked")

    with open(path, "w") as file:
        json.dump(state, file)
    if raw is not None:
        sys.stdout.buffer.write(raw)
    elif args["jq"]:
        sys.stdout.write(subprocess.run(["jq", "-r", args["jq"]], input=json.dumps(result), capture_output=True, text=True, check=True).stdout)
    elif result is not None:
        print(json.dumps(result))


main()
