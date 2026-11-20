# orbz-server: ranking + master server in one process

Merges your `orbz-rankserver` (PHP) and `orbz-master` (UDP) into a single stdlib-only Python program (CI runs 3.12 and 3.13)
(scrypt needs OpenSSL, which every normal Python build has). **HTTPS only. Everything except the four sign-in/start-up
requests needs a login session.**

    python -m orbz_server gen-cert --out certs                 # development certificate (needs the openssl tool)
    cp orbz-server.example.json my.json                        # set tls_cert / tls_key / db_path
    python -m orbz_server --config my.json serve
    python -m orbz_server --config my.json check --url https://localhost:8443 --ca certs/ca.pem --name someone

`serve` refuses to start without `tls_cert` + `tls_key`. There is no plain-HTTP listener and no switch to add one.

## Docker
`Dockerfile` (this folder) builds the server; `deploy/docker-compose.yml` runs it behind a Caddy reverse proxy that handles the Let's Encrypt
certificate. Steps for a DigitalOcean droplet, the firewall, backups and what was and was not tested: `docs/CLOUD.md`, section "Docker + reverse proxy".

## What the game does (orbz-rs client)
1. `orbz --server https://orbz.example.com:8443` (or `ORBZ_SERVER`, or `$pref::Net::RankServer`). The engine only accepts
   `https://` targets, verifies chain + host name, TLS 1.2/1.3. A private CA is supplied with `--ca-file`.
2. The in-game sign-in sends `validate^name^password` (or `create^...`). The reply `1^id^rank^TOKEN` carries a session token;
   the patched `rankServer.cs` hands it to the engine (`setAuthToken`) and passes `1^id^rank` on to the game as before.
3. From then on the engine adds `Authorization: Bearer TOKEN` to requests to that host:port, and to nothing else.
   Scripts cannot read the token back.

## Access rules
| path | verbs | login needed |
|---|---|---|
| `/v2/rank` | `create`, `validate`, `getpass`, `ver` | no (they are how you get in; `ver` can be gated: `public_version_check: false`) |
| `/v2/rank` | `logout`, `whoami`, `rank`, `range`, `lookup`, `score`, `result`, `witness`, `getmap`, `msgs`, `chgpass`, `chgemail` | **yes** |
| `/v2/master` | `types`, `list`, `heartbeat`, `unlist`, `listed` | **yes** |

Missing / invalid / expired token -> HTTP 401 with body `Response: 0^8`. `chgpass`, `chgemail` and posting a solo score now
require that the id in the request is the logged-in player (the old rule "same IP as the last login" is gone).

Sessions: random 256-bit tokens, only the SHA-256 is stored; idle timeout 12 h, absolute 7 days, max 5 per player; logout,
password change (other sessions), disabling or deleting an account revoke them.

## Master server over HTTPS
* A hosting player's game calls `heartbeat^<gamePort>` (authenticated). The master then **verifies over UDP exactly like
  before**: it sends the type-10 details request to `ip:port` (ip = the HTTPS peer address) and lists the server only after a
  type-12 reply with the echoed random key arrives from that address. The UDP socket (`udp_port`, default 28002) takes only
  those replies and the NAT bind/relay packets below; list/type requests over UDP are dropped, so clients cannot bypass the login.
* Clients call `list^gameType^missionType^minPlayers^maxPlayers^regionMask^version^filterFlags^maxBots^minCpu^buddy,buddy`
  (all optional) and get `1^count^ip^port^ip^port...`; `types` returns `1^nGameTypes^...^nMissionTypes^...`. Filters are the
  ones of the old master. The game then pings the listed servers directly (UDP), as before.
* Limits: 3 servers per account, 8 per IP (configurable); a server address is owned by the account that registered it.
* `unlist^port` removes your server, `listed^port` -> `1^0|1` tells whether verification finished.
* Firewall: TCP `https_port` in; UDP `udp_port` must be able to receive the game servers' replies; hosts need their game UDP
  port reachable (the master tests it).

### Behind a NAT (`orbz_server/nat.py`)
Hosting from the in-game menu works without port forwarding: the master brokers a UDP hole punch.
* The host's game socket sends `NAT_BIND` (random 64-bit nonce) to the master's UDP port every 10 s; the master answers
  `NAT_BOUND` with the address and port it saw (the router's mapping). Joining clients do the same from their own socket.
  `natinfo` -> `1^udpPort^yourAddress` tells a client where to send it (`udp_public_port` if a port mapping sits in front).
* `heartbeat^port^nonce` lists the host under its mapping (the nonce must have been bound from the same public address as
  the HTTPS request); `unlist^port^nonce` / `listed^port^nonce` refer to it the same way. The master verifies and asks the
  host for its name and mission (ping 14/16 and game-info 18/20) from its own UDP socket, through the hole the bind opened.
* `listi^...` takes the arguments of `list` and returns the details of every listed game After the entries come `k` and one host key (hex, empty when unknown) for each, so a browser that also finds a game on the LAN, or under another address, can tell it is the same game; older clients stop reading before it.
* One host key is one game per account: when a listing's host key is learnt (from the game's own answer) every other listing of the same account with that key is dropped, so a game that was restarted, or never sent `unlist`, does not stay listed beside its new entry. Listings also expire after `master_timeout` (default now 300 s; heartbeats come every 120 s).
  (`ip^port^nat^name^version^gameType^missionType^missionName^status^players^max^bots^cpu^rttMs^info`), so a browser can show
  hosts that do not answer a direct ping. `rttMs` is the host's round trip to the master.
* `punch^ip^port^clientNonce` -> `1^token^hostIp^hostPort^relayOffered^hostKey^ticket`: `ticket` (`expiry.accountId.rank.nameHex.mac`) is the master's signed statement of who the joining client is, for the host to check (see `ticketkey` below); `hostKey` (64 hex characters, empty if the host did not announce one) is the host's public key for the encrypted game connection, which the master read from the host's answer to its verification probe (a `K` + 32 bytes trailer on the game-info response); the master sends the host `NAT_PUNCH` (token and the
  client's mapping) over UDP, both sides send `NAT_HELLO` to each other at once and the first one through opens the path.
* `ticketkey^port[^nonce]` -> `1^keyHex^masterTime`: the key a host checks join tickets with, for its own listing only. It is `HMAC(secret, owner|ip|port)` with a secret the server makes on first start and keeps in the `meta` table, so a restart does not invalidate it. The ticket's MAC covers the NAT session token, so it cannot be reused for another session or another host. `ticket_ttl` (seconds, default 300 in the config class) bounds its life. `masterTime` (Unix seconds) lets the host check the ticket against the master's clock, so a host whose own clock is off still accepts joins (older hosts ignore the extra field and keep ten minutes of slack on their own clock).
* **Who joined whom.** Every `punch` the master brokers is recorded (`joins`: host account, player account, time). `result` then refuses (failure **8**) a result that names a player the reporter was never brokered together with in the last `join_valid_seconds` (default 86400), when `result_players_must_have_joined` is true (the default). This is what stops a host from posting results for accounts that never played with it. It does not stop a host from posting inflated-but-possible scores for players who really did join, or from making up results for guests.
* Relay fallback (`nat_relay`, default on): when punching fails (symmetric NAT) both sides send `NAT_RELAY` (token + payload)
  to the master, which forwards between the two mappings it bound for that session. Capped at `nat_relay_kbps` (256) per
  session and 1400-byte packets, ends after `nat_relay_idle` (60 s) without packets. Costs the master bandwidth; set
  `nat_relay: false` to refuse it.
* Abuse limits: binds 20 per second per address (`nat_binds_per_ip_per_sec`), 50000 live binds, 2000 sessions, 12 punches per
  account per minute, a nonce cannot be re-bound from another address within 30 s, relay only between the two bound mappings
  of a session created by an authenticated `punch`. UDP types 30 (bind) and 34 (relay) are the only requests the UDP socket takes.
* Not covered: two players behind the same router (the router would have to loop packets back); use the LAN list.

### Course high scores
* `cscore^hash^courseName^playerId^score[^ms]` -> `1^verified^yourBest^count^(score^name)*count^yourBestMs^m^(ms^name)*m`
  (score 0 / empty = just read the boards). `ms` is the time a round that hit every target took (1 s to 24 h, else `0^2`); the
  fastest time per player is kept, independent of the score. In the game, points in Courses mode start at twice their usual value
  and fall to the usual value over five minutes (`$Course::startMultiplier`, `endMultiplier`, `decaySeconds` in `ext/courses.cs`).
* A course is identified by `hash`, a SHA-256 over the mission file and every terrain, interior, shape and script file it
  references (`coursehash.py`, same algorithm as the game's `getCourseHash`), so a modified copy is a different course with its
  own board. `courses_mode: strict` accepts scores only for courses on the verified list; `learn` adds a course the first time a
  score for an unknown hash arrives (use it only while seeding).
* `admin courses import <dir> [--extra <dir>]` hashes every course of a game or course-pack directory and adds it;
  `admin courses list|approve|delete|scores`.

## Web site (`orbz_server/web.py`)
The same HTTPS port serves a read-only site: a home page about the port, the Player Ranks, every Solo challenge's board
(`/solo/<n>`, counted from 1 like "Challenge #n"), every verified course's board, a page per player (`/player/<id>`: current rank,
rating, every personal best with its place and a link to that board) and a name search. Every player name shown anywhere links to
that player's page. It is plain HTML and one stylesheet: **no JavaScript**, a `Content-Security-Policy` of `default-src 'none'`
(pictures and the stylesheet from this site only, no script of any kind can run, no inline styles), `nosniff`, no referrer.
* **Address checking.** The whole request target must be short and in a small safe alphabet, the path must match a page exactly,
  each page accepts only its own query parameters (`page` = 1-9999, `name` = 1-32 bytes without control characters), each once;
  anything else gets a plain 400/404 that never repeats what was sent, before any database access. Ids are digits, course
  digests are 64 lower-case hex digits. Every value written into a page is HTML-escaped. Only GET and HEAD are answered.
* **Load.** Finished pages are cached for 10 s, pages are limited to 300 per minute per address (`web_*` settings), the pictures
  are held in memory; measured about 1 ms of CPU per request including the TLS handshake.
* **Artwork.** The game's pictures are not part of this package (their licence does not allow passing them on). On a machine that has
  the game run `python -m orbz_server --config my.json web-assets <game folder> [--extra <course pack folder>]`: it copies the
  logo, backdrop, medal stars, menu buttons and one picture per course (shrunk to thumbnails if Pillow is installed) into `web_dir`
  with a `catalog.json` of challenge medals and course names, and the site picks them up at the next start. Copy `web_dir` to the server if it
  runs elsewhere. Without it the site works with text only. Only files on a fixed list inside `web_dir/img` are ever served.
* Settings: `web_enabled`, `web_dir`, `web_site_name`, `public_url` (shown to players as the `server =` line), `web_download_url`,
  `web_page_size`, `web_cache_seconds`, `web_requests_per_minute`. `web_enabled: false` removes it.
* Run it somewhere cheap: `../docs/CLOUD.md` (Oracle free tier, AWS, a $4 droplet, backups).

## Checking results: witness reports
A host posts the result of a match (`result`), so on its own it could make one up. Every *other* joined player's client therefore
also posts the final scores it saw on screen (`witness^0^count^name^score...`; the game does it from `clientMatchOver`, never in
solo play, as host or with a bot). Only a player the master brokered into that host's game (`joins`) may witness it.
* When the result and the witnesses are both in (in either order, within `witness_window_seconds`, default 120), they are compared
  by player name. A disagreement marks the match **disputed**; the Matches page shows disputed/confirmed and what each side said.
* A match a witness contradicts is marked **disputed**. It is voided by itself (ratings reversed, as with the Void button) only when
  `witness_void_min_disagreeing` (default 2) *independent* players contradict the host and outnumber those who agree. Independent:
  one voice per network address, never the host's own address, and not a player with `witness_strike_limit` (2) strikes in the
  last `witness_strike_days` (30). With one voice it is only flagged; you decide.
* **Restore** (Matches page, shown on a voided match) puts the players' rows and ratings back, marks the match as looked at so it
  is not voided again, and gives a strike to each player who disagreed. Matches voided by an older version have no snapshot and
  cannot be restored.
* `rating_gain_cap_per_host_per_day` (default 320, 0 = off): the most rating one host's games can give one account in 24 hours. A
  match over the limit is recorded but moves no ratings ("moved no ratings: the host's daily limit"). Raise it if a busy community
  server's best player reaches it honestly.
* **Hosts worth a look** (top of the Matches page): hosts that won at least `host_flag_win_percent` (90) % of their own matches
  in `host_flag_days` (7) days (at least `host_flag_min_matches`, 5), had `host_flag_disputed` (2) disputed matches, or reached the
  daily cap `host_flag_unrated` (2) times.
* `witness_per_account_per_min` (default 6) limits reports per account; witness rows are deleted after an hour. The new tables and
  columns (`witness`, `verdicts`, `witness_strikes`, `matches.disputed/unrated/snapshot`) are created or added by the server at
  start, so an existing database upgrades itself (tested with a database from before them).
* **Limits:** a host whose clients are shown the same false scores it posts is not caught by the reports: it is limited by the daily
  cap and listed under hosts worth a look. Two colluding players on different addresses can still void an honest match in a game of
  three or more until you restore it. Tested here against the server and the client scripts, not with real players.

## Administration page (`orbz_server/adminweb.py`)
`https://<your server>/admin` manages players, maps, courses and messages from a browser (same actions as the `admin` command, plus
an overview and an audit log). No JavaScript, same strict Content-Security-Policy as the public site.
* **First visit.** While there is no administrator the page shows a setup form: user name, e-mail address, password (12+ characters).
  Submitting it creates the account and signs you in. Because a freshly deployed server is reachable by everyone, the form also asks
  for a **setup code** that the server writes to its log at start (`docker compose logs orbz | grep "setup code"`, or
  `python -m orbz_server --config my.json admin-web setup-code`). `admin_setup_code_required: false` gives the literal "first visitor
  sets it up" behaviour; only use that on a private network, or be the first visitor yourself.
* **Every sign-in** is user name + password. **There is no second factor** (an e-mailed-code version was built and removed on request; an
  authenticator-app step can be added later). So the password is the whole defence: use a long, unique one, and if you always manage
  the server from the same address(es), restrict `/admin` to them in the proxy (commented example in `deploy/Caddyfile`). Failed
  sign-ins are throttled (8 per 15 min per client, 60 per hour overall), which also means a flood from many addresses can keep you out for
  up to an hour; it cannot get anyone in faster.
* Mail is optional: if `smtp_host` / `mail_from` are set, a password change sends a notice to the administrator's address. Nothing depends on it.
* Sessions: `Secure; HttpOnly; SameSite=Strict` cookies for `/admin` only, 256-bit random tokens (hashed in the database), sign-out after
  `admin_idle_minutes` (30) without a request, `admin_session_hours` (8) in total, or a change of the client's network address. Every form carries
  a CSRF token; a request whose `Origin` is not this site is refused (set `public_url` if a proxy changes the Host header). The admin pages send `Referrer-Policy: same-origin` rather than the site's `no-referrer`, because browsers send `Origin: null` on form posts under `no-referrer`; a `null` origin is only accepted when the browser also says `Sec-Fetch-Site: same-origin`. A refused post logs the reason (`docker compose logs orbz | grep admin`).
  Wrong passwords are throttled per client (IPv6: per /64) and overall. Unknown user names cost the same time as wrong passwords.
* Pages: Overview, Players (search, disable/enable, sign out, delete after typing the name), Matches (the rated matches, newest first; **Void** takes one back: the rating changes are reversed, the players' records of it are removed, the match stays listed as void and the audit log says who did it), Maps, Courses, Messages, Account (change password, sign out other
  sessions, audit log of sign-ins and every change).
* Forgotten password: `python -m orbz_server --config my.json admin-web reset` removes the administrator on the server and the
  first-visit setup starts again (`admin-web status` shows who it is). Changing the e-mail address is done the same way.
* Settings: `admin_enabled` (false removes the page; it also needs `web_enabled`), `admin_setup_code_required`,
  `admin_idle_minutes`, `admin_session_hours`, `admin_min_password`.
* Tests: `tests/test_admin_web.py` (28: setup, code limits, resend, expiry, throttling, sessions, CSRF/Origin, actions, escaping, and a run through real TLS sockets).
  **Not verified:** delivery through a real mail server (the tests capture the message), and the page in real browsers (it is plain forms; nobody has looked at it
  on a phone).

## Operations
* Backup: `python -m orbz_server --config my.json backup <file>` writes a consistent copy while the server runs. In Docker the `backup` service
  does it nightly; the monitor, alerts and updates are described in `docs/CLOUD.md`.
* Certificates: `systemctl reload orbz-server` (SIGHUP) swaps in a renewed certificate without a restart (`deploy/`).
* Admin on the command line (the web page above does the same and more; this works without a browser or mail):
  `admin players [list|disable|enable|setpass|delete|logout] <name|id>`, `admin maps [list|approve|delete]`,
  `admin messages [list|add|toggle|delete]`, `admin stats`. `setpass` reads the password from a prompt or `--password-stdin`.
* Mail for "forgot password" goes through `smtp_*` (STARTTLS, certificate verified). Without it the dialog says it could not send.
* Move your data: `python -m orbz_server --config my.json import-php path/to/rank-xxxx.sqlite`. Players, matches, scores, maps
  and messages are copied with their ids. **Passwords cannot be carried over** (bcrypt in PHP, scrypt here): players use
  "forgot password" or you run `admin players setpass`.
* Logs: one line per request (address, path, verb, `ok` or error code). Never the query, so no names or passwords.

## What is deliberately different from the two old servers
* The inner `encrypt()` layer is gone from the protocol. It could only ever be a key every client knows; TLS does the job
  properly. (`encrypt()` / `decrypt()` remain game console functions, XChaCha20-Poly1305.)
* Passwords: scrypt (N=2^14,r=8,p=1) instead of bcrypt; `^` and control characters are rejected in names/passwords because
  the `^`-separated protocol cannot carry them.
* Login-failure limits count unknown names too (name guessing is limited per address).
* Match results are accepted from any logged-in hosting account and the reporter is stored (`matches.reporter`). The server
  still cannot know whether a host reports honestly (it runs the game), so the checks only refuse the impossible: map CRC,
  duration, distinct valid ids, retry de-duplication, rate limits, plus (new) the reporter must be one of the players
  (`result_reporter_must_play`), 1..`max_rounds_per_match` rounds with at least `min_seconds_per_round` each, no negative
  scores, no more targets than `max_targets_per_round` per round, and a score no higher than the most that many target hits can
  pay (see below), no match in which nobody scored or hit anything, and a cap on how often the same group of players can be rated against each other
  (`rated_matches_per_group_per_hour`). Refusals answer `0^6` (reporter not playing), `0^7` (implausible numbers) or `0^3`.
* **Score ceilings.** A hit is worth at most target points + 25 per target already hit in the streak + 25 per 50 m of shot past
  100 m + 150 for a second target in one shot, so `n` hits cannot exceed `n*(points+150+distance) + 25*n*(n-1)/2`
  (`score_max_target_points`, `score_max_shot_distance`; the defaults leave room for Money Ball and any map). The streak term
  grows with n squared, so no flat limit works: a perfect 100-target Courses round pays 542,500 points at the 2x start and a
  200-target one over 1.5 million. Matches are checked against the target count in the posted result. Courses are checked
  against the course's own target count, stored when an administrator runs `admin courses import` (existing courses get it
  the next time they are imported), times `course_score_multiplier` (keep it equal to `$Course::startMultiplier`), plus the
  bonus-target hits a round of that length allows; a course the server has not imported uses `course_assumed_targets`.
  `tools/e2e/maxscore.py` measures perfect streaks with the game's own scoring code and checks the server's formula is not
  below them (a unit test pins the same numbers). The Challenge cap `max_solo_score` is unchanged.
* Matches that had Botz in them are never posted, and Botz have no account, so they cannot appear in any ranking.

## Known limits
* The master and rank halves are tested end to end here (103 tests incl. real TLS sockets) and the client side is tested
  against a fake server, but the Rust TLS module (`crates/orbz-net/src/tls.rs`) has not been compiled yet: the build sandbox
  could not download rustls. Run `cargo test` on your machine, then `orbz_server check` against a running server.
* The engine side of the server browser (the game calling `list` / `heartbeat`) belongs to the not-yet-ported network code
  of `orbz.exe`; the server API above is ready for it.
* The UDP details exchange is as unverified against the real game as your original master (it follows the same packet formats).

## Tests
    python -m unittest discover -s tests
