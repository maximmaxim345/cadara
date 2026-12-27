"""Check both deployments with Docker Compose, without a daemon or a real token."""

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
    TUNNEL_TOKEN_FILE="/nonexistent/hinagata-check",
)


def check(with_tunnel):
    command = ["docker", "compose", "--env-file", os.devnull, "-f", "compose.yaml"]
    expected = {"proxy", "signaling"}
    if with_tunnel:
        command.extend(["-f", "tunnel.yaml"])
        expected.add("tunnel")
    command.extend(["config", "--format", "json"])
    config = json.loads(subprocess.check_output(command, cwd=HERE, env=ENV))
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


check(False)
check(True)
proxy = (HERE / "haproxy.cfg").read_text()
if re.search(r"^\s*(log|stats\s+socket)\s", proxy, re.MULTILINE):
    raise SystemExit("Keep HAProxy logging and the stats socket off.")
