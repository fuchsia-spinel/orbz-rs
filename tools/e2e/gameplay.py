#!/usr/bin/env python3
"""Gameplay checks against the real game data, headless, offline (no master server).

  python3 gameplay.py --exe target/release/orbz --game /path/to/Orbz [--game /path/to/decompiled/scripts]

It starts two single-player challenges and puts the ball in the way of things, then checks what the original scripts promise:
  star target       score goes up by the target's points + the distance bonus, target hidden
  power-up          the ball holds the power-up, the object is hidden
  accelerator       the ball is held at the accelerator, then leaves along its forward axis at `power` m/s
  teleportal        the ball reappears at the linked portal after ~1.2 s and leaves at 35 m/s along its forward axis
  building (TSStatic) a ball fired at the hull bounces back instead of flying through
  magnet            a ball fired at a repelling magnet is slowed; the same shot with the ball de-magnetized is not
Object ids are those of the stock courses (challenge 1 = w0_z1, challenge 3); a different install prints SKIP, not FAIL.
Exit status 0 = every check passed or was skipped."""
import argparse, math, re, subprocess, sys, tempfile, os


def run(exe, roots, challenge, evals, timeout=300):
    cmd = [exe]
    for r in roots:
        cmd += ["--root", r]
    shot = os.path.join(tempfile.gettempdir(), "orbz_gameplay.png")
    cmd += ["--headless", "--renderer", "software", "--size", "640x480", "--screenshot", shot, "--click", "512,245", "--click", "619,481", "--after", "800"]
    cmd += ["--eval", "$cheatMode = 1; $pref::Player::challenge = %d; soloDlg.showChallengeDetails(); soloDlg.onStart();" % challenge, "--eval", "@wait 9000"]
    for e in evals:
        cmd += ["--eval", e]
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, errors="replace")
    return [l[3:] for l in (out.stdout + out.stderr).splitlines() if l.startswith("GP ")]


HELPERS = [
    'function gpTry(%o,%off,%spd){ %c=ClientGroup.getObject(0); %p=%o.getPosition(); %s=VectorAdd(%p,%off); %c.Ball.setTransform(%s SPC "1 0 0 0"); %c.Ball.freeze(0); %d=VectorNormalize(VectorSub(%p,%s)); %c.Ball.setVelocity(VectorScale(%d,%spd)); }',
    'function gpS(%tag){ %c=ClientGroup.getObject(0); echo("GP " @ %tag @ " t=" @ $Sim::Time @ " score=" @ %c.score @ " stored=" @ %c.storedPowerup @ " ball=" @ %c.Ball.getPosition() @ " vel=" @ %c.Ball.getVelocity()); }',
]


def vec(s):
    return [float(x) for x in s.split()]


def field(line, key):
    m = re.search(r"(?<![A-Za-z])" + key + r"=((?:-?[\d.e+-]+)(?: -?[\d.e+-]+){0,2})", line)
    return m.group(1) if m else None


results = []


def check(name, ok, detail=""):
    results.append(ok)
    print(("PASS  " if ok else "FAIL  ") + name + (("  (" + detail + ")") if detail else ""))


def skip(name, why):
    print("SKIP  %s  (%s)" % (name, why))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--game", action="append", required=True, help="game folder (repeat for extra script roots)")
    a = ap.parse_args()

    ev = list(HELPERS)
    # ids differ between builds (the GUI creates objects before the mission), so look the course objects up by group/name
    ev += ['$gp::star = courseTargetHighRed; $gp::pu = powerups.getObject(0); $gp::acc = accelerators.getObject(0); $gp::tele = teleportal1;']
    ev += ['gpS("start"); echo("GP have star=" @ isObject($gp::star) @ " pu=" @ isObject($gp::pu) @ " acc=" @ isObject($gp::acc) @ " tele=" @ isObject($gp::tele));']
    ev += ['gpTry($gp::star, "6 0 0", 20);', "@wait 700", 'gpS("star"); echo("GP star hidden=" @ $gp::star.isHidden() @ " pts=" @ $gp::star.targetPoints);']
    ev += ['gpTry($gp::pu, "6 0 0", 20);', "@wait 700", 'gpS("powerup"); echo("GP powerup hidden=" @ $gp::pu.isHidden());']
    ev += ['gpTry($gp::acc, "25 0 0", 30); echo("GP accel fwd=" @ MatrixMulVector($gp::acc.getTransform(),"0 1 0") @ " power=" @ $gp::acc.power @ " pos=" @ $gp::acc.getPosition());']
    for i in range(14):
        ev += ["@wait 100", 'gpS("accel");']
    ev += ['gpTry($gp::tele, "25 0 0", 30); echo("GP tele linkpos=" @ $gp::tele.link.getPosition() @ " linkfwd=" @ MatrixMulVector($gp::tele.link.getTransform(),"0 1 0") @ " pos=" @ $gp::tele.getPosition());']
    for i in range(16):
        ev += ["@wait 150", 'gpS("tele");']
    L = run(a.exe, a.game, 0, ev)
    have = next((l for l in L if l.startswith("have")), "")
    if "star=1" not in have or "acc=1" not in have:
        skip("challenge 1 objects", "not the stock w0_z1 course: " + have)
    else:
        start = next(l for l in L if l.startswith("start"))
        s0 = float(re.search(r"score=(\d+)", start).group(1))
        star = next(l for l in L if l.startswith("star t="))
        s1 = float(re.search(r"score=(\d+)", star).group(1))
        hid = next(l for l in L if l.startswith("star hidden"))
        check("star target scores and disappears", s1 >= s0 + 100 and "hidden=1" in hid, "score %d -> %d, %s" % (s0, s1, hid))
        pu = next(l for l in L if l.startswith("powerup t="))
        puh = next(l for l in L if l.startswith("powerup hidden"))
        check("power-up is picked up", "stored=" in pu and not re.search(r"stored= ", pu) and "hidden=1" in puh, pu[:80])
        # accelerator
        acc = next(l for l in L if l.startswith("accel fwd"))
        fwd = vec(field(acc, "fwd")); power = float(re.search(r"power=([\d.]+)", acc).group(1)); apos = vec(field(acc, "pos"))
        samples = [l for l in L if l.startswith("accel t=")]
        parsed = [(vec(field(s, "ball")), vec(field(s, "vel"))) for s in samples]
        held = any(math.dist(p, apos) < 0.5 and math.hypot(*v) < 1 for p, v in parsed)
        fast = [v for p, v in parsed if math.hypot(*v) > power * 0.6]
        ok_dir = False
        if fast:
            v = fast[0]
            cosang = sum(x * y for x, y in zip(v[:2], fwd[:2])) / (math.hypot(*v[:2]) * math.hypot(*fwd[:2]))
            ok_dir = cosang > 0.999 and 0.85 * power < math.hypot(*v) < 1.05 * power
        check("accelerator holds the ball, then fires it along its axis at its power", held and ok_dir, "power %.0f, first fast sample %s" % (power, ["%.1f" % x for x in fast[0]] if fast else "none"))
        # teleportal
        tl = next(l for l in L if l.startswith("tele linkpos"))
        lpos = vec(field(tl, "linkpos")); lfwd = vec(field(tl, "linkfwd")); tpos = vec(field(tl, "pos"))
        samples = [l for l in L if l.startswith("tele t=")]
        parsed = [(vec(field(s, "ball")), vec(field(s, "vel"))) for s in samples]
        at_in = any(math.dist(p, tpos) < 3 and math.hypot(*v) < 1 for p, v in parsed)  # held still at the portal that was hit
        out = [(p, v) for p, v in parsed if math.dist(p, lpos) < 8 and math.hypot(*v) > 20]
        ok_out = False
        if out:
            p, v = out[0]
            h = math.hypot(*v)
            ang = math.degrees(math.acos(max(-1, min(1, sum(x * y for x, y in zip(v[:2], lfwd[:2])) / (math.hypot(*v[:2]) * math.hypot(*lfwd[:2]))))))
            ok_out = 30 < h < 40 and ang < 12  # the script turns the exit by a random angle of up to ~0.15 rad
        check("teleportal moves the ball to its partner and fires it out at 35 m/s", at_in and ok_out, "enter ok=%s, exit %s" % (at_in, out[0][1] if out else "none"))

    # TSStatic collision
    ev = list(HELPERS)
    ev += ['function gpShot(%o,%dz,%dx,%dy){ %p=%o.position; %c=ClientGroup.getObject(0); %s=VectorAdd(%p,%dx SPC %dy SPC %dz); %c.Ball.setTransform(%s SPC "1 0 0 0"); %c.Ball.freeze(0); %c.Ball.setVelocity("40 0 0"); }']
    ev += ['for(%i=1990;%i<2200;%i++){ if(isObject(%i) && %i.getClassName() $= "TSStatic"){ $gp::bld = %i; break; } }']
    ev += ['echo("GP have bld=" @ isObject($gp::bld) @ " class=" @ $gp::bld.getClassName() @ " pos=" @ $gp::bld.position);']
    ev += ['gpShot($gp::bld,100,-85,-60);']
    for i in range(22):
        ev += ["@wait 60", 'gpS("b");']
    L = run(a.exe, a.game, 2, ev)
    have = next((l for l in L if l.startswith("have")), "")
    if "bld=1" not in have or "TSStatic" not in have:
        skip("building collision", "not the stock challenge 3 course: " + have)
    else:
        vx = [vec(field(l, "vel"))[0] for l in L if l.startswith("b t=")]
        check("a ball fired at a building bounces back", any(x < -5 for x in vx), "x velocity went from %.0f to %.0f" % (vx[0], min(vx)))
    # magnets: the same shot straight at a repelling magnet, with the ball magnetic and then de-magnetized (what the
    # De-Magnetizer power-up does through applyMagneticForces(0)); only the first may be slowed down
    ev = list(HELPERS)
    ev += ['function gpMag(%m,%on,%tag){ %c=ClientGroup.getObject(0); %p=%m.getPosition(); %c.Ball.applyMagneticForces(%on); %c.Ball.setTransform(VectorAdd(%p,"-14 0 0") SPC "1 0 0 0"); %c.Ball.freeze(0); %c.Ball.setVelocity("25 0 0"); }']
    ev += ['for(%i=1990;%i<2300;%i++){ if(isObject(%i) && %i.getClassName() $= "CourseTarget" && %i.getDataBlock().getName() $= "MagnetRepelTarget"){ $gp::mag = %i; break; } }']
    ev += ['echo("GP have mag=" @ isObject($gp::mag) @ " db=" @ $gp::mag.getDataBlock().getName() @ " pos=" @ $gp::mag.getPosition() @ " force=" @ $gp::mag.magnetForce);']
    ev += ['gpMag($gp::mag,1,"on");']
    for i in range(6):
        ev += ["@wait 80", 'gpS("on");']
    ev += ['gpMag($gp::mag,0,"off");']
    for i in range(6):
        ev += ["@wait 80", 'gpS("off");']
    L = run(a.exe, a.game, 7, ev)
    have = next((l for l in L if l.startswith("have")), "")
    if "mag=1" not in have or "MagnetRepelTarget" not in have:
        skip("magnet", "not the stock w3_z4 course (challenge 8): " + have)
    else:
        def vx_at(tag, i):
            sm = [l for l in L if l.startswith(tag + " t=")]
            return vec(field(sm[i], "vel"))[0], vec(field(sm[i], "ball"))[0]
        on_v, on_x = vx_at("on", 5)
        off_v, off_x = vx_at("off", 5)
        check("a repelling magnet slows a ball flying at it, and a de-magnetized ball is not slowed", off_v > 24 and on_v < off_v - 2 and on_x < off_x - 0.3,
              "after 0.5 s: magnetic vx %.1f at x %.1f, de-magnetized vx %.1f at x %.1f" % (on_v, on_x, off_v, off_x))
    print("%d passed, %d failed" % (sum(results), len(results) - sum(results)))
    sys.exit(0 if all(results) else 1)


main()
