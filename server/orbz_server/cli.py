"""Command line: serve, admin tasks, development certificates, a deployment check and PHP data import."""
import argparse
import getpass
import logging
import os
import signal
import sqlite3
import ssl
import sys
import threading
import time

from . import __version__, auth, config as C, tlsutil
from .db import Database

log = logging.getLogger("orbz_server")


# ---------------------------------------------------------------------------- serve
def cmd_serve(a):
    os.umask(0o077)                       # database, WAL files and logs: owner only
    cfg = C.load(a.config)
    if a.port:
        cfg.https_port = a.port
    try:
        ctx = tlsutil.make_context(cfg.tls_cert, cfg.tls_key)
    except (ValueError, OSError, ssl.SSLError) as exc:
        print("cannot start: %s\n(this server only speaks HTTPS; create a development certificate with "
              "`python -m orbz_server gen-cert --out certs`)" % exc, file=sys.stderr)
        return 2
    from .app import App
    from .httpd import TlsServer
    try:
        app = App(cfg)
    except OSError as exc:
        print("cannot open the UDP port %s:%d for master verification: %s" % (cfg.udp_bind_host, cfg.udp_port, exc), file=sys.stderr)
        return 2
    try:
        srv = TlsServer(app, ctx, cfg.bind_host, cfg.https_port)
    except OSError as exc:
        print("cannot listen on https://%s:%d: %s" % (cfg.bind_host, cfg.https_port, exc), file=sys.stderr)
        return 2
    app.start()
    log.info("orbz-server %s: https://%s:%d (TLS 1.2+), master verification on udp/%d, database %s", __version__,
             cfg.bind_host, cfg.https_port, app.verifier.port, cfg.db_path)

    def stop(*_):
        threading.Thread(target=srv.shutdown, daemon=True).start()

    def reload_cert(*_):
        try:
            tlsutil.reload_context(ctx, cfg.tls_cert, cfg.tls_key)
            log.info("certificate reloaded")
        except (OSError, ssl.SSLError) as exc:
            log.error("certificate reload failed (keeping the old one): %s", exc)

    signal.signal(signal.SIGINT, stop)
    signal.signal(signal.SIGTERM, stop)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, reload_cert)
    try:
        srv.serve_forever()
    finally:
        srv.server_close()
        app.stop()
    return 0


# ---------------------------------------------------------------------------- dev cert
def cmd_gen_cert(a):
    r = tlsutil.make_dev_cert(a.out, a.host, a.days)
    print("wrote %s, %s, %s" % (r["ca"], r["cert"], r["key"]))
    print('server config:  "tls_cert": "%s", "tls_key": "%s"' % (r["cert"], r["key"]))
    print("game:           orbz --ca-file %s --server https://%s:8443" % (r["ca"], a.host))
    return 0


# ---------------------------------------------------------------------------- check (client side)
def cmd_check(a):
    """Log in the way the game does and call every part of the service. Exits 0 if all is well."""
    import http.client
    ctx = ssl.create_default_context(cafile=a.ca) if a.ca else ssl.create_default_context()
    u = a.url.replace("https://", "", 1).rstrip("/")
    host, _, port = u.partition(":")
    port = int(port or 443)

    def call(path, query, token=""):
        c = http.client.HTTPSConnection(host, port, context=ctx, timeout=10)
        h = {"Content-Type": "application/x-www-form-urlencoded"}
        if token:
            h["Authorization"] = "Bearer " + token
        c.request("POST", path, ("d=" + query).encode(), h)
        r = c.getresponse()
        body = r.read().decode()
        c.close()
        line = [l for l in body.splitlines() if l.startswith("Response: ")]
        return r.status, (line[0][10:] if line else body)

    ok = True

    def step(label, cond, detail=""):
        nonlocal ok
        ok &= bool(cond)
        print("%-4s %s %s" % ("ok" if cond else "FAIL", label, detail))

    pw = a.password or getpass.getpass("password for %s: " % a.name)
    st, p = call("/v2/rank", "ver^0^windows^0^0^x^0^1^0^0^0")
    step("TLS connection and certificate", st == 200, "(version check -> %s)" % p.split("^")[0:2])
    st, p = call("/v2/rank", "whoami")
    step("rank rejects a request without login", st == 401 and p == "0^8")
    st, p = call("/v2/master", "types")
    step("master rejects a request without login", st == 401 and p == "0^8")
    st, p = call("/v2/rank", "validate^%s^%s" % (a.name, pw))
    f = p.split("^")
    step("login", f[0] == "1" and len(f) >= 4, "(-> %s)" % ("^".join(f[:3]) if f[0] == "1" else p))
    if f[0] == "1" and len(f) >= 4:
        tok = f[3]
        st, p = call("/v2/rank", "whoami", tok)
        step("rank with token", st == 200 and p.startswith("1^"), "(-> %s)" % p)
        st, p = call("/v2/master", "types", tok)
        step("master with token", st == 200 and p.startswith("1^"), "(-> %s)" % p)
        st, p = call("/v2/master", "list^Orbz^Any", tok)
        step("master server list", st == 200 and p.startswith("1^"), "(%s server(s))" % (p.split("^")[1] if p.startswith("1^") else "?"))
        call("/v2/rank", "logout", tok)
        st, p = call("/v2/rank", "whoami", tok)
        step("token revoked by logout", st == 401)
    return 0 if ok else 1


# ---------------------------------------------------------------------------- admin
def _db(a):
    cfg = C.load(a.config)
    return Database(cfg.db_path), cfg


def _find_player(db, ident):
    r = db.one("SELECT * FROM players WHERE id = ?", (int(ident),)) if ident.isdigit() else None
    return r or db.one("SELECT * FROM players WHERE name = ?", (ident,))


def _pw(a):
    if a.password_stdin:
        return sys.stdin.readline().rstrip("\r\n")
    p1 = getpass.getpass("new password: ")
    if p1 != getpass.getpass("again: "):
        raise SystemExit("passwords differ")
    return p1


def cmd_admin(a):
    db, cfg = _db(a)
    now = int(time.time())
    t, act = a.target, a.action
    if t == "players":
        if act == "list":
            rows = db.q("SELECT * FROM players WHERE name LIKE ? ESCAPE '\\' ORDER BY id DESC LIMIT 200",
                        ("%" + (a.arg or "").replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%",))
            for r in rows:
                print("%5d  %-24s %-30s rating %5d  %s%s" % (r["id"], r["name"], r["email"], round(r["rating"]),
                      time.strftime("%Y-%m-%d %H:%M", time.gmtime(r["last_login"])) if r["last_login"] else "never",
                      "  DISABLED" if r["disabled"] else ""))
            return 0
        p = _find_player(db, a.arg or "")
        if not p:
            print("no such player", file=sys.stderr)
            return 1
        if act in ("disable", "enable"):
            db.x("UPDATE players SET disabled = ? WHERE id = ?", (1 if act == "disable" else 0, p["id"]))
            if act == "disable":
                db.x("DELETE FROM sessions WHERE player_id = ?", (p["id"],))
        elif act == "setpass":
            from .rank import RankService
            pw = _pw(a)
            if not RankService.valid_password(pw):
                print("password must be 5-64 characters without control characters or ^", file=sys.stderr)
                return 1
            db.x("UPDATE players SET pass_hash = ?, pending_hash = '' WHERE id = ?", (auth.hash_password(pw), p["id"]))
            db.x("DELETE FROM sessions WHERE player_id = ?", (p["id"],))
        elif act == "delete":
            with db.transaction():
                for sql in ("DELETE FROM sessions WHERE player_id = ?", "DELETE FROM solo_scores WHERE player_id = ?",
                            "DELETE FROM match_players WHERE player_id = ?", "DELETE FROM players WHERE id = ?"):
                    db.x(sql, (p["id"],))
        elif act == "logout":
            db.x("DELETE FROM sessions WHERE player_id = ?", (p["id"],))
        else:
            print("unknown action", file=sys.stderr)
            return 1
        print("done: %s %s (#%d)" % (act, p["name"], p["id"]))
    elif t == "maps":
        if act == "list":
            for r in db.q("SELECT * FROM maps ORDER BY approved ASC, first_seen DESC LIMIT 300"):
                print("%-12s %-9s seen %-5d %s" % (r["crc"], "approved" if r["approved"] else "PENDING", r["seen"], r["name"]))
        elif act in ("approve", "add"):
            if not (a.arg or "").lstrip("-").isdigit():
                print("map CRC (a number) expected", file=sys.stderr)
                return 1
            db.x("INSERT INTO maps (crc, platform, name, approved, first_seen, seen) VALUES (?,?,?,1,?,0) "
                 "ON CONFLICT(crc) DO UPDATE SET approved = 1, name = CASE WHEN excluded.name != '' THEN excluded.name ELSE name END",
                 (a.arg, "", a.name or "", now))
        elif act == "delete":
            db.x("DELETE FROM maps WHERE crc = ?", (a.arg,))
        else:
            return 1
        print("done")
    elif t == "courses":
        from . import coursehash as CH
        if act == "list":
            for r in db.q("SELECT c.*, (SELECT COUNT(*) FROM course_scores s WHERE s.hash = c.hash) AS n FROM courses c "
                          "ORDER BY approved ASC, sort, name LIMIT 500"):
                print("%s %-8s %3d scores  %3d  %s" % (r["hash"][:16], "approved" if r["approved"] else "PENDING", r["n"], r["sort"], r["name"]))
        elif act == "import":
            # admin courses import <game folder> [more folders with --extra]: every mission with a MissionInfo block
            roots = [a.arg] + list(a.extra or [])
            if not a.arg:
                print("game folder expected (the folder that contains fps/)", file=sys.stderr)
                return 1
            tree = CH.Tree(roots)
            n = skipped = 0
            for m in tree.missions():
                info = CH.course_info(tree, m)
                if info is None:
                    continue
                res = CH.course_hash(tree, m)
                if res[2]:
                    print("skipped %s: files missing: %s" % (m, ", ".join(res[2])), file=sys.stderr)
                    skipped += 1
                    continue
                db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,1,?) "
                     "ON CONFLICT(hash) DO UPDATE SET approved = 1, name = excluded.name, sort = excluded.sort",
                     (res[0], info["name"][:48], int(info["sort"]) if info["sort"].lstrip("-").isdigit() else 0, now))
                n += 1
            print("imported %d courses (%d skipped)" % (n, skipped))
            return 0
        elif act in ("approve", "delete", "scores"):
            h = (a.arg or "").lower()
            if len(h) < 8:
                print("course digest (or at least 8 hex digits of it) expected", file=sys.stderr)
                return 1
            rows = db.q("SELECT hash FROM courses WHERE hash LIKE ? LIMIT 2", (h + "%",))
            if len(rows) != 1:
                print("no such course" if not rows else "ambiguous", file=sys.stderr)
                return 1
            full = rows[0]["hash"]
            if act == "approve":
                db.x("UPDATE courses SET approved = 1, name = CASE WHEN ? != '' THEN ? ELSE name END WHERE hash = ?", (a.name, a.name, full))
            elif act == "delete":
                with db.transaction():
                    db.x("DELETE FROM course_scores WHERE hash = ?", (full,))
                    db.x("DELETE FROM courses WHERE hash = ?", (full,))
            else:
                for r in db.q("SELECT s.score, p.name FROM course_scores s JOIN players p ON p.id = s.player_id WHERE s.hash = ? ORDER BY s.score DESC LIMIT 50", (full,)):
                    print("%8d  %s" % (r["score"], r["name"]))
                return 0
        else:
            return 1
        print("done")
    elif t == "messages":
        if act == "list":
            for r in db.q("SELECT * FROM messages ORDER BY id DESC LIMIT 50"):
                print("%4d %s %s: %s" % (r["id"], "on " if r["active"] else "off", r["header"], r["body"][:60].replace("\n", " ")))
        elif act == "add":
            db.x("INSERT INTO messages (ts, header, body) VALUES (?,?,?)", (now, a.header or "", a.body or ""))
        elif act in ("toggle", "delete"):
            if act == "toggle":
                db.x("UPDATE messages SET active = 1 - active WHERE id = ?", (int(a.arg),))
            else:
                db.x("DELETE FROM messages WHERE id = ?", (int(a.arg),))
        print("done")
    elif t == "stats":
        one = lambda sql, args=(): db.scalar(sql, args, 0)
        print("players            %d" % one("SELECT COUNT(*) FROM players"))
        print("active sessions    %d" % one("SELECT COUNT(*) FROM sessions WHERE last_seen >= ?", (now - cfg.session_ttl,)))
        print("matches            %d (last 24 h: %d)" % (one("SELECT COUNT(*) FROM matches"), one("SELECT COUNT(*) FROM matches WHERE ts >= ?", (now - 86400,))))
        print("solo high scores   %d" % one("SELECT COUNT(*) FROM solo_scores"))
        print("maps pending       %d" % one("SELECT COUNT(*) FROM maps WHERE approved = 0"))
    return 0


# ---------------------------------------------------------------------------- backup
def cmd_backup(a):
    """A consistent copy of the live database (SQLite's online backup, safe while the server runs), written to a temporary
    name, flushed and renamed so a half-written file is never mistaken for a backup. Owner-only permissions."""
    import sqlite3
    cfg = C.load(a.config)
    if not os.path.exists(cfg.db_path):
        print("no database at %s" % cfg.db_path, file=sys.stderr)
        return 1
    dest = os.path.abspath(a.file)
    if os.path.abspath(cfg.db_path) == dest:
        print("the backup must not overwrite the database", file=sys.stderr)
        return 1
    tmp = dest + ".part"
    if os.path.exists(tmp):
        os.remove(tmp)
    src = sqlite3.connect("file:%s?mode=ro" % cfg.db_path.replace("?", "%3f").replace("#", "%23"), uri=True, timeout=30)
    try:
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        os.close(fd)
        out = sqlite3.connect(tmp)
        try:
            src.backup(out)
            if out.execute("PRAGMA integrity_check").fetchone()[0] != "ok":
                raise RuntimeError("the copy failed its integrity check")
        finally:
            out.close()
    except Exception:
        if os.path.exists(tmp):
            os.remove(tmp)
        raise
    finally:
        src.close()
    with open(tmp, "rb") as f:
        os.fsync(f.fileno())
    os.replace(tmp, dest)
    print("wrote %s (%d bytes)" % (dest, os.path.getsize(dest)))
    return 0


# ---------------------------------------------------------------------------- web site artwork
def cmd_web_assets(a):
    """Copy the site's pictures and the challenge / course catalogue out of an Orbz installation you own (webassets.py)."""
    from . import webassets
    cfg = C.load(a.config)
    out = a.out or cfg.web_dir
    roots = [a.game] + list(a.extra or [])
    for r in roots:
        if not os.path.isdir(os.path.join(r, "fps")):
            print("%s is not a game folder (no fps/ inside)" % r, file=sys.stderr)
            return 1
    files, challenges, courses, notes = webassets.build(roots, out)
    print("wrote %d pictures, %d challenges and %d courses to %s" % (files, challenges, courses, out))
    for note in notes:
        print("note: " + note)
    print("restart the server to pick them up (the site reads them at start)")
    return 0


# ---------------------------------------------------------------------------- PHP import
def cmd_import_php(a):
    """Copy the data of the old PHP rank server's SQLite file. Password hashes cannot be carried over (bcrypt vs
    scrypt): imported players must use "forgot password" (needs mail) or an admin `players setpass`."""
    cfg = C.load(a.config)
    db = Database(cfg.db_path)
    if db.scalar("SELECT COUNT(*) FROM players", (), 0) and not a.force:
        print("the target database already has players; use --force to import anyway", file=sys.stderr)
        return 1
    src = sqlite3.connect("file:%s?mode=ro" % os.path.abspath(a.php_db), uri=True)
    src.row_factory = sqlite3.Row

    def cols(table, want):
        have = [r[1] for r in src.execute("PRAGMA table_info(%s)" % table)]
        return [c for c in want if c in have]

    n = {}
    with db.transaction():
        for table, want in (("players", ["id", "name", "email", "publisher", "created", "last_login", "last_ip", "disabled", "rating"]),
                            ("matches", ["id", "ts", "crc", "platform", "duration", "rounds", "players", "sig", "ip"]),
                            ("match_players", ["match_id", "player_id", "ts", "score", "targets", "win", "rating_delta"]),
                            ("solo_scores", ["player_id", "challenge", "score", "ts"]),
                            ("maps", ["crc", "platform", "name", "approved", "first_seen", "seen"]),
                            ("messages", ["id", "ts", "header", "body", "active"]),
                            ("meta", ["k", "v"])):
            cs = cols(table, want)
            rows = src.execute("SELECT %s FROM %s" % (",".join(cs), table)).fetchall()
            extra_c, extra_v = (",pass_hash", ",'!'") if table == "players" else ("", "")
            for r in rows:
                db.x("INSERT OR REPLACE INTO %s (%s%s) VALUES (%s%s)" % (table, ",".join(cs), extra_c, ",".join("?" * len(cs)), extra_v),
                     tuple(r))
            n[table] = len(rows)
    print("imported:", ", ".join("%d %s" % (v, k) for k, v in n.items()))
    print("NOTE: passwords were not imported. Players must use 'forgot password', or run:  admin players setpass <name>")
    return 0


# ---------------------------------------------------------------------------- main
def main(argv=None):
    ap = argparse.ArgumentParser(prog="orbz_server", description="Orbz ranking + master server (HTTPS only, login required)")
    ap.add_argument("-v", "--verbose", action="store_true")
    ap.add_argument("--config", default="", help="JSON config file (or ORBZ_SERVER_CONFIG)")
    sub = ap.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("serve", help="run the server")
    s.add_argument("--port", type=int, default=0, help="override https_port")
    s.set_defaults(fn=cmd_serve)

    g = sub.add_parser("gen-cert", help="development CA + server certificate (needs the openssl tool)")
    g.add_argument("--out", default="certs")
    g.add_argument("--host", default="localhost")
    g.add_argument("--days", type=int, default=30)
    g.set_defaults(fn=cmd_gen_cert)

    c = sub.add_parser("check", help="log in like the game does and exercise rank + master over TLS")
    c.add_argument("--url", required=True, help="https://host[:port]")
    c.add_argument("--ca", default="", help="extra CA bundle (PEM) for a private certificate")
    c.add_argument("--name", required=True)
    c.add_argument("--password", default="")
    c.set_defaults(fn=cmd_check)

    ad = sub.add_parser("admin", help="manage players, maps and messages")
    ad.add_argument("target", choices=["players", "maps", "courses", "messages", "stats"])
    ad.add_argument("action", nargs="?", default="list")
    ad.add_argument("arg", nargs="?", default="")
    ad.add_argument("--name", default="")
    ad.add_argument("--extra", action="append", default=[], help="courses import: another game folder (a mod) layered over the first")
    ad.add_argument("--header", default="")
    ad.add_argument("--body", default="")
    ad.add_argument("--password-stdin", action="store_true")
    ad.set_defaults(fn=cmd_admin)

    bk = sub.add_parser("backup", help="write a consistent copy of the database (safe while the server is running)")
    bk.add_argument("file")
    bk.set_defaults(fn=cmd_backup)

    wa = sub.add_parser("web-assets", help="copy the website's pictures and challenge/course catalogue from your Orbz game folder")
    wa.add_argument("game", help="the game folder (contains fps/)")
    wa.add_argument("--extra", action="append", default=[], help="another game folder (course pack) layered over the first")
    wa.add_argument("--out", default="", help="target folder (default: web_dir from the config)")
    wa.set_defaults(fn=cmd_web_assets)

    im = sub.add_parser("import-php", help="import data from the old PHP rank server's SQLite file")
    im.add_argument("php_db")
    im.add_argument("--force", action="store_true")
    im.set_defaults(fn=cmd_import_php)

    a = ap.parse_args(argv)
    logging.basicConfig(level=logging.DEBUG if a.verbose else logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
    try:
        return a.fn(a)
    except (ValueError, OSError, RuntimeError) as exc:
        print("error: %s" % exc, file=sys.stderr)
        return 2
