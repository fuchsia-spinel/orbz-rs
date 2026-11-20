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
  The host sends which ball is the player's (`S_OWNBALL`). Protocol 5 (the per-tick ball record has its `events` byte, `S_SOUND` carries sounds and now a host timestamp, and `S_MOVES_FULL` also goes out empty as a clock heartbeat); a build with another protocol is refused at connect.
* Datagrams with ball records are cut at 900 bytes (the transport refuses more than 1000, which used to drop updates silently
  when many balls moved at once).

**Caveats**
* Not run on Windows or on a real network: only loopback and the Python master on this machine, and the master only over
  plain HTTP (the TLS client is not compiled in the sandbox). A symmetric NAT on both sides
  still needs the relay.
* Sounds and target effects the host's scripts start are sent (see "Other players' orbs and effects on a client"). Every
  sound goes reliably and in order, so none is lost on a lossy link and a loop is neither lost nor left running. A per-player
  one-shot carries the host's time; a client drops it when it arrives more than 1.5 s late (a sound that old is noise, not
  feedback), so a stall does not replay a burst of old effects.
* **Cheating and trust.** A host runs the game, so what a client sees is the host's word, and a host can post a *result* of its
  own. Nothing in the game itself can prove otherwise (that would need every client to re-run the whole simulation); what limits
  it is on the rank server, in layers:
  * the ticket stops a *player* from posing as another account; a result may only name players the master really brokered into
    the reporter's game (`joins`, failure code 8); every score is under the ceilings the server computes from the course; an
    administrator can void a match (Matches page) and restore it.
  * **Witness reports.** At the end of a match every joined client that is not the host sends the scores *it saw* (verb `witness`,
    `rankServer::postWitness`, called from `clientMatchOver`; not in solo play, as host, or with a bot). The server compares them
    with the host's result by player name when the result arrives (or when the witness arrives later, within
    `witness_window_seconds`). A result that a witness contradicts is marked *disputed* (shown on the Matches page with what each
    side said). It is taken back by itself only when at least `witness_void_min_disagreeing` (default 2) *independent* players
    contradict it and outnumber those who agree: independent means one voice per network address, never the host's own address,
    and not a player whose disagreements an administrator has overturned `witness_strike_limit` times within
    `witness_strike_days`. With one voice it is only flagged. Witnesses are rate-limited per account
    (`witness_per_account_per_min`) and a witness row is dropped after an hour.
  * **Restore.** A void (by hand or by the witnesses) keeps a snapshot of the players' rows. *Restore* on the Matches page puts
    the records and ratings back exactly, marks the match "looked at by an administrator" so it is not taken back again, and gives
    each player who disagreed a strike. Matches voided before this existed cannot be restored.
  * **A limit on what a lying host can give.** Within 24 hours, one host's games may give one account at most
    `rating_gain_cap_per_host_per_day` rating points (default 320; 0 = off). A match that would go over is still recorded (scores,
    records) but moves no ratings, and is marked on the page. This bounds what a host that shows its clients the same false scores
    it posts (so nobody witnesses anything else), or two friends passing wins to each other, can gain.
  * **Hosts worth a look.** The Matches page lists hosts that in `host_flag_days` days won at least `host_flag_win_percent` % of
    their own matches (with at least `host_flag_min_matches`), had `host_flag_disputed` disputed matches, or hit the daily cap
    `host_flag_unrated` times.
  **What remains, honestly:** a host that lies consistently is *not detected* automatically, only limited and listed; two
  colluding players on different addresses can still void an honest match in a game of three or more until an administrator
  restores it (and then they are struck); within the cap, high-but-possible scores against real joined victims are accepted;
  and the clients still trust the host's game state. The witness logic is tested against the Python server and the real binary's
  script flow, not against real players.
* **A hostile host and the client.** What a host can make a client do is limited on the client's side: only the classes the game
  ghosts are created from a host's ghost list (never a script class), datablocks must be `...Data` classes with short names, a host
  can make a client hold at most 40,000 objects, and file names that come from a host or a mission (`FoliageFile`, a shape or
  sound file) cannot lead out of the game's folders: `..`, drive letters and absolute names outside them open nothing, and
  writes by scripts stay under the first game folder. A test damages every kind of packet a real join produces (bit flips,
  truncation, maximal lengths, noise) 6000 times in each direction (`ORBZ_FUZZ_ROUNDS=300000` for a long run) and requires that
  neither the client nor the host panics, and that the client does not fill up with objects. Commands a host sends to a client
  (`commandToClient`) still call that client's own `clientCmd...` functions by design; the scripts do not `eval` them.
* The ticket is checked against the master's clock, not the host's: when a host asks for its key (`ticketkey`) the master
  also says what time it is (`1^key^masterTime`), the host keeps the difference and applies it to the ticket's expiry. A host
  whose clock is wrong, in either direction, still accepts brokered joins (a master too old to say the time gives the old
  behaviour: the host's own clock with ten minutes of slack).
* A host that really changes its key (new install) has to be forgotten by removing its `$pref::KnownHost_...` entry.

## Other players' orbs and effects on a client

* **The shot's lift.** `GameConnection::shootBall` puts the ball at the aiming camera (up to 5 m above where it lay,
  `ball::aim_from`) and launches it from there; the host's physics really starts there. A client shows another player's orb
  rising into the flight over 160 ms from where it lay (`objs::launch_offset`) instead of snapping up. Only a lift of 0.2..5 m
  straight up is treated that way; a teleportal or a return to the start is still instant.
* **The tick clock.** The client draws the host's motion about 1.5 ticks late from a clock that follows the arrival of tick
  datagrams (`advance_phase`). A datagram of pure placements (the ball being put at the camera, no motion in it) no longer moves
  that clock, which used to put it a fraction of a tick out at the start of every shot and take seconds to recover (stalls and
  lurches). The host's half-second full snapshot is skipped for a ghost whose datagrams are arriving (it is only a repair) so it
  can no longer jolt a ball in flight.
* **Particles.** Trails, dust and splashes read the ball's velocity and flags, which a client fills in for ghost balls from
  the host's record (and from its own prediction for its own ball). Each per-tick ball record also carries what the host's
  physics did on that tick (touched the terrain, crossed the water surface, went in: `BallRec.events`). A client queues these per
  ghost (`objs::BallEvents`) and lets them off when the drawing reaches that sample, so dust and splashes come when the orb is
  seen to land, not when the datagram happens to arrive (about 1.5 ticks early), and exactly the ticks the host's physics
  flagged make them (a building does not make dust on either side). A ghost's trail follows where it is drawn, not the newest
  sample. A target's ambient and hit emitters are switched on by host scripts, so `S_FX` carries those switches to every
  client that has the ghost (and a joining client is told which targets already have their ambient emitter on).
* **Sounds.** The scripts that make sounds run only on the host, so `S_SOUND` (datagrams: a lost sound is not resent) carries
  them: `playAudio`/`stopAudio` on an object go to every client that has the object as a ghost, which plays it on its copy (same
  slot, so a new sound replaces the old, and it follows the ghost); `play2D`/`play3D` on a remote player's connection go to that
  player only and are no longer played on the host. The profile travels as its datablock name. A sound whose profile the
  client does not have is dropped there.

## Scenery effects (`crates/orbz-game/src/fx.rs`)

A mission can place grass and weeds, sun and lamp flares, snow and storms. They are ghosted like any scene object
(`fxFoliageReplicator`, `fxSunLight`, `fxLightDB`/`fxLight`, `Precipitation`, `Lightning`; their datablocks `fxLightData` and
`PrecipitationData` travel with the others), and every client draws them from the fields it has, so a client sees what
single-player sees. They are camera-facing sprites drawn after the particles; none of it touches the physics.

* **Foliage.** Blades are placed once, from the object's `Seed`, in the ring between `InnerRadius*` and `OuterRadius*`, with up to
  `FoliageRetries` tries per blade, on the terrain height (grass: `AllowOnTerrain`) or on the sea bed below a water block
  (seaweed: `AllowOnWater`), within `AllowedTerrainSlope`. The same mission gives the same blades on every machine, but not the
  same ones the original engine's random generator picked (this is not that generator). They sway when `SwayOn`, fade out at
  `ViewDistance`. Blades nearer than `ViewClosest` are not drawn and fade in over `FadeInRegion`; `SwayMagFront` makes the
  blade look shorter and longer as it nods towards the viewer, `SwaySync` sways all in step, and `LightOn` (no pack sets it)
  pulses the brightness between `MinLuminance` and `MaxLuminance` over `lightTime`. Not done: `AllowOnInteriors` and
  `AllowOnStatics` (no pack sets either: all 55 placements have both at 0, which is what is done), `AlphaCutoff` (a fixed 0.5
  cut-out is used), `UseCulling` (a speed-up only; blades are culled by distance anyway).
* **Flares.** `fxSunLight` is a corona in the sun's direction (`SunAzimuth`/`SunElevation`); `fxLightDB` shows its datablock's
  flare at the lamp. **Lamp light:** an `fxLight` with `LightOn` and a `radius` also adds light to whatever is within the radius
  (only wintersCrown, 7 lamps). It is done per pixel in both renderers from the pixel's distance to the lamp (software
  `raster.rs`, GPU fragment shader with four lamp slots; the four nearest lamps of the frame are used), so terrain, interiors and
  shapes get it alike, with a smooth falloff. A lamp brings a surface up to its own colour and no further (like any lit surface), its
  colour is the datablock's `Colour` and its strength follows `Brightness` (the missions' 50 and 200 both mean "full").
  There is no surface normal in the calculation (no shading from the angle) and no shadows. `ORBZ_NOLAMPS=1` turns it off.
* **Snow.** `Precipitation` with the snow datablock: up to `percentage * maxNumDrops` flakes in a box round the camera, one
  cell of the flake sheet each, drifting sideways at `offsetSpeed` metres a second. Rain (`type 0`, falling streaks) is implemented
  and unit tested, but no pack has a rain datablock, so it has never been seen in a real mission. Both splash where they land:
  rain as flat rings that widen and fade (on the water's surface over water), snow as small puffs, up to 140 spots within 26 m
  of the camera on the terrain; `splashes = 0` on the object turns them off (a name of this port, not the original's).
* **Storms.** `Lightning`: `strikesPerMinute` bolts (at least 520 ms apart) from the top of the storm box to the ground, a
  zig-zag line with a glow, lit for 0.42 s, a flash of the screen, the crack at the strike and the thunder after the sound's
  travel time (340 m/s, the `thunderCrash` profiles). Strikes are computed from the *host's* clock: the client estimates it
  from the `host_time` in `S_MOVES`/`S_MOVES_FULL` (an empty `S_MOVES_FULL` is sent as a heartbeat when nothing moves), so every
  player sees the same bolt at the same moment even when their own clocks differ (tested with a skewed client clock). With
  `chanceToHitTarget` a bolt may pick a target shape within `strikeRadius`; `useFog 0` bolts are drawn without fog. Scripts can call
  `strikeRandomPoint()`, `strikeObject(%obj)` (at the object's position when called; no damage, the game has none) and
  `warningFlashes()` (three dim flashes, no bolt) on the host; they are written into a field of the storm (`_strikes`, with the
  host's time) that goes to clients with the object, so everyone sees them at the same moment. No mission or script of the game
  calls them, so these are tested but have not been seen in a real game.
* **Fog.** Light that is added to the picture (flares, bolts, glows of shapes) now fades out in fog in both renderers instead of
  turning into the fog colour; a storm's bolts and the sun are brightened to make up for the haze (the original storm has fog off).
* **Foliage random numbers.** Blade positions come from the object's `Seed` with this port's own hash, so the same mission gives
  the same blades on every machine, but not the ones the original picked (its generator is not known and could not be checked).
* **Verified:** unit tests (placement, switches, view distance, foliage nod/fade/pulse, snow, snow wind, splashes, rain, sun
  direction, lamp datablock, lamp light in the software renderer, storm timing, sync under clock skew, flash, target strikes,
  script strikes and warnings and their replication, determinism, ghost replication, the fog rule), a real two-process host +
  client sweep that shows the same ghost counts for these classes on both sides, and renders with the real binary. The GPU path
  was run once here, through Mesa's software OpenGL (`llvmpipe`), on the lamp mission: the lamp light matches the software
  renderer (mean difference from the software picture the same as with lamps off). **Not verified:** the GPU path on a real graphics
  card (driver differences, speed at 2560x1080), a client in a live network game, and how any of it compares with the original
  engine side by side.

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
