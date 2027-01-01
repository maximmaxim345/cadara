"""Check local and registry deployments without a daemon or a real token."""

import json
import os
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent
ENV = dict(
    os.environ,
    RUST_ALPINE_SHA256="0" * 64,
    HAPROXY_SHA256="1".zfill(64),
    CLOUDFLARED_SHA256="2".zfill(64),
    SIGNALING_SHA256="3".zfill(64),
    TUNNEL_TOKEN_FILE="/nonexistent/hinagata-check",
)


def render(with_tunnel, from_registry):
    command = ["docker", "compose", "--env-file", os.devnull, "-f", "compose.yaml"]
    if from_registry:
        command.extend(["-f", "image.yaml"])
    if with_tunnel:
        command.extend(["-f", "tunnel.yaml"])
    command.extend(["config", "--format", "json"])
    return json.loads(subprocess.check_output(command, cwd=HERE, env=ENV))


def files(service):
    limit = service.get("ulimits", {}).get("nofile", 0)
    return limit.get("soft", 0) if isinstance(limit, dict) else limit


def check(with_tunnel):
    config = render(with_tunnel, from_registry=False)
    expected = {"proxy", "signaling"}
    if with_tunnel:
        expected.add("tunnel")
    services = config["services"]
    if services.keys() != expected:
        raise SystemExit("Unexpected services in the rendered deployment.")
    for name, service in services.items():
        if service.get("logging", {}).get("driver") != "none":
            raise SystemExit(f"{name} must discard container logs.")
        if not service.get("read_only") or service.get("volumes"):
            raise SystemExit(f"{name} must have a read-only root and no volumes.")
        if not service.get("mem_limit") or service.get("memswap_limit") != service["mem_limit"]:
            raise SystemExit(f"{name} must not use swap.")
        # Compose omits zero-valued soft and hard limits from JSON.
        if service.get("ulimits", {}).get("core") not in (0, {}, {"soft": 0, "hard": 0}):
            raise SystemExit(f"{name} must disable core dumps.")
        if files(service) < 2 * most + 64:
            raise SystemExit(f"{name} needs files for every connection of the proxy.")

    # The registry override must replace only the build, even with a connector.
    del services["signaling"]["build"]
    services["signaling"]["image"] = (
        "ghcr.io/maximmaxim345/hinagata-signaling@sha256:" + ENV["SIGNALING_SHA256"]
    )
    if render(with_tunnel, from_registry=True) != config:
        raise SystemExit("The registry deployment must change only the source of the image.")


proxy = (HERE / "haproxy.cfg").read_text()
most = int(re.search(r"^\s*maxconn\s+(\d+)$", proxy, re.MULTILINE)[1])
check(False)
check(True)
if re.search(r"^\s*(log|stats\s+socket)\s", proxy, re.MULTILINE):
    raise SystemExit("Keep HAProxy logging and the stats socket off.")
