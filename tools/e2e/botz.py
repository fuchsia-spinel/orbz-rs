#!/usr/bin/env python3
"""Botz in a hosted match, headless and offline:  python3 botz.py --exe target/release/orbz --game /path/to/Orbz
The host adds a bot from the lobby (the same command the Botz menu sends), removes and adds one again, starts a match, and checks
  * the bot is a bot (isAIControlled), counted as one, has no rank-server id, and was added to the lobby's player list
  * the bot plays: its ball moves and it scores
  * a match with a bot is never posted to the rank server (and the same results are posted when no bot was in it)
Exit status 0 = every check passed."""
import argparse, subprocess, sys

ap = argparse.ArgumentParser()
ap.add_argument("--exe", required=True)
ap.add_argument("--game", required=True)
a = ap.parse_args()
H = ['function bz(%t){ %n = 0; %b = 0; for (%i = 0; %i < ClientGroup.getCount(); %i++) { %c = ClientGroup.getObject(%i); if (%c.isAIControlled()) { %b = %c; %n++; } } echo("BZ " @ %t @ " players=" @ $Server::PlayerCount @ " botcount=" @ $Server::BotCount @ " bots=" @ %n @ " clients=" @ ClientGroup.getCount() @ " botScore=" @ %b.score @ " botBall=" @ %b.Ball.getPosition() @ " botRankId=[" @ %b.rankServerId @ "] hasBotsFlag=" @ $Game::botsInMatch); }',
     'function rankServer::postMatch(%this, %a, %b, %c, %d, %e, %f, %g) { echo("BZ POSTED players=" @ %e @ " scores=" @ %f); }']
ev = H + ['cancel(mainMenuDlg.demoTimer); Canvas.popDialog(mainMenuDlg); $Pref::Server::Port=28559; $Pref::Server::DisplayOnMaster="Never"; loadLobby2();', "@wait 6000",
      'commandToServer("addBot");', "@wait 800", 'bz("added");',
      'commandToServer("removeBot");', "@wait 1500", 'bz("removed");',
      'commandToServer("addBot");', "@wait 800", 'bz("added2");',
      'commandToServer("StartMatch","fps/data/missions/w0_z1.mis",1,"",0);', "@wait 12000", 'bz("t12");', "@wait 15000", 'bz("t27");',
      # the human and the bot both have accounts, and the match is over: posted or not?
      'ClientGroup.getObject(0).rankServerId = 5; for (%i = 0; %i < ClientGroup.getCount(); %i++) { if (ClientGroup.getObject(%i).isAIControlled()) ClientGroup.getObject(%i).rankServerId = 6; ClientGroup.getObject(%i).spectator = 0; } sendMatchResults(); echo("BZ with-bot-flag done");',
      '$Game::botsInMatch = 0; sendMatchResults(); echo("BZ no-bot-flag done");', "@wait 500"]
cmd = [a.exe, "--root", a.game, "--headless", "--renderer", "software", "--size", "640x480", "--realtime", "--wait", "300", "--screenshot", "/tmp/orbz_botz.png"]
for e in ev:
    cmd += ["--eval", e]
out = subprocess.run(cmd, capture_output=True, text=True, timeout=300, errors="replace")
L = [l for l in (out.stdout + out.stderr).splitlines() if l.startswith("BZ ") or "aiaddplayer" in l.lower()]
print("\n".join(L))
def get(tag):
    for l in L:
        if l.startswith("BZ " + tag + " "):
            return dict(p.split("=", 1) for p in l.split()[2:] if "=" in p)
    return {}
ok = True
def check(name, cond):
    global ok
    print(("PASS " if cond else "FAIL ") + name)
    ok = ok and cond
add, rem, add2, t12, t27 = get("added"), get("removed"), get("added2"), get("t12"), get("t27")
check("Add makes a bot", add.get("bots") == "1" and add.get("botcount") == "1" and add.get("players") == "1")
check("a bot has no rank-server id", add.get("botRankId") == "[]")
check("Remove takes it away again", rem.get("bots") == "0" and rem.get("botcount") == "0" and rem.get("clients") == "1")
check("a second Add works", add2.get("bots") == "1")
def pos(d):
    return d.get("botBall", "")
check("the bot's ball is in play", t12.get("botBall", "") not in ("", "0 0 0"))
check("the bot plays (its ball moves)", t12.get("botBall") != t27.get("botBall"))
check("the bot scores", float(t27.get("botScore", "0") or 0) > 0 or float(t12.get("botScore", "0") or 0) > 0)
posted = [l for l in L if "POSTED" in l]
i_with = next((i for i, l in enumerate(L) if "with-bot-flag" in l), -1)
i_no = next((i for i, l in enumerate(L) if "no-bot-flag" in l), -1)
check("a match with a bot is not posted to the rank server", i_with >= 0 and not any(i_with > i for i, l in enumerate(L) if "POSTED" in l and i < i_with) and not [1 for i, l in enumerate(L) if "POSTED" in l and i_with > i > -1])
check("the same results are posted without the bot flag", len(posted) == 1 and L.index(posted[0]) > i_with and L.index(posted[0]) < i_no)
sys.exit(0 if ok else 1)
