# Signaling through a private tunnel

This is an example for operators. It publishes nothing on its own. The
[base Compose file](../deploy/signaling/compose.yaml) runs one Rust
[signaling service](signaling.md) and HAProxy on two private bridges. Only
[tunnel.yaml](../deploy/signaling/tunnel.yaml) adds an outbound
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

## Publish a signaling image

After the [workflow](../.github/workflows/signaling-image.yml) lands on
`main`, the repository owner can [run it manually](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow).
In Actions, select Publish signaling image, choose `main` and tick the
publish box. Leaving it clear skips the job. The workflow uses the
repository's `GITHUB_TOKEN` to publish the same
[Dockerfile](../deploy/signaling/Dockerfile) for Linux amd64 and arm64.
It creates no release and changes nothing on a server.

The package is `ghcr.io/maximmaxim345/hinagata-signaling`. Each run uses
`sha-<full commit>-<run ID>-<attempt>` so even a rerun gets a fresh tag.
Deploy by the immutable index digest in the run summary. Save both
`export` lines and the commit with the other image pins for rollback.
Check the [package's visibility and repository link](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)
after the first publish. New packages default to private. Leave it private
unless the owner decides to allow anonymous pulls. For private pulls use
a reader with package access and a classic token scoped to `read:packages`.
On the server, run `docker login ghcr.io -u USERNAME` and enter the token
at the password prompt. Use a [Docker credential store](https://docs.docker.com/reference/cli/docker/login/#credential-stores)
or run `docker logout ghcr.io` after pulling. Keep registry credentials
out of Compose and separate from the tunnel token.

## Check the files offline

Use Docker Compose with [`!reset` support](https://docs.docker.com/reference/compose-file/merge/#reset-value).
Run `python3 deploy/signaling/check.py` from the checkout root.
It checks the local build and the registry image, each with and without
the connector. It starts no containers and reads no token. To inspect the
registry configurations yourself, render with the same dummy inputs.

```sh
(
  export RUST_ALPINE_SHA256=$(printf '%064d' 0)
  export HAPROXY_SHA256=$(printf '%064d' 1)
  export CLOUDFLARED_SHA256=$(printf '%064d' 2)
  export SIGNALING_SHA256=$(printf '%064d' 3)
  export TUNNEL_TOKEN_FILE=/nonexistent/hinagata-check
  cd deploy/signaling || exit 1
  docker compose --env-file /dev/null -f compose.yaml -f image.yaml config &&
  docker compose --env-file /dev/null -f compose.yaml -f image.yaml -f tunnel.yaml config
)
```

Expect no published ports, host networking, project mounts or Docker
socket. Only the second configuration has `tunnel`, the secret mount and
the `outbound` network. Removing any required pin or the connector's file
path must stop the corresponding render. The proxy config can be parsed
separately with `haproxy -c -f deploy/signaling/haproxy.cfg` using HAProxy 3.2.

## Before running a connector

1. Use a dedicated Linux Docker host with
   [isolated bridge support](https://docs.docker.com/engine/network/port-publishing/#gateway-modes).
   Check that `172.30.89.0/29` and `172.30.89.8/29` are free. If renumbering,
   update `compose.yaml`, `tunnel.yaml`, [HAProxy](../deploy/signaling/haproxy.cfg)
   and the tunnel origin together. Verify the bridges have no host address.
   No other workloads may attach. Keep inbound firewall rules closed,
   including IPv6, with no router forwards. Restrict connector egress at the
   host to trusted DNS and [Cloudflare destinations](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-with-firewall/)
   on UDP/TCP 7844. Deny access to the host, LAN and metadata services.
   Compose alone does not filter outbound destinations.
2. Select patched, reviewed images for the host architecture. Set
   `HAPROXY_SHA256` for official HAProxy 3.2 and `CLOUDFLARED_SHA256` for
   Cloudflare's connector supporting [token files](https://developers.cloudflare.com/tunnel/reference/run-parameters/#token-file)
   (2025.4.0 or newer). Use only the 64 hex digits of each verified digest.
   Record the pins with the source commit for rollback. Keep the token
   outside the checkout, build context and environment.

   For the registry image, copy `compose.yaml`, `image.yaml`, `tunnel.yaml`
   and `haproxy.cfg` from that commit's `deploy/signaling/` into one directory
   on the server. Run the two exports from the summary. Compose
   [interpolates before merging](https://docs.docker.com/reference/compose-file/interpolation/),
   so it needs `RUST_ALPINE_SHA256` even though [image.yaml](../deploy/signaling/image.yaml)
   removes the build. Only `SIGNALING_SHA256` selects the signaling binary.
   From that directory, define these helpers for the commands below.

   ```sh
   signaling_stack() { docker compose --env-file /dev/null -f compose.yaml -f image.yaml "$@"; }
   with_tunnel() { signaling_stack -f tunnel.yaml "$@"; }
   signaling_stack config --quiet
   signaling_stack pull
   ```

   To build locally instead, use a clean checkout with BuildKit. Set
   `RUST_ALPINE_SHA256` to the verified digest of official Rust stable
   Alpine (musl). Run the helpers in `deploy/signaling/` without
   `-f image.yaml`. Replace `signaling_stack pull` with
   `signaling_stack pull proxy` and `signaling_stack build signaling`.
   Cargo needs its locked sources at build time. Only the executable goes
   into the runtime image, which runs `--help` to check it can start without
   shared libraries.

3. In a disposable lab, run the base alone and check it before attaching
   any connector. Use reviewed local images. No public hostname or tunnel
   credentials are needed. Check the running containers with
   `docker inspect` for the `none` log driver, equal memory and swap limits
   and zero soft and hard core limits. Repeat for the connector before
   opening the public route.

   ```sh
   signaling_stack run --rm --pull never --no-deps proxy haproxy -c -f /usr/local/etc/haproxy/haproxy.cfg
   signaling_stack up -d --no-build --pull never
   ```

4. From a temporary test client alone in the connector's place on
   `hinagata-signaling_ingress` at `172.30.89.2`, send HTTP/1.1 WebSocket
   upgrades to `172.30.89.3:8080` with Host `signal.hinagata.app`,
   `X-Forwarded-Proto: https` and one `CF-Connecting-IP`. Use synthetic
   addresses only. Remove the client and tear down the lab with
   `signaling_stack down` afterwards.

   | Test | Required result |
   |---|---|
   | Valid request with and without a browser Origin | 101, then first text frame `{"hello":{"protocol":1,"stun":null}}` |
   | Wrong source, host, path, query, method, plain HTTP or missing upgrade | No upgrade |
   | Absent, duplicate, comma-separated, port-suffixed or invalid client IP | 400 |
   | Hold 40 sockets for `192.0.2.1`, varying and duplicating `X-Forwarded-For` | The 41st gets no hello, even if it upgrades. `192.0.2.2` still gets one |
   | Repeat across addresses in `2001:db8:1::/64` | Same shared limit. `2001:db8:2::1` still gets a hello |
   | Hold 160 sockets across `2001:db8:1:1::1` to `2001:db8:1:4::1` | `2001:db8:1:5::1` gets no hello. `2001:db8:2::1` still gets one |

   The proxy caps concurrent connections at 2,048, so that a few networks at
   their limits don't fill it, and every container may open 8,192 files for
   them. That takes about 80 MiB of the proxy's 256. It allows 90 seconds of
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
  Run `with_tunnel config --quiet` and `with_tunnel pull tunnel`. For a
  fresh deployment with the public route still closed, run
  `signaling_stack up -d --no-build --pull never`, then
  `with_tunnel up -d --no-build --pull never`. For a move, use the
  cutover below.
- Check both Pages certificates, WSS hello, route rejection, independent
  client limits despite supplied forwarding headers, idle pings and
  reconnect after restart. Try native and browser joins on reachable and
  restrictive networks with and without a user relay. Stop for wrong IP
  counts, a leaked port or a failed check. Disable the public route, stop
  the connector and run `with_tunnel down`. Leave Pages and projects alone.
  On exposure, [rotate the token and disconnect every replica](https://developers.cloudflare.com/tunnel/reference/tunnel-tokens/)
  before replacing the file and recreating the connector.

## Move an existing service to the server

1. Keep the old connector and its origin online. Prepare the replacement
   through the lab checks above, including the hello through HAProxy on
   the new server. Remove the test client. Keep the old files, images,
   pins and protected token file available for rollback.
2. Schedule a short interruption. Block new upgrades at the edge and verify
   the block. Allow up to one minute for existing connections to close.
   Idle clients can stay connected indefinitely. Disable automatic startup
   of the old connector and stop it at the deadline to close remaining
   sockets. Verify it is disconnected before starting the new one. Restarting loses
   reservations. Hosts may need to invite guests again. Never serve users
   from both backends. Cloudflare can send requests to
   [different replicas](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-availability/)
   of the same tunnel.
3. With traffic still blocked, start the new stack with
   `with_tunnel up -d --no-build --pull never`. Verify the new connector
   is connected in Cloudflare and check the container restrictions. If it
   fails, follow step 4. Verify only the new connector remains. Allow just a
   test client through the edge for the WSS checks above. Reopen to users
   only after they pass.
4. To roll back, block upgrades again and verify the block. Disable automatic
   startup of the replacement. Wait at most one minute for connections to
   close, then run `with_tunnel down` on the replacement. Verify it is
   disconnected. Restore the old connector with its original backend and
   startup settings. Verify only the restored connector is online, check
   the route and hello with a test client, then reopen. For a later image rollback on
   the same server, restore the saved files and pins, pull the previous
   images if needed, and repeat the startup and checks with traffic blocked.
   Compose here has no restart policy. Arrange startup on the chosen host
   after the firewall and secret file are ready.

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
