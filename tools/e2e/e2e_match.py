#!/usr/bin/env python3
"""End to end, whole match lifecycle with real processes and the real Python master (see README):
  A  the host starts a two-round match alone; a second player joins during round 1 (the game's scripts make that player a
     spectator), round 1 ends, round 2 loads (the mission is torn down and rebuilt under the connected client), the match ends;
  B  both return to the lobby, the host starts a new match: now the second player gets a ball too; the match ends and the
     host posts the result to the master's rank service.
Rounds are ended from the host's console (`endRound(0)`), the same call the game's own timers make. Takes about three minutes."""
import subprocess, sys, os, time, re
ORB = os.environ["ORBZ_BIN"]
_roots = os.environ["ORBZ_ROOTS"].split(os.pathsep)
OUT = os.environ.get("ORBZ_OUT", "e2e_match_out"); os.makedirs(OUT, exist_ok=True)
MIS = sys.argv[1] if len(sys.argv) > 1 else "fps/data/missions/AbandonedTabernacle.mis"
SERVER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "server")
LOG = f"{OUT}/master_posts.log"
open(LOG, "w").close()
master = subprocess.Popen(["python3", f"{SERVER}/tests/plain_http_master.py", "--log", LOG], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=open(f"{OUT}/master.err", "w"), text=True)
ready = master.stdout.readline().split()
assert ready[0] == "READY", ready
url = f"https://127.0.0.1:{ready[1]}"
ROOTS = [a for r in _roots for a in ("--root", r)] + ["--server", url]
env = dict(os.environ, ORBZ_INSECURE_TEST_TRANSPORT="1", ORBZ_NETLOG="1")
COMMON = ["--headless", "--renderer", "software", "--size", "320x240", "--realtime", "--wait", "300"]
port = 28556

def login(name):
    return ("cancel(mainMenuDlg.demoTimer); Canvas.popDialog(mainMenuDlg);",
            f'$pref::Player::Name="{name}"; $Client::orsPassword="secret1"; validateAccountDlg.startProcess();', "@wait 3000",
            f'echo("LOGIN {name} id=" @ $rankServerId);')

HFN = r'''function hs(%tag){ echo("HSMATCH " @ %tag @ " inprog=" @ $Game::matchInProgress @ " round=" @ $Game::currentRound @ " n=" @ ClientGroup.getCount());
 for(%i=0;%i<ClientGroup.getCount();%i++){ %c=ClientGroup.getObject(%i); echo("HS " @ %tag @ " " @ %c.nameBase @ " spec=" @ %c.spectator @ " ball=" @ isObject(%c.Ball)); } }'''
CFN = r'''function cs(%tag){ %n=0; for(%i=1073741824;%i<1073741824+9000;%i++){ if(isObject(%i)){ if(%i.getClassName() $= "Ball") %n++; } }
 echo("CS " @ %tag @ " balls=" @ %n @ " conn=" @ isObject(ServerConnection) @ " mission=" @ $Client::MissionFile); }'''
H = [HFN, *login("hostacct"), f'$Pref::Server::Port={port}; $Pref::Server::Name="E2E Match"; $Pref::Server::DisplayOnMaster="Always";',
     "loadLobby2();", "@wait 6000",
     f'commandToServer("StartMatch","{MIS}",2,"",0);', "@wait 28000",
     'hs("A-round1");', 'endRound(0);', "@wait 30000",
     'hs("A-round2");', "@wait 3000", 'endRound(0);', "@wait 3000", 'hs("A-over");',
     'commandToServer("returnToLobby");', "@wait 14000", 'hs("B-lobby");',
     f'commandToServer("StartMatch","{MIS}",1,"",0);', "@wait 30000", 'hs("B-round1");',
     "@wait 25000", 'endRound(0);', "@wait 8000", 'hs("B-over");', "@wait 6000"]
C = [CFN, *login("clientacct"),
     'masterServer_query("echo(\\"QDONE\\");", 0, 0, "Any", "Internet", "Any");', "@wait 9000",
     'connectToLobby($masterServer_address[0], "", $masterServer_status[0]);', "@wait 10000", 'echo("CLIENT joined conn=" @ isObject(ServerConnection));',
     "@wait 10000", 'cs("A-round1");', "@wait 34000", 'cs("A-round2");',
     "@wait 22000", 'cs("B-lobby");', "@wait 32000", 'cs("B-round1");', "@wait 40000", 'cs("B-over");', "@wait 3000"]

def cmd(name, evals):
    c = [ORB, *ROOTS, *COMMON, "--screenshot", f"{OUT}/{name}.png"]
    for e in evals: c += ["--eval", e]
    return c
try:
    hp = subprocess.Popen(cmd("host", H), stdout=open(f"{OUT}/host.log", "w"), stderr=subprocess.STDOUT, env=env)
    time.sleep(2)
    cp = subprocess.Popen(cmd("client", C), stdout=open(f"{OUT}/client.log", "w"), stderr=subprocess.STDOUT, env=env)
    for p in (cp, hp):
        try: p.wait(timeout=400)
        except subprocess.TimeoutExpired: p.kill()
finally:
    master.stdin.close(); master.wait(timeout=10)

def lines(n, prefix):
    return [l.split() for l in open(f"{OUT}/{n}.log", errors="replace") if l.split()[:1] == [prefix]]
def kv(l, key):
    for x in l:
        if x.startswith(key + "="): return x.split("=", 1)[1]
failures = []
def check(ok, what):
    print(("PASS " if ok else "FAIL ") + what)
    if not ok: failures.append(what)
hs = {}
for l in lines("host", "HS"): hs[(l[1], l[2])] = (kv(l, "spec"), kv(l, "ball"))
hm = {l[1]: l for l in lines("host", "HSMATCH")}
cs = {l[1]: l for l in lines("client", "CS")}
check(any(l[1] == "clientacct" for l in lines("client", "LOGIN")), "both players logged in")
check(hs.get(("A-round1", "clientacct")) == ("1", "0") and hs.get(("A-round1", "hostacct")) == ("0", "1"),
      "round 1: the player who joined mid-round is a spectator without a ball, the host has one")
check(kv(cs.get("A-round1", []), "balls") == "1" and kv(cs.get("A-round1", []), "conn") == "1", "round 1: the spectator sees the host's ball")
check(kv(hm.get("A-round2", []), "round") == "2" and hs.get(("A-round2", "clientacct")) == ("1", "0") and hs.get(("A-round2", "hostacct")) == ("0", "1"),
      "round 2 loaded with the same two connected; the late player is still a spectator (the game's scripts decide that per match)")
check(kv(cs.get("A-round2", []), "balls") == "1" and kv(cs.get("A-round2", []), "conn") == "1", "round 2: the client rebuilt its scene and sees the host's ball")
check(kv(hm.get("A-over", []), "inprog") == "0", "the match ended")
check("lobby" in " ".join(cs.get("B-lobby", [])) and kv(hm.get("B-lobby", []), "n") == "2", "back in the lobby with both players")
check(hs.get(("B-round1", "clientacct")) == ("0", "1") and hs.get(("B-round1", "hostacct")) == ("0", "1"), "new match: both players have a ball")
check(kv(cs.get("B-round1", []), "balls") == "2", "new match: the client sees both balls")
posts = [l.strip() for l in open(LOG)]
print("master saw:", posts)
# nobody shoots in this run, and the rank service refuses a match in which nothing happened (7); what matters here is that the host posted
# both accounts (a player the master did not bring in would be refused with 8, a guest would not have been posted at all)
check(len(posts) == 1 and "^2^1^0^0^2^0^0 reply=" in posts[0] and ("reply=1" in posts[0] or "reply=0^7" in posts[0]),
      "the host posted the match result naming both accounts, and the rank service had nothing to refuse but the empty scores")
print("RESULT", "FAILED" if failures else "OK")
sys.exit(1 if failures else 0)
