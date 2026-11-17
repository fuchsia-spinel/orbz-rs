#!/usr/bin/env python3
"""The host, alone in a match, must end up in the lobby by itself after the match ends (the server returns everybody 8 s after the
last round). The host is connected in-process, so the lobby is ready before the client's own "Loading Lobby" screen is due:
python3 host_return.py --exe target/release/orbz --game /path/to/Orbz"""
import argparse, os, subprocess, sys

ap = argparse.ArgumentParser()
ap.add_argument("--exe", required=True)
ap.add_argument("--game", required=True)
a = ap.parse_args()
ev = ['function st(%t){ echo("ST " @ %t @ " content=" @ Canvas.getContent().getName()); }',
      'cancel(mainMenuDlg.demoTimer); Canvas.popDialog(mainMenuDlg); $Pref::Server::Port=28557; $Pref::Server::DisplayOnMaster="Never"; loadLobby2();', "@wait 6000",
      'commandToServer("StartMatch","fps/data/missions/w0_z1.mis",1,"",0);', "@wait 20000", 'st("playing"); endRound(0);', "@wait 14000", 'st("after");']
cmd = [a.exe, "--root", a.game, "--headless", "--renderer", "software", "--size", "640x480", "--realtime", "--wait", "300", "--screenshot", "/tmp/orbz_host_return.png"]
for e in ev:
    cmd += ["--eval", e]
out = subprocess.run(cmd, capture_output=True, text=True, timeout=300, errors="replace")
L = [l for l in (out.stdout + out.stderr).splitlines() if l.startswith("ST ")]
ok = any(l.startswith("ST playing content=playGui") for l in L) and any(l.startswith("ST after content=lobbyGui") for l in L)
print(("PASS" if ok else "FAIL") + "  host returns to the lobby after the match  " + " | ".join(L))
sys.exit(0 if ok else 1)
