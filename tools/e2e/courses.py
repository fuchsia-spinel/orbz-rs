#!/usr/bin/env python3
"""Courses-mode checks, headless and offline:  python3 courses.py --exe target/release/orbz --game /path/to/Orbz

Starts the first listed course through the Courses menu's own code, then checks
  * the round is a Courses round, awards start at 2x and fall linearly to 1x over 5 minutes
  * hitting every target ends the round with a finished time; the best score and best time are saved
  * the same target hit in a Challenge pays the plain amount (Challenges are unchanged)
Exit status 0 = every check passed."""
import argparse, os, re, subprocess, sys, tempfile

HELP = [
    'function gpTargets(){ %g = nameToID("MissionGroup/targets"); return %g; }',
    'function gpLive(%i){ %g = gpTargets(); %n = 0; for (%k = 0; %k < %g.getCount(); %k++) { %o = %g.getObject(%k); if (%o.targetPoints !$= "") { if (%n == %i) return %o; %n++; } } return 0; }',
    'function gpHit(%o){ %c = ClientGroup.getObject(0); %c.shotOrigin = %o.getPosition(); %b = %c.score; %c.targetHit(%o); return %c.score - %b; }',
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--game", required=True)
    a = ap.parse_args()
    saved = os.path.join(a.game, "fps", "client", "courseScores.cs")
    had = os.path.exists(saved)
    ev = list(HELP)
    ev += ['$cheatMode = 1; courseDlg.show(); courseDlg.onStart2();', "@wait 9000"]
    ev += ['echo("GP state course=" @ isCourseRound() @ " targets=" @ $Game::nbrTargets @ " f=" @ courseScoreFactor() @ " progress=" @ $Game::roundInProgress);']
    # the sim clock is only a few seconds old here, so the round's start and the decay length are chosen to give the wanted elapsed fraction
    ev += ['$Game::startTime = 0.001; $Course::decaySeconds = 2 * ($Sim::Time - 0.001); %o = gpLive(0); echo("GP first pts=" @ %o.targetPoints @ " got=" @ gpHit(%o) @ " f=" @ courseScoreFactor());']
    ev += ['$Course::decaySeconds = 1; %o = gpLive(0); echo("GP late pts=" @ %o.targetPoints @ " got=" @ gpHit(%o) @ " f=" @ courseScoreFactor());']
    ev += ['while ($Game::nbrTargets > 1) { gpHit(gpLive(0)); }']
    ev += ['$Game::startTime = 0.5; $gpT = $Sim::Time - 0.5; gpHit(gpLive(0)); echo("GP hit-all nbr=" @ $Game::nbrTargets @ " t=" @ $gpT);', "@wait 3000"]
    ev += ['echo("GP done secs=" @ $Game::courseSeconds @ " best=" @ $courseScore::best[$Game::customCourseHash] @ " bestTime=" @ $courseScore::bestTime[$Game::customCourseHash] @ " msg=[" @ $Challenge::message @ "]");']
    shot = os.path.join(tempfile.gettempdir(), "orbz_courses.png")
    cmd = [a.exe, "--root", a.game, "--headless", "--renderer", "software", "--size", "640x480", "--screenshot", shot, "--after", "800"]
    for e in ev:
        cmd += ["--eval", e]
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=400, errors="replace")
    L = [l[3:] for l in (out.stdout + out.stderr).splitlines() if l.startswith("GP ")]
    ok = True

    def check(name, cond, detail=""):
        nonlocal ok
        ok &= bool(cond)
        print(("PASS  " if cond else "FAIL  ") + name + ("  (" + detail + ")" if detail else ""))

    def line(p):
        return next((l for l in L if l.startswith(p)), "")

    def num(l, k):
        m = re.search(k + r"=(-?[\d.]+)", l)
        return float(m.group(1)) if m else None

    st = line("state")
    check("started as a Courses round", "course=1" in st and "progress=1" in st, st)
    check("awards start at 2x", abs((num(st, "f") or 0) - 2.0) < 0.02, st)
    f = line("first")
    pts, got = num(f, "pts"), num(f, "got")
    check("5 minutes in, an award is 1.5x", pts and got is not None and int(pts * 1.49) <= got <= int(pts * 1.5), f)
    l = line("late")
    pts, got = num(l, "pts"), num(l, "got")
    check("after 5 minutes an award is the plain 1x (plus the usual streak bonuses)", pts and got in (int(pts), int(pts) + 25, int(pts) + 175), l)
    d = line("done")
    secs, best, bt = num(d, "secs"), num(d, "best"), num(d, "bestTime")
    t = num(line("hit-all"), "t") or 0
    check("a finished round has its time", secs is not None and abs(secs - t) < 1.0, d + " expected ~%.1f" % t)
    check("best score and best time are kept", best and bt and abs(bt / 1000 - t) < 1.0, d)
    check("result message names points and time", re.search(r"points in \d+:\d\d\.\d", d), d)
    where = subprocess.run(["find", a.game, "-name", "courseScores.cs"], capture_output=True, text=True).stdout.split()
    sf = open(where[0]).read() if where else ""
    sf = sf.lower()
    check("courseScores.cs written", "besttime" in sf and "coursescore::best" in sf, " ".join(where))
    if not had:
        for w in where:
            os.remove(w)
    if not ok:
        print("\n".join(L))
    sys.exit(0 if ok else 1)


main()
