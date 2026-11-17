# Multiplayer: what exists and the plan

## Done
* **Master + rank server** (`server/`): HTTPS only, everything behind the in-game login.
* **Query packets** (`orbz-net/src/query.rs`): the UDP datagrams of the master's verification (type 10/12, byte-identical to
  `server/orbz_server/packets.py`, checked in a test), a ping (14/16) and a game-info request (18/20) for the browser.
  `Responder` answers them for a hosting game (only the exact 6-byte requests, 20 per second per source address).
  `probe()` pings a list of servers in parallel and measures the ping; `discover_lan()` broadcasts.
  Layout of 14/16 and 18/20 is this port's own; it was not compared with the original executable.
* **Console functions** (`orbz/src/browse.rs`): `queryMasterServer`, `queryLanServers`, `cancelServerQuery`,
  `getServerCount`, `setServerInfo(i)` (fills `$ServerInfo::*`, `onServerQueryStatus("done"|"error")`), `setNetPort`
  (really tests the UDP port), `allowConnections`, `startHeartbeat`/`stopHeartbeat`/`refreshMasterServerList`
  (heartbeat every 2 minutes, `unlist` on stop). What a hosting game answers is read from `$Server::*` / `$Pref::Server::*`
  every half second. Tests: `crates/orbz/tests/browse_flow.rs` (fake master + real UDP responders).

## Hosting through a NAT
No port forwarding, no UPnP: the master server brokers a UDP hole punch.

1. The hosting game's UDP socket (the one that answers the queries) sends `NAT_BIND` with a random nonce to the master's UDP
   port every 10 seconds. The master replies with the address and port it saw, which is the router's mapping for that socket.
   The repeated bind also keeps the router's hole to the master open.
2. The heartbeat (HTTPS, login required) carries the nonce; the master lists the game under that mapping, verifies it over UDP
   through the hole and asks it for its name, mission and players. The browser (`listi`) shows these even when a direct ping
   gets no answer; ping then is the host's round trip to the master (`$ServerInfo::ViaMaster` = 1).
3. `connect(address, ...)` binds a socket of its own, asks `punch` over HTTPS and gets a token and the host's mapping. The master
   tells the host (`NAT_PUNCH` over its hole) where the client is. Both send `NAT_HELLO` at once; the first hello through shows
   the path is open. Without an answer after 2.5 s both fall back to `NAT_RELAY` through the master (if offered). The master only
   forwards between the two mappings of a session it brokered itself, with size and rate limits, and only for signed-in players.
4. Code: `orbz-net/src/nat.rs` (`Client`, `HostAgent`, `Path`), `crates/orbz/src/browse.rs`, `server/orbz_server/nat.py`.
   Tests: loopback tests of punch, relay and the refusal of strangers (`nat.rs`); the broker's rules and limits
   (`server/tests/test_nat.py`); and `crates/orbz/tests/nat_flow.rs`, where a Rust host and client use the real Python master
   (through a test-only plain HTTP front, `server/tests/plain_http_master.py`) to list, join and exchange data.

What a punch cannot do: a symmetric NAT on both sides defeats punching (the relay takes over, at the master's expense); two
players behind the same router usually cannot reach each other through the public address (use the LAN list); the control
packets are not encrypted (they carry a 64-bit random token that only the master and the two players know; the game transport
below authenticates the host properly). Everything needs outbound UDP.

## Playing over the path (done; see the caveats at the end)
After `connect()` has a path (a punched or relayed one, or a plain address for a LAN game or a forwarded port) the client opens an
encrypted game connection to the host and joins its game. Nothing here needs a crate from outside: the sandbox cannot fetch
`quinn`, so the transport is this port's own, built on the primitives in `orbz-crypto/src/prim.rs`.

**Transport** (`orbz-net/src/secure.rs`, `link.rs`)
* Handshake: `Noise_NK_25519_ChaChaPoly_SHA256`. The client knows the host's static public key before it connects, so only the
  real host can answer; the client stays anonymous at this layer and proves who it is with the hello inside (see below). The
  prologue binds the session to the master's token (brokered paths) or to "direct", so a handshake cannot be replayed onto
  another path. Primitives (ChaCha20-Poly1305, X25519, HMAC/HKDF-SHA256) are checked against 468 vectors made with an
  independent implementation (`crates/orbz-crypto/tests`), and the handshake against another implementation's transcript
  (`orbz-net/tests/noise_vectors.txt`).
* Packets: `kind | packet number | AEAD(frames)`. Frames: ACK, STREAM (one reliable, ordered stream with its own flow window),
  DATAGRAM (unreliable, for state that is replaced by the next update), PING, CLOSE. Loss recovery by ACK ranges and a
  retransmission timer from the smoothed round trip, a congestion window of 10 to 160 packets, replay window on packet numbers,
  keep-alive every second, timeout after 10 s of silence. Tested under loss, duplication, reordering and tampering.
* `Hub` (host: many clients behind one UDP socket, each routed by token or source address, in the responder's thread) and `Link`
  (client). The interpreter never blocks on the network: it exchanges plain messages with the threads once per frame.
* The host's public key is made on first use and kept in `$pref::Net::HostKey`. A hosting game appends it to its answer to the
  master's verification probe; the master returns it in the reply to `punch` (over the TLS the player is already using). A LAN or
  direct join asks the host itself and pins the key on first use (`$pref::KnownHost_<address>`); a different key later is refused
  with a warning.

**Who is joining: the join ticket** (`orbz-net/src/ticket.rs`, `server/orbz_server/master.py`)
A host cannot take a client's word for which account it is, or a modified client could claim to be somebody else and the host
would post that player's result to the rank service. The master knows who it logged in, so:
* the master gives the host of a listing a key (`ticketkey^port[^nonce]`, over the host's own TLS session, fetched after every
  heartbeat) derived from a secret kept in the database (`meta.ticket_secret`, so it survives a restart);
* when it brokers a join, the `punch` reply carries a ticket `expiry.accountId.rank.nameHex.mac`, an HMAC-SHA256 over the NAT
  session token and those fields with that host's key;
* the client puts the ticket in its hello; the host verifies it. The account id, rank and name then come from the ticket; the ones
  in the hello are the client's claim and are ignored. A brokered join whose ticket is missing, forged, for another session or for
  another host is refused (`CR_TICKET`);
* a client that came straight to the host's address (LAN, forwarded port) is a **guest**: no account id, rank 0, so it plays but
  is never ranked. A host the master never gave a key to treats everybody as a guest.
Tests: `ticket.rs` (every field and the key, the session, expiry, a MAC made by the Python master), `server/tests/test_nat.py`,
`net_test.rs` (guest, verified, refused), and `tools/e2e/e2e.py` checks that the host sees the joiner as the master's account 2.

**The course files.** Right before the first object, the host sends the checksum (CRC-32) of every file the ghosted objects load
(interiors, terrain, shapes). A client that lacks one or has another version is told which, and the connection is closed before it
sees a broken course. Checked: same files pass, a different version fails, a missing file fails (`net_test.rs`), and the real
courses still pass the sweep. It covers the files the scene objects name, not textures or sounds inside them.

**Game protocol** (`orbz-game/src/net.rs`, `wire.rs`)
* Hello (`PROTOCOL`, name, password, rank-server id, rank) is the payload of the handshake. The host answers with accept or a
  reject code the scripts already know (`CR_INVALID_PROTOCOL_VERSION`, `CHR_PASSWORD`, `CR_SERVERFULL`,
  `CR_INVALID_CONNECT_PACKET`) and then runs the game's own `onConnectRequest`/`onConnect` for a real `GameConnection`.
* `commandToServer`/`commandToClient` cross as reliable messages (tagged strings are sent as text and tagged again on arrival).
  A client that floods commands is dropped.
* The host sends datablocks, then ghosts the mission objects (scene classes only: terrain, interiors, sky, water, statics,
  targets, balls, items, emitters, ...). Ghosts are bare objects with no scripts, so a client never runs host code. Fields that
  change are re-sent, moving objects stream their transforms as datagrams (with a reliable repair when one is lost).
* The client's view: the host owns what the control object is; the client owns its own aim (yaw and pitch go to the host as small
  datagrams, with an "epoch" for turns the host forces, e.g. `aimFrom`). The shot uses the host's copy of the camera, as
  in the original.
* Both sides load nothing from the other: the client must have the same course files (the master's content digest tells you
  when it does not).

Tests: `orbz-net/src/secure.rs` and `link.rs` (transport), `orbz-game/src/net_test.rs` (host and client interpreters joined in
memory: datablocks, ghosts, moves with lost datagrams, camera, commands, rejection, garbage, drop), `crates/orbz/tests/join_flow.rs`
(two interpreters over real UDP and the encrypted link: join by address, password and full-server rejection, host key pinning),
`crates/orbz/tests/nat_flow.rs` (Rust host and client through the real Python master to an encrypted session).
Real processes (`tools/e2e/`, needs the game's data, see its README; `ORBZ_NETLOG=1` prints the commands that cross the wire):
* `e2e.py`: the real Python master and two game processes running the game's own scripts. Both log in with an account name and
  password (`validateAccountDlg.startProcess`, the code behind the login screen), the host opens a lobby (`loadLobby2`, so the
  host is also a player through the local connection) and is listed by the master, the second game runs the server browser's
  query (`masterServer_query`) and joins the listed game with `connectToLobby` (the master brokers the punch; the host sees the
  player as `NAT:<token>`), the host starts a course and both players shoot with real mouse input (two clicks: power meter, shot).
  Checked: each player's ball moves on the host and ends exactly where the other player's screen shows it. `E2E_LATE=1` joins
  after the course has started; the game's scripts make such a player a spectator (no ball) for the rest of the round, and the
  test checks that the spectator sees the host's ball correctly.
* `e2e_match.py`: the whole match lifecycle (about three minutes). The host starts a two-round match alone; a second player
  joins during round 1; round 1 ends, round 2 loads (the host's mission is torn down and rebuilt under the connected client);
  the match ends; both return to the lobby and the host starts a new match; that match ends too. Checked: the late joiner is a
  spectator without a ball in both rounds of that match (the game's scripts decide spectator status once, when a match starts,
  so "a ball in the next round" is not what the original does), both players have a ball in the next match, the client keeps
  its connection and sees the host's balls through the mission reload, and the host posts the result to the master's rank
  service, which accepts it. Rounds are ended from the host's console with `endRound(0)`, the call the game's timers make.
* `sweep.py`: for all 47 courses of the course pack, a host starts the course for a joining client and the number of each ghosted
  class on the host is compared with the number of ghosts on the client: 47 of 47 equal (3982 targets and 1526 interiors in
  total). This checks that the scene arrives, not that every field and every position is right; the e2e test checks positions
  for one course.
* The master is reached over plain HTTP in these runs (`--features insecure-test-transport` plus the environment variable
  `ORBZ_INSECURE_TEST_TRANSPORT=1`, test builds only) because the sandbox cannot compile the TLS client.

Scene classes the courses use that are not replicated: `fxFoliageReplicator` (55 of 63 missions), `fxSunLight`, `fxLight`,
`fxLightDB`, `Precipitation` and `Lightning`. This port does not draw them in single-player either, so a client sees what a
single-player game sees.

**Smooth motion on a client** (`objs.rs`, `net.rs`, `net/predict.rs`)
* Other players' balls are drawn about 1.5 ticks (48 ms) late, between samples the client already has (a three-sample
  buffer driven by a smoothed tick clock; never extrapolated, so they neither overshoot nor jump when a datagram is late, and
  they stop smoothly).
* The player's **own** ball is predicted. When the shoot command goes out, the client runs the same `ball::advance` physics on its
  ghosts of the course from the aim and power it already has, so the ball leaves at once and moves on every client tick. The
  host's ball record carries velocity, flags, a `setVelocity` counter (`impulse`) and the ticks moved since (`k`); the client
  compares each snapshot with what it predicted for tick `k` and, if they differ by more than 6 cm or 0.4 m/s, **rolls back**:
  it takes the host's state for that tick and replays the physics up to the present. What the player sees before and after is
  the same; the difference is a correction that melts away in about 0.1 s (more than 15 m is a teleport and is just taken).
  A shot the host refuses is dropped after about a second. `$Pref::Client::Predict = 0` (or `ORBZ_NO_PREDICT=1`) turns it off.
  The host sends which ball is the player's (`S_OWNBALL`); protocol 3.
* Datagrams with ball records are cut at 900 bytes (the transport refuses more than 1000, which used to drop updates silently
  when many balls moved at once).

**Caveats**
* Not run on Windows or on a real network: only loopback and the Python master on this machine, and the master only over
  plain HTTP (the TLS client is not compiled in the sandbox). A symmetric NAT on both sides
  still needs the relay.
* One-shot effects (sounds, particle bursts tied to a script event on the host) are not sent; what is ghosted looks right but a
  client hears fewer sounds than the host.
* The client trusts the host with its game state, and the host trusts the client with its aim and the commands the scripts
  allow (rate-limited); there is no cheat detection beyond that. A host can still lie about results it posts (it runs the
  game); the ticket stops a *player* from posing as another account, not a host from inventing a match.
* The ticket is checked against the host's clock: it lives five minutes (`ticket_ttl`) and the host allows ten minutes more, so a
  host whose clock is ahead of the master's by more than about fifteen minutes refuses every brokered join.
* A host that really changes its key (new install) has to be forgotten by removing its `$pref::KnownHost_...` entry.

## A bug this found
`$Sim::Time` (the simulation clock in seconds) was never set by the script interpreter, so a match's duration came out 0 and the
rank service rejected every result a host posted (its minimum is 20 s). It is now published by `Interp::advance_time`
(`crates/torquescript`, with a test), which also fixes the time-left shown to spectators and the duration of solo runs.

## Botz in a hosted match

The host's lobby has the original Botz menu (Add / Remove). A bot is a server-side `AIConnection` with no machine behind it:
it appears in the player list, has a ball that is ghosted to every client like any other, and takes its shots from the
unchanged `botz.cs` logic (`getGaussianRandom(mean, sigma, min, max)` now honours its arguments, so a bot's power is its
skill level's mean ± sigma). Only the host can add or remove them.

A bot has no account, so it can never be ranked. Any match in which a bot took part sets `$Game::botsInMatch` and the host
does not post that match's results to the rank server at all (ranks cannot be worked out fairly with a bot in the field).
Matches without bots are posted as before. `tools/e2e/botz.py` checks all of this headless.
