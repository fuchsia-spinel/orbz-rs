#!/usr/bin/env python3
"""Perfect-play ceiling of a Courses round, measured with the game's own scoring code (headless, offline):
   python3 maxscore.py --exe target/release/orbz --game /path/to/Orbz

Every award is taken at the 2x start of the clock, in one unbroken streak, with the farthest shot the map allows and a Money
Ball on every target. N targets are hit by re-arming one target, so N is not limited to what a course has. Prints
`N measured bound` and fails if the closed form the rank server uses ever comes out lower than what the game paid."""
import argparse, os, re, subprocess, sys, tempfile

COUNTS = [10, 50, 100, 200, 500, 1000, 2000]
TP, DIST = 300, 1480.0        # target points; shot distance used (map diagonal ~1580 m, minus the 100 m free range)
HELP = [
    'function gpTargets(){ return nameToID("MissionGroup/targets"); }',
    'function gpLive(%i){ %g = gpTargets(); %n = 0; for (%k = 0; %k < %g.getCount(); %k++) { %o = %g.getObject(%k); if (%o.targetPoints !$= "") { if (%n == %i) return %o; %n++; } } return 0; }',
    # N hits in one streak (a Money Ball doubles each target's points, a shot origin DIST away pays the distance bonus)
    'function gpRun(%n, %tp, %dist){ %c = ClientGroup.getObject(0); %c.score = 0; %c.conTargHit = 0; %c.targetsHit = 0; $Game::nbrTargets = 100000; $Game::startTime = $Sim::Time; '
    '%o = gpLive(0); for (%i = 0; %i < %n; %i++) { %o.targetPoints = %tp * 2; %c.targetsHit = 1; %pos = %o.getPosition(); %c.shotOrigin = VectorAdd(%pos, %dist SPC "0 0"); %c.targetHit(%o); } return %c.score; }',
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--game", required=True)
    a = ap.parse_args()
    ev = list(HELP)
    ev += ['$cheatMode = 1; courseDlg.show(); courseDlg.onStart2();', "@wait 9000"]
    for n in COUNTS:
        # targetHit sees `targetsHit` as the number hit by this shot: 1 = no multi-hit bonus; the dist test is exact
        ev += ['echo("GP n=%d got=" @ gpRun(%d, %d, %f) @ " f=" @ courseScoreFactor());' % (n, n, TP, DIST + 100)]
    shot = os.path.join(tempfile.gettempdir(), "orbz_maxscore.png")
    cmd = [a.exe, "--root", a.game, "--headless", "--renderer", "software", "--size", "640x480", "--screenshot", shot, "--after", "800"]
    for e in ev:
        cmd += ["--eval", e]
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=500, errors="replace")
    rows = []
    for l in (out.stdout + out.stderr).splitlines():
        m = re.match(r"GP n=(\d+) got=(-?\d+) f=([\d.]+)", l)
        if m:
            rows.append((int(m.group(1)), int(m.group(2)), float(m.group(3))))
    if not rows:
        print(out.stdout[-2000:], out.stderr[-2000:])
        sys.exit(1)
    # the server's closed form at the same settings (Money Ball = 2 x 300 points, 1580 m shot, 2x start): must match exactly
    sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "server"))
    from orbz_server.config import Config
    from orbz_server.rank import score_ceiling
    cfg = Config(score_max_target_points=2 * TP, score_max_shot_distance=int(DIST) + 100)
    ok = True
    for n, got, f in rows:
        b = score_ceiling(n, cfg, 2.0)
        ok &= got <= b
        print("N=%-5d measured=%-10d server bound=%-10d f=%.2f %s" % (n, got, b, f, "ok" if got <= b else "BOUND TOO LOW"))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
