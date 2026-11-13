#!/usr/bin/env python3
"""End to end with real processes: the real Python master (plain HTTP front, test only) + a host game + a joining game,
both running the game's own scripts: login, host from the lobby, find the game in the master's list, join, start a course, shoot."""
import subprocess, sys, os, time, re
# ORBZ_BIN: an orbz built with `--features insecure-test-transport`; ORBZ_ROOTS: os.pathsep-separated script/data roots;
# ORBZ_OUT: where the logs and screenshots go. Needs python3 for the master (server/ is found relative to this file).
ORB = os.environ["ORBZ_BIN"]
_roots = os.environ["ORBZ_ROOTS"].split(os.pathsep)
OUT = os.environ.get("ORBZ_OUT", "e2e_out"); os.makedirs(OUT, exist_ok=True)
MIS = sys.argv[1] if len(sys.argv) > 1 else "fps/data/missions/AbandonedTabernacle.mis"
SERVER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "server")

master = subprocess.Popen(["python3", f"{SERVER}/tests/plain_http_master.py"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(f"{OUT}/master.err", "w"), text=True)
ready = master.stdout.readline().split()
assert ready[0] == "READY", ready
http = ready[1]
url = f"https://127.0.0.1:{http}"
ROOTS = [a for r in _roots for a in ("--root", r)] + ["--server", url]
env = dict(os.environ, ORBZ_INSECURE_TEST_TRANSPORT="1", ORBZ_NETLOG="1")
COMMON = ["--headless", "--renderer", "software", "--size", "640x480", "--realtime", "--wait", "300"]

def login(name):
    return ("cancel(mainMenuDlg.demoTimer); Canvas.popDialog(mainMenuDlg);",  # the idle attract-mode timer of the main menu, which a real player's clicks stop
            f'$pref::Player::Name="{name}"; $Client::orsPassword="secret1"; validateAccountDlg.startProcess();', "@wait 3000",
            f'echo("LOGIN {name} id=" @ $rankServerId @ " rank=" @ $playerRank);')

port = 28555
LATE = bool(os.environ.get("E2E_LATE"))   # the course is already running when the second player joins ("In Progress" in the list)
host_evals = [*login("hostacct"),
    f'$Pref::Server::Port={port}; $Pref::Server::Name="E2E Game"; $Pref::Server::DisplayOnMaster="Always";',
    "loadLobby2();", "@wait 6000" if LATE else "@wait 12000",
    'echo("HOST lobby players=" @ $Server::PlayerCount);',
    "@wait 1000" if LATE else "@wait 12000",
    'echo("HOST before start players=" @ $Server::PlayerCount);',
    'for(%i=0;%i<ClientGroup.getCount();%i++){ %c=ClientGroup.getObject(%i); echo("WHO " @ %c.nameBase @ " id=" @ %c.rankServerId); }',
    f'commandToServer("StartMatch","{MIS}",1,"",0);', "@wait 29000" if LATE else "@wait 14000",
    'echo("HOST after start players=" @ $Server::PlayerCount);',
    'for(%i=0;%i<ClientGroup.getCount();%i++){ %c=ClientGroup.getObject(%i); echo("HOSTBALL " @ %c.nameBase @ " " @ %c.Ball @ " " @ %c.Ball.getPosition()); }',
    'echo("CROSSHAIR " @ crossHairHud.visible);',
    'orbzInput("mouse","button0",1);', "@wait 100", 'orbzInput("mouse","button0",0);', "@wait 900",   # first click starts the power meter
    'echo("POWERBAR " @ powerBarHud.visible);',
    'orbzInput("mouse","button0",1);', "@wait 100", 'orbzInput("mouse","button0",0);', "@wait 1200",  # second click shoots
    'for(%i=0;%i<ClientGroup.getCount();%i++){ %c=ClientGroup.getObject(%i); echo("HOSTBALL2 " @ %c.nameBase @ " " @ %c.Ball @ " " @ %c.Ball.getPosition()); }',
    "@wait 4000",
    'for(%i=0;%i<ClientGroup.getCount();%i++){ %c=ClientGroup.getObject(%i); echo("HOSTBALL3 " @ %c.nameBase @ " " @ %c.Ball @ " " @ %c.Ball.getPosition()); }',
    "@wait 12000"]
CFN = r'''function ghostBalls(%tag){ for(%i=1073741824;%i<1073741824+9000;%i++){ if(isObject(%i)){ if(%i.getClassName() $= "Ball") echo(%tag @ " " @ %i @ " " @ %i.getPosition()); } } }'''
client_evals = [CFN, *login("clientacct"),
    'masterServer_query("echo(\\"QDONE\\");", 0, 0, "Any", "Internet", "Any");', "@wait 9000",
    'echo("QUERY count=" @ $masterServer_count @ " name0=" @ $masterServer_name[0] @ " addr0=" @ $masterServer_address[0] @ " status0=" @ $masterServer_status[0] @ " players0=" @ $masterServer_playerCount[0]);',
    'connectToLobby($masterServer_address[0], "", $masterServer_status[0]);', "@wait 9000",
    'echo("CLIENT joined conn=" @ isObject(ServerConnection));',
    "@wait 12000",
    'ghostBalls("CLIENTBALL");',
    'echo("CROSSHAIR " @ crossHairHud.visible);',
    'orbzInput("mouse","button0",1);', "@wait 100", 'orbzInput("mouse","button0",0);', "@wait 900",   # first click starts the power meter
    'echo("POWERBAR " @ powerBarHud.visible);',
    'orbzInput("mouse","button0",1);', "@wait 100", 'orbzInput("mouse","button0",0);', "@wait 1200",  # second click shoots
    'ghostBalls("CLIENTBALL2");', "@wait 4000", 'ghostBalls("CLIENTBALL3");', "@wait 10000", 'ghostBalls("CLIENTBALL4");', "@wait 6000"]

def cmd(name, evals):
    c = [ORB, *ROOTS, *COMMON, "--screenshot", f"{OUT}/{name}.png"]
    for e in evals: c += ["--eval", e]
    return c
procs = []
try:
    hp = subprocess.Popen(cmd("host", host_evals), stdout=open(f"{OUT}/host.log", "w"), stderr=subprocess.STDOUT, env=env)
    time.sleep(2)
    cp = subprocess.Popen(cmd("client", client_evals), stdout=open(f"{OUT}/client.log", "w"), stderr=subprocess.STDOUT, env=env)
    for p in (cp, hp):
        try: p.wait(timeout=240)
        except subprocess.TimeoutExpired: p.kill()
finally:
    master.stdin.close(); master.wait(timeout=10)

def lines(n, prefix):
    return [l.split() for l in open(f"{OUT}/{n}.log", errors="replace") if l.split()[:1] == [prefix]]
failures = []
def check(ok, what):
    print(("PASS " if ok else "FAIL ") + what)
    if not ok: failures.append(what)
check(any(l[1] == "hostacct" and l[2] == "id=1" for l in lines("host", "LOGIN")), "the host logged in with its account")
check(any(l[1] == "clientacct" and l[2] == "id=2" for l in lines("client", "LOGIN")), "the joining player logged in with its account")
q = lines("client", "QUERY")
check(bool(q) and q[0][1] == "count=1" and "E2E" in " ".join(q[0]), "the master listed the hosted game and the joiner found it")
check(bool(lines("client", "CLIENT")) and lines("client", "CLIENT")[0][2] == "conn=1", "the joiner connected")
check(any("players=2" in " ".join(l) for l in lines("host", "HOST")), "the host counted two players")
hb = {n: lines("host", n) for n in ("HOSTBALL", "HOSTBALL3")}
def pos(l): return tuple(round(float(x), 1) for x in l[-3:])
last = [pos(l) for l in lines("client", "CLIENTBALL4")]
if LATE:
    # the game's scripts make a player who joins a running round a spectator: one ball, the host's
    host_ball = [pos(l) for l in hb["HOSTBALL3"] if l[1] == "hostacct"]
    check(len(host_ball) == 1 and host_ball[0] != pos([l for l in hb["HOSTBALL"] if l[1] == "hostacct"][0]), "the host's shot moved its ball")
    check(host_ball and last == host_ball, "the player who joined a running round sees the host's ball where the host has it")
else:
    check(len(hb["HOSTBALL3"]) == 2, "the host has a ball for each player")
    final_host = {l[1]: pos(l) for l in hb["HOSTBALL3"]}
    start_host = {l[1]: pos(l) for l in hb["HOSTBALL"]}
    check(len(final_host) == 2 and all(final_host[k] != start_host.get(k) for k in final_host), "both players' shots moved their balls on the host")
    check(sorted(last) == sorted(final_host.values()), "the joiner's ghosts of both balls end where the host has them")
# the master vouched for the joiner: the host has it under the account the master logged in
check(any(l[1:3] == ["clientacct", "id=2"] for l in lines("host", "WHO")), "the host knows the joiner as the master's account 2 (from the signed join ticket)")
print("RESULT", "FAILED" if failures else "OK")
sys.exit(1 if failures else 0)
