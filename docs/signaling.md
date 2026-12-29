# The signaling service

Two people who share a project connect their devices directly. To find each
other first, both ask a small service, `cadara-signaling` (crate
`signaling`), which passes messages between them. The devices encrypt
the request and decision, then the WebRTC offer and answer after approval.
The service never receives the project and keeps its rooms, links and rate
limits in memory.

The hosted web editor uses `wss://signal.hinagata.app/` by default.
Other builds leave the service empty unless the builder sets
`CADARA_SIGNALING_URL`. Users can change or clear it in Connection settings.
The app recognizes Hinagata's address to show its
[privacy notice](specs/joining.md#3-connection-settings).
For an example with no inbound ports, see
[Signaling through a private tunnel](signaling-tunnel.md).

## Run it

```bash
cargo build --release -p signaling --features program
./target/release/cadara-signaling --listen 127.0.0.1:8900 --stun 0.0.0.0:3478 --behind-proxy
```

`--help` lists the options. It needs no file, no database and no rights
beyond the two ports, so it can run under a user of its own.

- `--listen` takes the connections, over `WebSocket` without TLS. The web app
  is loaded over https and only talks to a `wss://` address, so a web server
  with a certificate stands in front and passes them on. With Caddy that is

  ```
  signaling.example.org {
      reverse_proxy 127.0.0.1:8900
  }
  ```

- `--stun` tells a device its public address. It uses UDP and needs a port
  reachable at the service's hostname. Leave it off behind an HTTP tunnel.
  Devices can still try a direct connection or use a relay of their own.
- `--behind-proxy` counts people by the address the web server adds to
  `X-Forwarded-For`. Set it only behind a web server that adds it, or anybody
  can write one. Without it behind a web server, all people count as one address
  and soon meet the limits.

The program reports how many connections and rooms there are every ten
minutes. It also reports its listening address and operational errors.
The [tunnel example](signaling-tunnel.md#what-the-deployment-keeps) discards
this output. If running it yourself, check how the service manager and web
server handle logs.

## What it does

A host opens a room and waits. A guest names the room, and from then on the
service hands what either of them sends to the other. A new guest and host
exchange nine messages on a successful link. Two start the key exchange,
then come the sealed confirmation, commitment, request, reveal, approval,
offer and answer. A returning guest proves its pass and identifies itself
without the request code, for eight messages. The link ends after the answer.
The host stays connected for more guests.

A removed guest gets a sealed refusal in place of approval. Each check of
offline work uses another six-message link with the same pass proof. In
place of requesting a connection, the guest lists up to 160 of its own
entry ids (clock and session id) in the sealed identity message. The host
checks the user and current removal, then replies in order with stored,
held or refused. Missing keys and keys of other writers both get refused.
No entry contents, grants, files, drafts or WebRTC descriptions travel on
these links. The service sees lengths, timing and the number of links,
which may give an idea of how much work is being checked. Long histories
can take several attempts under the service limits.

Both apps must support version 2 of the exchange between peers.
The service still speaks protocol 1 and its limits are unchanged. The two
minutes of a link include the time the host spends deciding.

A room is the first half of a session's code (4 letters or digits) or 128
random bits in hex, which a guest gets to come back. The host also sends a
random `claim`. If it loses the service, its rooms stay taken for 10 minutes,
and with the same claim it gets them back, also from an older connection that
still seems open.

## Messages

JSON texts of at most 17 KiB. A peer that sends anything else is
disconnected.

| From | Message | Meaning |
|---|---|---|
| service | `{"hello":{"protocol":1,"stun":3478}}` | The first message. `stun` is the UDP port, or `null` |
| host | `{"open":{"room":"4K7P","claim":"…"}}` | Waits for guests in a room |
| service | `{"opened":{"room":"4K7P"}}` | They come to this host now |
| service | `{"taken":{"room":"4K7P"}}` | Another host waits there |
| service | `{"replaced":{"room":"4K7P"}}` | A newer connection with the same claim has the room |
| host | `{"close":{"room":"4K7P"}}` | No longer waits. Guests already introduced finish |
| guest | `{"join":{"room":"4K7P"}}` | Asks for the host |
| service | `{"joined":{"room":"4K7P","link":3}}` | To the guest: the host is there |
| service | `{"guest":{"room":"4K7P","link":3}}` | To the host: a guest is there |
| service | `{"absent":{"room":"4K7P"}}` | No host waits there now |
| service | `{"busy":{"room":"4K7P"}}` | A limit is reached, a minute later it may work |
| both | `{"pass":{"link":3,"data":"…"}}` | Hands at most 16 KiB of text to the other one, who gets the same message |
| both | `{"leave":{"link":3}}` | Is done with the guest or host |
| service | `{"gone":{"link":3}}` | The other one left, or the link reached a limit |

## Limits

| What | Limit |
|---|---|
| Connections in all, and of one address | 20,000 and 40 |
| Rooms in all, and of one host | 200,000 and 100 |
| Rooms one address joins, or finds taken, in a minute | 30 |
| Rooms one address opens in a minute | 300 |
| Bytes one address sends in a minute | 4 MiB |
| Guests a room introduces at the same time | 8 |
| Messages of one link in both directions, and its time | 16 and 2 minutes |
| Time to connect or to take a message | 10 s |
| Silence, with a ping every 30 s | 75 s |

An IPv6 address counts with its first 64 bits, which one household has for
itself. Joining at most 30 rooms a minute, one address needs over three weeks to
see which of the 1,048,576 first halves are in use, and learns nothing else from
it. A STUN answer is 32 bytes (44 for IPv6) to a request of 20, so the service is
no use for flooding others.

## Who can do what

Whoever runs the service or breaks into it sees rooms, addresses, times and
sizes, and can refuse to introduce people. What the two sides do so that it
can't get between them is in the `joining` crate.
