# End-to-end tools (real processes)

These run the real game (its own scripts) in several headless processes. They need the game's scripts and data, which are not
part of this repository, so they are not part of `cargo test`.

    cargo build --release --features insecure-test-transport      # a test-only build, see below
    export ORBZ_BIN=target/release/orbz
    export ORBZ_ROOTS=/path/to/coursepack:/path/to/orbz_scripts:/path/to/Orbz    # os.pathsep-separated, course pack first

* `gameplay.py --exe orbz --game DIR [--game SCRIPTS]`: single-player, no master. Puts the ball in the way of a star target, a power-up, an accelerator, a teleportal, a building and a magnet-repel target (compared against the same shot with the magnet effect removed) and checks what the scripts promise (needs the real game folder; prints SKIP for a different course set).
* `e2e.py [mission]`: starts the real Python master, then a host game and a joining game. Both log in with an account name and
  password through the game's own validation script, the host opens a lobby (and is listed by the master), the second game
  queries the master's list and joins the listed game over the brokered path, the host starts a course and both players shoot
  with real mouse input. It checks that each player's ball ends where the host has it. Exit code 0 if everything holds.
* `e2e_match.py [mission]`: the match lifecycle (late join as a spectator, round 2 under a connected client, match end, lobby, a
  second match with both players, the result posted to the rank service). About three minutes.
* `sweep.py [name ...]`: for every course of the pack (or those whose file name contains one of the names) a host process starts
  the course for a joining client; the number of each ghosted class on the host is compared with the number of ghosts the client
  has. Writes `results.json` and one log per process into `ORBZ_OUT`.

`insecure-test-transport` makes the game reach the master over plain HTTP when `ORBZ_INSECURE_TEST_TRANSPORT=1` is set, because
the test master (`server/tests/plain_http_master.py`) has no TLS. No release build enables it, and without the environment
variable it does nothing.
