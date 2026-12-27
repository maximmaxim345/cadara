# Signaling through a private tunnel

This is an example for operators. It publishes nothing on its own. The
[base Compose file](../deploy/signaling/compose.yaml) runs one Rust
[signaling service](signaling.md) and HAProxy on two private bridges. Only
the [second file](../deploy/signaling/tunnel.yaml) adds an outbound
connector. Anyone on the internet could attempt an introduction once
the public route is enabled. The tunnel keeps the origin private.

Only the editor hosted at `cad.hinagata.app` sets `CADARA_SIGNALING_URL`
to `wss://signal.hinagata.app/` during the Pages build. Desktop apps,
downloads and forks have no default service. To join a session from
one of those builds, enter the same address in Connection settings.
A guest can also
use the host's address for just that session, including when coming back.
The [connection settings](specs/joining.md#3-connection-settings), LAN
discovery, user relay, protocol and saved projects stay as they are.

## Where traffic goes

| Name | Destination |
|---|---|
| `hinagata.app` | Website on GitHub Pages |
| `cad.hinagata.app` | Web app on a separate GitHub Pages site |
| `signal.hinagata.app` | Cloudflare WSS on 443, one named tunnel, HAProxy over HTTP/1.1 at `172.30.89.3:8080`, Rust at `172.30.89.10:8900` |

Only introductions go through the service. Run exactly one Rust process.
Rooms, claims and counters live in its memory. Replicas would split hosts
from guests. Restarting loses that state, including reservations for absent
hosts. Connected peers exchange project data over WebRTC, directly or
through a relay they configured.

Leave `--stun` off. Protocol 1 can advertise only a UDP port. The
[host](../crates/connection/src/hosting.rs) and
[guest](../crates/connection/src/visiting.rs) use the signaling hostname
for STUN. A [published HTTP route](https://developers.cloudflare.com/tunnel/concepts/routing/)
cannot expose that UDP service, even when the connector uses QUIC.
A successful introduction can still leave two networks unable to connect.

## What the deployment keeps

Keep no connection history, user data or operational logs on disk. All
three containers have read-only roots and use Docker's
[`none` logging driver](https://docs.docker.com/engine/logging/configure/#supported-logging-drivers).
HAProxy has no access log or stats socket. Docker discards diagnostics
and the signaling program's counts of connections and rooms. The connector's
metrics listen on its own loopback. Keep only anonymous totals if measuring
usage, with no labels for addresses, rooms, claims, links or users.

The service needs rooms and links to introduce devices and counts by
address to enforce the [limits](signaling.md#limits). These live in memory.
Cleanup ends links after two minutes and releases a disconnected host's
rooms and claims after ten minutes. It drops an address once its last
connection closes and its one-minute counting window ends. HAProxy can keep the
[last malformed HTTP request or response](https://docs.haproxy.org/3.2/management.html#show%20errors)
in memory, including headers, until replaced or restarted.

Check the Linux host before serving traffic. Verify that it enforces the
[swap limits](https://docs.docker.com/engine/containers/resource_constraints/#prevent-a-container-from-using-swap)
and has no [crash collector](https://man7.org/linux/man-pages/man5/core.5.html)
that can bypass the zero core limit. Keep traffic logs, debug captures and
memory snapshots off. Recreate existing containers to apply the logging
driver and check separately for old logs or copies. These settings cannot
control Cloudflare's own processing or retention.

## Check the files offline

Run `python3 deploy/signaling/check.py` from the checkout root with Docker
Compose installed. It checks both configurations for logging and storage
without starting containers or reading a token. To inspect them yourself,
render with the same dummy inputs.

```sh
(
  export RUST_ALPINE_SHA256=$(printf '%064d' 0)
  export HAPROXY_SHA256=$(printf '%064d' 1)
  export CLOUDFLARED_SHA256=$(printf '%064d' 2)
  export TUNNEL_TOKEN_FILE=/nonexistent/hinagata-check
  docker compose --env-file /dev/null -f deploy/signaling/compose.yaml config &&
  docker compose --env-file /dev/null -f deploy/signaling/compose.yaml \
    -f deploy/signaling/tunnel.yaml config
)
```

Expect no published ports, host networking, project mounts or Docker
socket. Only the second configuration has `tunnel`, the secret mount and
the `outbound` network. Removing any required pin or the connector's file
path must stop the corresponding render. The proxy config can be parsed
separately with `haproxy -c -f deploy/signaling/haproxy.cfg` using HAProxy 3.2.

## Before running a connector

1. Use a dedicated Linux Docker host with BuildKit and
   [isolated bridge support](https://docs.docker.com/engine/network/port-publishing/#gateway-modes).
   Check that `172.30.89.0/29` and `172.30.89.8/29` are free. If renumbering,
   update both Compose files, [HAProxy](../deploy/signaling/haproxy.cfg)
   and the tunnel origin together. Verify the bridges have no host address.
   No other workloads may attach. Keep inbound firewall rules closed,
   including IPv6, with no router forwards. Restrict connector egress at the
   host to trusted DNS and [Cloudflare destinations](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-with-firewall/)
   on UDP/TCP 7844. Deny access to the host, LAN and metadata services.
   Compose alone does not filter outbound destinations.
2. Select patched, reviewed images for the host architecture. Set
   `RUST_ALPINE_SHA256` for official Rust stable Alpine (musl),
   `HAPROXY_SHA256` for official HAProxy 3.2 and `CLOUDFLARED_SHA256` for
   Cloudflare's connector supporting [token files](https://developers.cloudflare.com/tunnel/reference/run-parameters/#token-file)
   (2025.4.0 or newer). Use only the 64 hex digits of each verified digest.
   Record the pins with the source commit for rollback. Keep the token
   outside the checkout, build context and environment. Build from a clean
   checkout. Cargo resolves the workspace and needs access to its locked
   sources at build time. Only the signaling executable goes into the
   [runtime image](../deploy/signaling/Dockerfile), which runs `--help`
   during the build to check it can start without shared libraries.
3. In a disposable lab, run the base alone and check it before attaching
   any connector. Use reviewed local images. No public hostname, tunnel
   or credentials are needed. Check the running containers with
   `docker inspect` for the `none` log driver, equal memory and swap limits
   and zero soft and hard core limits. Repeat for the connector before
   opening the public route.

   ```sh
   docker compose -f deploy/signaling/compose.yaml build signaling
   docker compose -f deploy/signaling/compose.yaml run --rm --pull never --no-deps proxy haproxy -c -f /usr/local/etc/haproxy/haproxy.cfg
   docker compose -f deploy/signaling/compose.yaml up -d --no-build --pull never
   ```

4. From a temporary test client alone in the connector's place on
   `hinagata-signaling_ingress` at `172.30.89.2`, send HTTP/1.1 WebSocket
   upgrades to `172.30.89.3:8080` with Host `signal.hinagata.app`,
   `X-Forwarded-Proto: https` and one `CF-Connecting-IP`. Use synthetic
   addresses only. Remove the client and tear down the lab with
   `docker compose -f deploy/signaling/compose.yaml down` afterwards.

   | Test | Required result |
   |---|---|
   | Valid request with and without a browser Origin | 101, then first text frame `{"hello":{"protocol":1,"stun":null}}` |
   | Wrong source, host, path, query, method, plain HTTP or missing upgrade | No upgrade |
   | Absent, duplicate, comma-separated, port-suffixed or invalid client IP | 400 |
   | Hold 40 sockets for `192.0.2.1`, varying and duplicating `X-Forwarded-For` | The 41st gets no hello, even if it upgrades. `192.0.2.2` still gets one |
   | Repeat across addresses in `2001:db8:1::/64` | Same shared limit. `2001:db8:2::1` still gets a hello |

   The proxy caps concurrent connections at 256 and allows 90 seconds of
   inactivity for the service's 30 second pings. It accepts just the
   connector's source, parses one whole address and replaces all forwarded
   addresses. Rust's `--behind-proxy` trusts the last address and otherwise
   falls back to the socket peer. Only the proxy may reach that listener.
   Keep the [service limits](signaling.md#limits) even with edge rate limits.

## Public prerequisites and rollback

Do this only after a separate deployment decision and the lab checks.

- Verify domain ownership, configure both [Pages custom domains](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/managing-a-custom-domain-for-your-github-pages-site)
  before pointing DNS at them and enforce HTTPS. Use DNS-only Pages
  records, GitHub's apex targets and a direct CNAME from `cad` to the final
  owner's Pages host. No wildcard. [Tunnel publishing](https://developers.cloudflare.com/tunnel/get-started/)
  needs a Cloudflare zone. Keeping another authoritative provider via
  [partial setup](https://developers.cloudflare.com/dns/zone-setups/partial-setup/setup/)
  needs Business or Enterprise. Stop if the approved setup is unavailable.
- Use one remotely managed tunnel with only `signal.hinagata.app` and
  path `^/$` routed to `http://172.30.89.3:8080`, preserving Host and
  Upgrade. Return 404 for unmatched traffic. Require HTTPS at the edge,
  enable [WebSockets](https://developers.cloudflare.com/network/websockets/)
  and rate limit upgrades. The WAF stops inspecting after the upgrade.
  Avoid login redirects, browser challenges and required Origin headers.
  Desktop clients have no browser login and standalone HTML can have a
  null origin. Disable caching and path rewrites on this hostname.
- Verify [Cloudflare's visitor headers](https://developers.cloudflare.com/fundamentals/reference/http-headers/)
  at this boundary. Exclude Workers and other upstream proxies, visitor
  IP removal and Pseudo IPv4 overwrite. A same-zone Worker can influence
  the reported address. Treat the connector, tunnel configuration and
  Docker host as trusted. Cloudflare terminates TLS and can see IPs, room
  identifiers, claims, times and sizes. Confirm processing, retention and
  notices before launch. Keep access and debug logs off.
- Point `TUNNEL_TOKEN_FILE` at a protected absolute file outside the
  checkout. Only the connector receives the [file mount](https://docs.docker.com/compose/how-tos/use-secrets/).
  Allow its mapped UID 65532 to read it, with no group or world access.
  Never put token contents in arguments, environment variables, images,
  Pages, logs or the app. Check the combined config again with real pins.
  Start the reviewed base, then add the second file explicitly with
  `docker compose -f deploy/signaling/compose.yaml -f deploy/signaling/tunnel.yaml up -d --no-build --pull never`.
- Check both Pages certificates, WSS hello, route rejection, independent
  client limits despite supplied forwarding headers, idle pings and
  reconnect after restart. Try native and browser joins on reachable and
  restrictive networks with and without a user relay. Stop for wrong IP
  counts, a leaked port or a failed check. Disable the public route, stop
  the connector and run the same two-file Compose command with `down`
  instead of `up` and its flags. Leave Pages and projects alone.
  On exposure, [rotate the token and disconnect every replica](https://developers.cloudflare.com/tunnel/reference/tunnel-tokens/)
  before replacing the file and recreating the connector.

## Managed STUN and TURN stay off

A future opt-in build could select an independent STUN host only for this
exact WSS service. Both sides would need to select it per connection.
Today the host can take STUN from any listening line when answering,
including a local guest. Keep LAN, offline, custom and returning sessions
out of that change unless explicitly opted in. STUN exposes the source
address and port to its operator and cannot relay data.

Get written confirmation for CAD data channels and file transfers without
audio, video or an SFU before using either managed service. The
[technical FAQ](https://developers.cloudflare.com/realtime/turn/faq/)
describes data channels and free STUN. The [Realtime terms](https://www.cloudflare.com/service-specific-terms-developer-platform/)
describe video calls. Confirm eligibility, support and content duties
under those and the [account terms](https://www.cloudflare.com/terms/).

[TURN pricing](https://developers.cloudflare.com/realtime/sfu/platform/pricing/)
lists 1,000 GB monthly shared with SFU, then USD 0.05 per GB of egress.
[Allocation limits](https://developers.cloudflare.com/realtime/turn/)
do not bound account costs. The documented [spend controls](https://developers.cloudflare.com/billing/manage/spend-management/)
cover Workers and Durable Objects. Budget alerts cannot stop usage.
Keep TURN disabled without an approved budget and confirmation of how
the provider enforces the required ceiling.

A relay would need separate work on both clients and an authenticated
HTTPS broker. There is no credential endpoint here.

1. Require an authenticated user entitled to the session. A room name,
   invite, Origin or public app identifier cannot authorize spend. Keep a
   dedicated provider key only on the broker. Apply per-user, source IP
   and global issuance and concurrency limits before contacting the provider.
2. [Issue credentials](https://developers.cloudflare.com/realtime/turn/generate-credentials/)
   per user on demand with an explicit short lifetime, for example 15
   minutes. Return only allowed ICE servers, temporary credentials and
   expiry with caching disabled. Keep them in memory. Respect a user's own
   TURN first. The desktop client saves a custom relay password in
   `connection.json`. The browser keeps it in the current tab's memory.
   Never insert managed credentials in the settings file.
3. Recheck authorization before renewal, for example at minute 10.
   Refresh both client implementations, restarting ICE or reconnecting
   if needed. Recheck on wake and reconnect. Discard expired credentials
   and stop retries on denial. Test expiry during a transfer on both
   platforms before offering it.
4. Track [egress bytes](https://developers.cloudflare.com/realtime/turn/analytics/)
   and issuance by opaque identifiers. Stop new grants and renewals on
   abuse, stale metering or before the budget threshold, allowing for
   reporting lag and outstanding grants. Revoke affected credentials and
   rotate a compromised key. Expiry enforcement can lag. A broker cutoff
   alone cannot cap the bill.
