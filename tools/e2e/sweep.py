#!/usr/bin/env python3
"""Course sweep. Per course: a host process and a client process; compare the host's ghostable scene objects with the client's ghosts."""
import subprocess, sys, os, re, time, json, glob
from concurrent.futures import ThreadPoolExecutor
# ORBZ_BIN: the orbz executable; ORBZ_ROOTS: os.pathsep-separated game script/data roots (the first one holds the course pack
# whose missions are swept); ORBZ_OUT: where logs and results.json go.
ORB = os.environ["ORBZ_BIN"]
_roots = os.environ["ORBZ_ROOTS"].split(os.pathsep)
PACK = _roots[0]
ROOTS = [a for r in _roots for a in ("--root", r)]
OUT = os.environ.get("ORBZ_OUT", "sweep_out")
os.makedirs(OUT, exist_ok=True)
CLASSES = ("terrainblock interiorinstance sky waterblock tsstatic coursetarget sun staticshape item ball particleemitternode audioemitter missionarea "
           "fxfoliagereplicator fxsunlight fxlightdb fxlight precipitation lightning").split()
HOSTFN = r'''
function hc(%g){ for(%i=0;%i<%g.getCount();%i++){ %o=%g.getObject(%i); %c=%o.getClassName(); if(%c $= "SimGroup"){ hc(%o); } else { %k=strlwr(%c); $HC[%k]++; } } }
function hostReport(){ %s=""; ''' + "".join(f'$HC["{c}"]=0; ' for c in CLASSES) + r'''
 if(isObject(MissionGroup)) hc(MissionGroup); if(isObject(MissionCleanup)) hc(MissionCleanup);
 %s="''' + "" + r'''"; ''' + "".join(f'%s=%s @ "{c}=" @ $HC["{c}"] @ " "; ' for c in CLASSES) + r'''
 echo("HOSTCOUNT " @ $Server::MissionFile @ " " @ %s); schedule(3000,0,hostReport); }
'''
CLIENTFN = r'''
function clientReport(){ ''' + "".join(f'$GC["{c}"]=0; ' for c in CLASSES) + r'''
 for(%i=1073741824;%i<1073741824+9000;%i++){ if(isObject(%i)){ %c=strlwr(%i.getClassName()); $GC[%c] = $GC[%c] + 1; } }
 %s=""; ''' + "".join(f'%s=%s @ "{c}=" @ $GC["{c}"] @ " "; ' for c in CLASSES) + r'''
 echo("CLIENTCOUNT " @ $Client::MissionFile @ " " @ %s); }
'''
def run_pair(idx_mis):
    idx, mis = idx_mis
    port = 28200 + idx
    tag = os.path.basename(mis).replace(".mis", "")
    hostlog, clog = f"{OUT}/{tag}.host.log", f"{OUT}/{tag}.client.log"
    t0 = time.time()
    hostcmd = [ORB, *ROOTS, "--headless", "--renderer", "software", "--size", "320x240", "--realtime", "--screenshot", f"{OUT}/{tag}.host.png", "--wait", "300",
               "--eval", f"$Pref::Server::Port={port}; $Pref::Server::Name=\"sweep\"; createServer(\"Multiplayer\",\"fps/data/missions/lobby.mis\");",
               "--eval", HOSTFN, "--eval", "hostReport();", "--eval", "@wait 90000"]
    clientcmd = [ORB, *ROOTS, "--headless", "--renderer", "software", "--size", "320x240", "--realtime", "--screenshot", f"{OUT}/{tag}.client.png", "--wait", "300",
                 "--eval", CLIENTFN,
                 "--eval", f'connect("IP:127.0.0.1:{port}","","Sweeper",0,0);', "--eval", "@wait 6000",
                 "--eval", f'commandToServer("StartMatch","{mis}",1,"",0);', "--eval", "@wait 8000", "--eval", "clientReport();", "--eval", "@wait 4000", "--eval", "clientReport();", "--eval", "@wait 4000", "--eval", "clientReport();", "--eval", "@wait 4000", "--eval", "clientReport();", "--eval", "@wait 300"]
    env = dict(os.environ)
    with open(hostlog, "w") as hl, open(clog, "w") as cl:
        h = subprocess.Popen(hostcmd, stdout=hl, stderr=subprocess.STDOUT, env=env)
        time.sleep(7)
        c = subprocess.Popen(clientcmd, stdout=cl, stderr=subprocess.STDOUT, env=env)
        try:
            c.wait(timeout=150)
        except subprocess.TimeoutExpired:
            c.kill()
        h.kill(); h.wait()
    htxt, ctxt = open(hostlog, errors="replace").read(), open(clog, errors="replace").read()
    hl_lines = [l for l in htxt.splitlines() if l.startswith("HOSTCOUNT")]
    cl_lines = [l for l in ctxt.splitlines() if l.startswith("CLIENTCOUNT")]
    def parse(l):
        return {k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", l)}
    res = {"course": tag, "secs": round(time.time() - t0), "ok": False}
    nz = lambda l: any(int(v) for v in re.findall(r"=(\d+)", l))
    hl_lines = [l for l in hl_lines if nz(l)]
    cl_lines = [l for l in cl_lines if nz(l)]
    hmatch = [l for l in hl_lines if mis in l]
    if not hmatch: res["problem"] = "host never loaded the course"
    elif not cl_lines: res["problem"] = "client printed no count (did not finish loading?)"
    else:
        hc, cc = parse(hmatch[-1]), parse(cl_lines[-1])
        res["host"], res["client"] = hc, cc
        # the client also has its own camera and the ball of every player; compare the mission's classes
        diff = {k: (hc.get(k, 0), cc.get(k, 0)) for k in CLASSES if hc.get(k, 0) != cc.get(k, 0)}
        res["diff"] = diff
        res["ok"] = not diff
    errs = [l for l in ctxt.splitlines() if l.startswith("error") and "Missing file: common/defaults" not in l and "highScores" not in l and "rankServer" not in l and "animatealpha" not in l]
    res["client_errors"] = errs[:6]
    return res

if __name__ == "__main__":
    only = sys.argv[1:]
    mis = sorted(glob.glob(PACK + "/fps/data/missions/*.mis"))
    mis = [os.path.relpath(m, PACK) for m in mis]
    if only: mis = [m for m in mis if any(o in m for o in only)]
    results = []
    with ThreadPoolExecutor(max_workers=2) as ex:
        for r in ex.map(run_pair, list(enumerate(mis))):
            results.append(r)
            print(json.dumps(r), flush=True)
    json.dump(results, open(f"{OUT}/results.json", "w"), indent=1)
    print("OK", sum(1 for r in results if r["ok"]), "of", len(results))
