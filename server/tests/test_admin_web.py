"""The /admin page: first-visit setup, sign-in with user name and password, sessions, CSRF, and the management actions."""
import hashlib
import http.client
import re
import shutil
import ssl
import tempfile
import threading
import unittest
from urllib.parse import urlencode

from helpers import MailStub, T0
import htmlcheck
from orbz_server import auth, cli, tlsutil
from orbz_server.app import App
from orbz_server.config import Config
from orbz_server.db import Database
from orbz_server.httpd import TlsServer
from orbz_server.master import open_udp_socket

PW = "correct horse battery"


def auth_sha(tok):
    return hashlib.sha256(tok.encode()).hexdigest()
EVIL = "<script>alert(1)</script>"


class Headers(dict):
    def get(self, k, d=None):
        return super().get(k, d)


class Client:
    """A browser: keeps cookies, fills in the CSRF field."""

    def __init__(self, t, ip="203.0.113.5"):
        self.t, self.ip, self.jar, self.last = t, ip, {}, None

    def req(self, method, target, form=None, csrf=True, headers=None):
        h = Headers(headers or {})
        if self.jar:
            h["Cookie"] = "; ".join("%s=%s" % kv for kv in self.jar.items())
        body = b""
        if method == "POST":
            f = dict(form or {})
            if csrf and "csrf" not in f:
                f["csrf"] = self.csrf()
            body = urlencode(f).encode()
        st, hdrs, data = self.t.admin.handle(method, target, self.ip, h, body)
        self.setcookies = [v for k, v in hdrs if k == "Set-Cookie"]
        for c in self.setcookies:
            name, _, rest = c.partition("=")
            val = rest.split(";")[0]
            if "Max-Age=0" in c:
                self.jar.pop(name, None)
            else:
                self.jar[name] = val
        self.last = (st, dict(hdrs), data.decode("utf-8"))
        return self.last

    def get(self, target):
        return self.req("GET", target)

    def post(self, target, form=None, **kw):
        return self.req("POST", target, form, **kw)

    def csrf(self):
        if self.last is None or "name=\"csrf\"" not in self.last[2]:
            self.get("/admin")
        return re.search(r'name="csrf" value="([0-9a-f]+)"', self.last[2]).group(1)


def signed_in(c):
    return "Overview" in c.get("/admin")[2]


class Base(unittest.TestCase):
    def make(self, mail=None, **kw):
        self.mail = mail or MailStub()
        self.cfg = Config(**kw)
        self.now = T0
        self.app = App(self.cfg, mailer=self.mail, udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"), now=lambda: self.now)
        self.admin = self.app.admin
        self.addCleanup(self.app.db.close)
        self.addCleanup(self.app.verifier.sock.close) if hasattr(self.app.verifier, "sock") else None
        return self

    def setUp(self):
        self.make(admin_setup_code_required=False)

    def setup_admin(self, c=None, name="boss", email="boss@example.org", code=None):
        c = c or Client(self)
        c.get("/admin")
        form = {"username": name, "email": email, "password": PW, "password2": PW}
        if code is not None:
            form["code"] = code
        st, _, body = c.post("/admin/setup", form)
        self.assertEqual(st, 303, body)                            # the account exists and this browser is signed in
        return c

    def login(self, c=None, ip="203.0.113.5"):
        c = c or Client(self, ip)
        c.get("/admin")
        c.post("/admin/login", {"username": "boss", "password": PW})
        self.assertEqual(c.last[0], 303, c.last[2])
        return c


class Setup(Base):
    def test_first_visit_shows_setup_and_creates_the_admin_and_signs_in(self):
        c = Client(self)
        st, h, body = c.get("/admin")
        self.assertEqual(st, 200)
        for word in ("Administrator user name", "E-mail address", "Password again"):
            self.assertIn(word, body)
        self.assertNotIn("Setup code", body)                      # switched off in setUp
        self.assertNotIn("code will be sent", body)
        c.post("/admin/setup", {"username": "boss", "email": "boss@example.org", "password": PW, "password2": PW})
        self.assertEqual(c.last[0], 303)
        self.assertEqual(self.app.db.one("SELECT name, email FROM admin_user")["email"], "boss@example.org")
        self.assertEqual(self.mail.sent, [])                      # no mail is needed, or sent
        st, _, body = c.get("/admin")
        self.assertIn("Overview", body)
        # a stranger now sees the sign-in form, not the setup form
        st, _, body = Client(self, "198.51.100.9").get("/admin")
        self.assertIn("Sign in", body)
        self.assertNotIn("Set up the administrator", body)

    def test_setup_needs_the_logged_code_by_default(self):
        self.make(admin_setup_code_required=True)
        code = self.admin.setup_code()
        self.assertRegex(code, r"^[0-9a-f]{8}-[0-9a-f]{8}$")
        c = Client(self)
        c.get("/admin")
        form = {"username": "boss", "email": "boss@example.org", "password": PW, "password2": PW, "code": "nope"}
        st, _, body = c.post("/admin/setup", form)
        self.assertEqual(st, 403)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_user"), 0)
        self.setup_admin(c, code=code.upper())                     # case and spaces do not matter
        self.assertIsNone(self.app.rank._meta_get("admin_setup_code", None) or None)

    def test_setup_works_without_a_mail_account(self):
        class NoMail(MailStub):
            configured = False

            def send(self, *a):
                return False
        self.make(mail=NoMail(), admin_setup_code_required=False)
        c = self.setup_admin()
        self.assertIn("Overview", c.get("/admin")[2])

    def test_setup_validation(self):
        c = Client(self)
        c.get("/admin")
        good = {"username": "boss", "email": "boss@example.org", "password": PW, "password2": PW}
        for bad, text in ((dict(good, username="a b"), "user name"), (dict(good, email="nope"), "e-mail"),
                          (dict(good, password="short", password2="short"), "password must be"),
                          (dict(good, password2="different password!"), "not the same"),
                          (dict(good, password="a" * 20, password2="a" * 20), "repetitive")):
            st, _, body = c.post("/admin/setup", bad)
            self.assertEqual(st, 400, text)
            self.assertIn(text, body)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_user"), 0)

    def test_setup_cannot_be_repeated(self):
        self.setup_admin()
        c = Client(self, "198.51.100.1")
        c.get("/admin")
        c.post("/admin/setup", {"username": "evil", "email": "evil@example.org", "password": PW, "password2": PW})
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_user"), 1)
        self.assertEqual(self.app.db.scalar("SELECT name FROM admin_user"), "boss")
        self.assertNotIn("Overview", c.get("/admin")[2])

    def test_cli_reset_and_setup_code(self):
        self.make(admin_setup_code_required=True)
        self.setup_admin(code=self.admin.setup_code())
        self.admin.reset()
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_user"), 0)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_sessions"), 0)
        self.assertIn("Set up the administrator", Client(self).get("/admin")[2])
        self.assertTrue(self.admin.setup_code())                  # a fresh one


class SignIn(Base):
    def setUp(self):
        super().setUp()
        self.setup_admin()

    def test_there_is_no_second_step(self):
        c = Client(self, "198.51.100.7")
        c.get("/admin")
        st, h, _ = c.post("/admin/login", {"username": "boss", "password": PW})
        self.assertEqual((st, h["Location"]), (303, "/admin"))
        self.assertIn("Overview", c.get("/admin")[2])
        self.assertEqual(self.mail.sent, [])
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM sqlite_master WHERE name = 'admin_pending'"), 0)
        self.assertEqual(c.post("/admin/otp", {"code": "12345678"})[0], 404)   # the route is gone

    def test_wrong_password_and_unknown_user_look_the_same(self):
        a, b = Client(self), Client(self)
        for c, user in ((a, "boss"), (b, "nobody")):
            c.get("/admin")
            c.post("/admin/login", {"username": user, "password": "wrong password!"})
        self.assertEqual(a.last[0], b.last[0])
        self.assertEqual(a.last[0], 401)
        self.assertIn("Wrong user name or password", a.last[2])
        self.assertIn("Wrong user name or password", b.last[2])
        self.assertNotIn("Overview", a.get("/admin")[2])
        self.assertEqual(a.get("/admin/players")[0], 303)

    def test_login_session_cookie_flags(self):
        c = self.login()
        flags = [x for x in c.setcookies if x.startswith("orbz_admin=")][0]
        for part in ("Secure", "HttpOnly", "SameSite=Strict", "Path=/admin"):
            self.assertIn(part, flags)
        self.assertNotIn("Max-Age", flags)
        st, h, body = c.get("/admin")
        self.assertIn("Overview", body)
        self.assertEqual(h["Cache-Control"], "no-store")
        self.assertIn("noindex", h["X-Robots-Tag"])
        self.assertIn("default-src 'none'", h["Content-Security-Policy"])

    def test_a_new_session_token_is_issued_at_every_sign_in(self):
        c = Client(self)
        c.get("/admin")
        before = c.jar.get("orbz_csrf")
        c.post("/admin/login", {"username": "boss", "password": PW})
        tok = c.jar["orbz_admin"]
        self.assertNotEqual(tok, before)
        self.assertNotIn("orbz_csrf", c.jar)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_sessions WHERE token_hash = ?", (auth_sha(tok),)), 1)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_sessions WHERE token_hash = ?", (tok,)), 0)   # only the hash is stored

    def test_guessing_passwords_is_throttled_even_for_the_right_one(self):
        c = Client(self, "198.51.100.20")
        c.get("/admin")
        for i in range(8):
            c.post("/admin/login", {"username": "boss", "password": "guess number %d" % i})
        c.post("/admin/login", {"username": "boss", "password": PW})
        self.assertEqual(c.last[0], 429)
        self.assertNotIn("Overview", c.get("/admin")[2])
        self.now += 901
        c.post("/admin/login", {"username": "boss", "password": PW})
        self.assertEqual(c.last[0], 303)

    def test_many_addresses_hit_the_overall_cap_but_get_no_further(self):
        for i in range(60):
            c = Client(self, "198.51.100.%d" % (100 + i % 50) if i < 50 else "2001:db8:%x::1" % i)
            c.get("/admin")
            c.post("/admin/login", {"username": "boss", "password": "not the password %d" % i})
        c = Client(self, "192.0.2.200")
        c.get("/admin")
        c.post("/admin/login", {"username": "boss", "password": PW})
        self.assertEqual(c.last[0], 429)                          # locked out for a while ...
        self.now += 3601
        c.post("/admin/login", {"username": "boss", "password": PW})
        self.assertEqual(c.last[0], 303)                          # ... and then fine

    def test_sessions_end_by_idle_by_age_by_logout_and_by_address(self):
        c = self.login()
        self.now += self.cfg.admin_idle_minutes * 60 - 5
        self.assertIn("Overview", c.get("/admin")[2])              # activity keeps it alive
        self.now += self.cfg.admin_idle_minutes * 60 + 5
        self.assertNotIn("Overview", c.get("/admin")[2])
        c = self.login()
        for _ in range(20):                                        # busy, but the total age is capped
            self.now += 1500
            c.get("/admin")
        self.assertNotIn("Overview", c.get("/admin")[2])
        c = self.login()
        c.ip = "192.0.2.50"
        self.assertNotIn("Overview", c.get("/admin")[2])
        c = self.login()
        c.post("/admin/logout")
        self.assertEqual(c.get("/admin/players")[0], 303)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM admin_sessions"), 0)

    def test_csrf_and_origin(self):
        c = self.login()
        pid = self.player("victim")
        c.get("/admin/players")
        st, _, _ = c.post("/admin/players/%d/disable" % pid, {}, csrf=False)
        self.assertEqual(st, 403)
        st, _, _ = c.post("/admin/players/%d/disable" % pid, {"csrf": "0" * 40})
        self.assertEqual(st, 403)
        st, _, _ = c.post("/admin/players/%d/disable" % pid, {"csrf": self.other_csrf()})
        self.assertEqual(st, 403)                                  # a token from someone else's session
        st, _, _ = c.req("POST", "/admin/players/%d/disable" % pid, {"csrf": c.csrf()}, headers={"Origin": "https://evil.example", "Host": "orbz.example"})
        self.assertEqual(st, 403)
        st, _, _ = c.req("POST", "/admin/players/%d/disable" % pid, {"csrf": c.csrf()}, headers={"Origin": "null"})
        self.assertEqual(st, 403)
        st, _, _ = c.req("POST", "/admin/players/%d/disable" % pid, {"csrf": c.csrf()}, headers={"Origin": "null", "Sec-Fetch-Site": "cross-site"})
        self.assertEqual(st, 403)                                  # a sandboxed page on another site also says "null"
        self.assertEqual(self.app.db.scalar("SELECT disabled FROM players WHERE id = ?", (pid,)), 0)
        st, _, _ = c.req("POST", "/admin/players/%d/disable" % pid, {"csrf": c.csrf()}, headers={"Origin": "https://orbz.example", "Host": "orbz.example"})
        self.assertEqual(st, 303)
        self.assertEqual(self.app.db.scalar("SELECT disabled FROM players WHERE id = ?", (pid,)), 1)

    def test_a_browser_that_sends_origin_null_from_our_own_page_is_accepted(self):
        """With Referrer-Policy no-referrer, browsers send `Origin: null` on same-site form posts. The admin pages use same-origin
        instead (so the real origin is sent), and a null origin is still accepted when the browser itself says same-origin."""
        c = Client(self)
        st, h, body = c.get("/admin")
        self.assertEqual(h["Referrer-Policy"], "same-origin")
        self.assertIn('<meta name="referrer" content="same-origin">', body)
        self.assertNotIn("no-referrer", body)
        st, _, _ = c.req("POST", "/admin/login", {"csrf": c.csrf(), "username": "boss", "password": PW}, headers={"Origin": "null", "Sec-Fetch-Site": "same-origin"})
        self.assertEqual(st, 303)
        c = self.login(ip="203.0.113.77")
        self.assertEqual(c.get("/admin/players")[1]["Referrer-Policy"], "same-origin")
        self.assertEqual(c.last[1]["Referrer-Policy"], "same-origin")

    def test_several_cookie_lines_are_read_as_one(self):
        class Multi(Headers):
            def get_all(self, k, d=None):
                return self["_lines"]
        c = Client(self)
        c.get("/admin")
        tok = c.csrf()
        st, _, _ = self.admin.handle("POST", "/admin/login", "203.0.113.5",
                                     Multi({"_lines": ["theme=dark", "orbz_csrf=" + c.jar["orbz_csrf"]]}),
                                     urlencode({"csrf": tok, "username": "boss", "password": PW}).encode())
        self.assertEqual(st, 303)

    def test_a_refused_form_says_why_in_the_log(self):
        c = Client(self)
        c.get("/admin")
        with self.assertLogs("orbz_server.admin", "WARNING") as cm:
            c.post("/admin/login", {"csrf": "0" * 40, "username": "boss", "password": PW})
            n = Client(self)
            n.req("POST", "/admin/login", {"csrf": "0" * 40})
        text = "\n".join(cm.output)
        self.assertIn("does not match the cookie", text)
        self.assertIn("no admin cookie", text)

    def other_csrf(self):
        o = Client(self, "198.51.100.99")
        o.get("/admin")
        return o.csrf()

    def player(self, name, **kw):
        self.app.db.x("INSERT INTO players (name, pass_hash, created, email, rating) VALUES (?,?,?,?,?)",
                      (name, auth.hash_password("pw12345"), T0, name + "@example.org", 1500))
        return self.app.db.scalar("SELECT id FROM players WHERE name = ?", (name,))

    def test_anonymous_requests_reach_nothing(self):
        c = Client(self)
        for p in ("/admin/players", "/admin/matches", "/admin/maps", "/admin/courses", "/admin/messages", "/admin/account", "/admin/player/1"):
            self.assertEqual(c.get(p)[0], 303, p)
        pid = self.player("victim")
        c.get("/admin")
        st, _, _ = c.post("/admin/players/%d/delete" % pid, {"confirm": "victim"})
        self.assertEqual(st, 303)
        self.assertEqual(self.app.db.scalar("SELECT COUNT(*) FROM players WHERE id = ?", (pid,)), 1)
        self.assertEqual(self.login().get("/admin/nope")[0], 404)


class Manage(Base):
    def setUp(self):
        super().setUp()
        self.setup_admin()
        self.c = self.login()
        self.db = self.app.db

    def player(self, name):
        self.db.x("INSERT INTO players (name, pass_hash, created, email, rating) VALUES (?,?,?,?,?)",
                  (name, auth.hash_password("pw12345"), T0, name + "@example.org", 1500))
        return self.db.scalar("SELECT id FROM players WHERE name = ?", (name,))

    def test_dashboard_and_player_list_search_and_escaping(self):
        evil = self.player(EVIL)
        a = self.player("alice")
        st, _, body = self.c.get("/admin/players")
        self.assertNotIn("<script>", body)
        self.assertIn("&lt;script&gt;", body)
        self.assertIn("alice", body)
        body = self.c.get("/admin/players?q=ali")[2]
        self.assertIn("alice", body)
        self.assertNotIn("&lt;script", body)
        self.assertIn("Players (1)", body)
        self.assertIn("Players (2)", self.c.get("/admin/players")[2])
        self.assertNotIn("<script>", self.c.get("/admin/player/%d" % evil)[2])
        self.assertEqual(self.c.get("/admin/player/99999")[0], 404)
        self.assertIn("Players", self.c.get("/admin")[2])

    def _match(self, host, guest, hscore, gscore, htargets=10, gtargets=10, delta=16.0, joined=True):
        self.db.x("INSERT INTO matches (ts, crc, platform, duration, rounds, players, sig, ip, reporter) VALUES (?,?,?,?,?,?,?,?,?)",
                  (T0, "123", "windows", 300, 3, 2, "s%d" % hscore, "1.1.1.1", host))
        mid = self.db.scalar("SELECT MAX(id) FROM matches")
        for pid, sc, tg, d in ((host, hscore, htargets, delta), (guest, gscore, gtargets, -delta)):
            self.db.x("INSERT INTO match_players (match_id, player_id, ts, score, targets, win, rating_delta) VALUES (?,?,?,?,?,?,?)",
                      (mid, pid, T0, sc, tg, 1 if d > 0 else 0, d))
            self.db.x("UPDATE players SET rating = rating + ? WHERE id = ?", (d, pid))
        if joined:
            self.app.rank.note_join(host, guest, T0)
        return mid

    def test_matches_show_what_the_players_said_they_saw(self):
        a, b = self.player("alice"), self.player("bob")
        m1 = self._match(a, b, 900, 700)
        self.db.x("INSERT INTO verdicts (match_id, player, ok) VALUES (?,?,1)", (m1, b))
        self.assertIn("confirmed by 1 player", self.c.get("/admin/matches")[2])
        self.db.x("DELETE FROM verdicts")
        self.db.x("INSERT INTO verdicts (match_id, player, ok) VALUES (?,?,0)", (m1, b))
        self.assertIn("disputed: 1 of 1 players saw other scores", self.c.get("/admin/matches")[2])

    def test_a_voided_match_can_be_restored_and_hosts_worth_a_look_are_listed(self):
        a, b = self.player("alice"), self.player("bob")
        m = self._match(a, b, 900, 700)
        rated = {n: self.db.scalar("SELECT rating FROM players WHERE name = ?", (n,)) for n in ("alice", "bob")}
        self.c.post("/admin/matches/%d/void" % m, {"page": "1"})
        body = self.c.get("/admin/matches")[2]
        self.assertIn("/admin/matches/%d/restore" % m, body)
        self.c.post("/admin/matches/%d/restore" % m, {"page": "1"})
        self.assertIn("done", self.c.last[1]["Location"])
        self.assertEqual({n: self.db.scalar("SELECT rating FROM players WHERE name = ?", (n,)) for n in ("alice", "bob")}, rated)
        body = self.c.get("/admin/matches")[2]
        self.assertIn("looked at by an administrator and kept", body)
        self.assertNotIn("/admin/matches/%d/restore" % m, body)
        self.c.post("/admin/matches/%d/restore" % m, {"page": "1"})
        self.assertIn("bad", self.c.last[1]["Location"], "nothing to restore")
        # hosts that win everything are listed (the host of the first match, alice, won five times)
        for k in range(4):
            self._match(a, b, 901 + k, 700)
        body = self.c.get("/admin/matches")[2]
        self.assertIn("Hosts worth a look", body)
        self.assertIn("won 5 of 5", body)

    def test_matches_are_listed_with_doubtful_ones_marked_and_can_be_voided(self):
        a, b = self.player("alice"), self.player("bob")
        fine = self._match(a, b, 900, 700)
        # a score at the very top of what the rounds allow, and a guest the master never brought in
        from orbz_server.rank import score_ceiling
        top = score_ceiling(10, self.app.cfg)
        odd = self._match(a, b, top, 100, joined=False)
        self.db.x("DELETE FROM joins")
        body = self.c.get("/admin/matches")[2]
        self.assertIn("alice 900/10", body)
        self.assertIn("near the highest possible score", body)
        self.assertIn("no record of joining", body)
        self.assertEqual(body.count("near the highest possible score"), 1)       # only the doubtful match is marked for that
        r0 = {n: self.db.scalar("SELECT rating FROM players WHERE name = ?", (n,)) for n in ("alice", "bob")}
        self.assertEqual(r0, {"alice": 1532.0, "bob": 1468.0})
        # void the first one: its 16 points go back, its records go, and the other match stays
        self.c.post("/admin/matches/%d/void" % fine, {"page": "1"})
        self.assertIn("done", self.c.last[1]["Location"])
        self.assertEqual(self.db.scalar("SELECT rating FROM players WHERE name = 'alice'"), 1516.0)
        self.assertEqual(self.db.scalar("SELECT rating FROM players WHERE name = 'bob'"), 1484.0)
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM match_players WHERE match_id = ?", (fine,)), 0)
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM match_players WHERE match_id = ?", (odd,)), 2)
        self.assertEqual(self.db.scalar("SELECT void FROM matches WHERE id = ?", (fine,)), 1)
        self.assertIn("void", self.c.get("/admin/matches")[2])
        # twice is refused, an unknown match too, and it was written to the audit log
        self.c.post("/admin/matches/%d/void" % fine)
        self.assertIn("bad", self.c.last[1]["Location"])
        self.c.post("/admin/matches/9999/void")
        self.assertIn("bad", self.c.last[1]["Location"])
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM admin_audit WHERE event = 'match-void'"), 1)
        # no csrf token, no void
        self.c.post("/admin/matches/%d/void" % odd, {}, csrf=False)
        self.assertEqual(self.db.scalar("SELECT void FROM matches WHERE id = ?", (odd,)), 0)

    def test_disable_enable_logout_and_delete_with_confirmation(self):
        pid = self.player("alice")
        self.db.x("INSERT INTO sessions VALUES (?,?,?,?,?)", ("h", pid, T0, T0, "1.1.1.1"))
        self.db.x("INSERT INTO solo_scores VALUES (?,?,?,?)", (pid, 0, 100, T0))
        self.db.x("INSERT INTO course_scores VALUES (?,?,?,?)", (pid, "a" * 64, 100, T0))
        self.c.post("/admin/players/%d/disable" % pid)
        r = self.db.one("SELECT disabled FROM players WHERE id = ?", (pid,))
        self.assertEqual(r["disabled"], 1)
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM sessions WHERE player_id = ?", (pid,)), 0)
        self.c.post("/admin/players/%d/enable" % pid)
        self.assertEqual(self.db.scalar("SELECT disabled FROM players WHERE id = ?", (pid,)), 0)
        self.c.post("/admin/players/%d/delete" % pid, {"confirm": "bob"})
        self.assertIn("wrong", self.c.last[1]["Location"])
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM players WHERE id = ?", (pid,)), 1)
        self.c.post("/admin/players/%d/delete" % pid, {"confirm": "Alice"})
        for t in ("players", "solo_scores", "course_scores"):
            self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM %s" % t), 0, t)
        self.assertEqual(self.c.post("/admin/players/%d/disable" % pid)[0], 303)       # already gone: harmless

    def test_maps(self):
        self.db.x("INSERT INTO maps (crc, name, approved, first_seen) VALUES ('123','Seen',0,?)", (T0,))
        self.assertIn("WAITING", self.c.get("/admin/maps")[2])
        self.c.post("/admin/maps/approve", {"crc": "123", "name": "Nice"})
        r = self.db.one("SELECT * FROM maps WHERE crc = '123'")
        self.assertEqual((r["approved"], r["name"]), (1, "Nice"))
        self.c.post("/admin/maps/approve", {"crc": "-77"})
        self.assertEqual(self.db.scalar("SELECT approved FROM maps WHERE crc = '-77'"), 1)
        self.c.post("/admin/maps/approve", {"crc": "1; DROP TABLE maps"})
        self.assertIn("bad", self.c.last[1]["Location"])
        self.c.post("/admin/maps/delete", {"crc": "123"})
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM maps WHERE crc = '123'"), 0)

    def test_courses(self):
        h = "c" * 64
        self.db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,0,?)", (h, "New", 0, T0))
        self.db.x("INSERT INTO course_scores VALUES (1,?,5,?)", (h, T0))
        self.assertIn(h[:16], self.c.get("/admin/courses")[2])
        self.c.post("/admin/courses/approve", {"hash": h})
        self.assertEqual(self.db.scalar("SELECT approved FROM courses WHERE hash = ?", (h,)), 1)
        self.c.post("/admin/courses/delete", {"hash": "d" * 64})
        self.assertIn("bad", self.c.last[1]["Location"])
        self.c.post("/admin/courses/delete", {"hash": h})
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM courses"), 0)
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM course_scores"), 0)

    def test_messages(self):
        self.c.post("/admin/messages/add", {"header": "Hello", "body": "Line one\r\nLine two " + EVIL})
        m = self.db.one("SELECT * FROM messages")
        self.assertEqual(m["header"], "Hello")
        self.assertEqual(m["active"], 1)
        self.assertNotIn("<script>", self.c.get("/admin/messages")[2])
        self.c.post("/admin/messages/toggle", {"id": str(m["id"])})
        self.assertEqual(self.db.scalar("SELECT active FROM messages"), 0)
        self.c.post("/admin/messages/add", {"header": "", "body": "x"})
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM messages"), 1)
        self.c.post("/admin/messages/delete", {"id": str(m["id"])})
        self.assertEqual(self.db.scalar("SELECT COUNT(*) FROM messages"), 0)

    def test_change_password_revokes_other_sessions_and_tells_the_admin(self):
        other = self.login(ip="203.0.113.99")
        self.assertIn("Overview", other.get("/admin")[2])
        self.mail.sent.clear()
        new = "an entirely new passphrase"
        self.c.post("/admin/account/password", {"current": "wrong wrong wrong", "password": new, "password2": new})
        self.assertIn("bad", self.c.last[1]["Location"])
        self.c.post("/admin/account/password", {"current": PW, "password": new, "password2": "mismatch mismatch"})
        self.assertIn("bad", self.c.last[1]["Location"])
        self.c.post("/admin/account/password", {"current": PW, "password": new, "password2": new})
        self.assertIn("n=pw", self.c.last[1]["Location"])
        self.assertTrue(auth.verify_password(new, self.db.scalar("SELECT pass_hash FROM admin_user")))
        self.assertIn("Overview", self.c.get("/admin")[2])
        self.assertNotIn("Overview", other.get("/admin")[2])
        self.assertEqual(self.mail.sent[-1][0], "boss@example.org")

    def test_audit_log_records_sign_ins_and_actions(self):
        self.c.post("/admin/messages/add", {"header": "H", "body": "B"})
        body = self.c.get("/admin/account")[2]
        for ev in ("setup", "login", "message-add"):
            self.assertIn(ev, body)
        self.assertNotIn(PW, body)

    def test_every_admin_page_is_well_formed_html(self):
        self.player("zoe")
        self.db.x("INSERT INTO maps (crc, name, approved, first_seen) VALUES ('5','m',0,?)", (T0,))
        self.db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,0,?)", ("e" * 64, "C", 0, T0))
        self.c.post("/admin/messages/add", {"header": "H", "body": "B"})
        for t in ("/admin", "/admin/players", "/admin/players?q=zo", "/admin/player/1", "/admin/maps", "/admin/courses", "/admin/messages", "/admin/account"):
            st, _, body = self.c.get(t)
            self.assertEqual(st, 200, t)
            self.assertEqual(htmlcheck.check(body), [], t)
        anon = Client(self)
        self.assertEqual(htmlcheck.check(anon.get("/admin")[2]), [])
        anon.post("/admin/login", {"username": "boss", "password": "wrong password!"})
        self.assertEqual(htmlcheck.check(anon.last[2]), [])
        self.assertEqual(htmlcheck.check(Client(self).get("/admin/nope")[2]), [])

    def test_disabled_by_config(self):
        self.make(admin_enabled=False)
        self.assertIsNone(self.app.admin)


@unittest.skipUnless(shutil.which("openssl"), "openssl command line tool not available")
class OverTls(unittest.TestCase):
    """The same thing through the real HTTP handler: routing, POST bodies, HEAD, size limit, cookies."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="orbz-adm-")
        cls.certs = tlsutil.make_dev_cert(cls.tmp, "localhost")
        cls.mail = MailStub()
        cfg = Config(admin_setup_code_required=False)
        cls.app = App(cfg, mailer=cls.mail, udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"))
        cls.app.start()
        cls.srv = TlsServer(cls.app, tlsutil.make_context(cls.certs["cert"], cls.certs["key"]), "127.0.0.1", 0)
        cls.port = cls.srv.server_address[1]
        threading.Thread(target=cls.srv.serve_forever, daemon=True).start()
        cls.ctx = ssl.create_default_context(cafile=cls.certs["ca"])

    @classmethod
    def tearDownClass(cls):
        cls.srv.shutdown()
        cls.srv.server_close()
        cls.app.stop()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def call(self, method, path, form=None, raw=None, cookies=None):
        c = http.client.HTTPSConnection("localhost", self.port, context=self.ctx, timeout=5)
        h = {"Cookie": "; ".join("%s=%s" % kv for kv in (cookies or {}).items())} if cookies else {}
        body = raw if raw is not None else (urlencode(form).encode() if form is not None else None)
        if method == "POST":
            h["Content-Type"] = "application/x-www-form-urlencoded"
        c.request(method, path, body, h)
        r = c.getresponse()
        data = r.read().decode()
        hdrs = r.getheaders()
        c.close()
        return r.status, hdrs, data

    @staticmethod
    def jar(hdrs, into):
        for k, v in hdrs:
            if k.lower() == "set-cookie":
                name, _, rest = v.partition("=")
                if "Max-Age=0" in v:
                    into.pop(name, None)
                else:
                    into[name] = rest.split(";")[0]

    def test_full_flow_head_and_limits(self):
        st, hdrs, body = self.call("GET", "/admin")
        self.assertEqual(st, 200)
        self.assertIn("Set up the administrator", body)
        st, _, data = self.call("HEAD", "/admin")
        self.assertEqual((st, data), (200, ""))
        jar = {}
        self.jar(hdrs, jar)
        token = re.search(r'name="csrf" value="([0-9a-f]+)"', body).group(1)
        st, _, _ = self.call("POST", "/admin/setup", raw=b"x" * 9000, cookies=jar)
        self.assertEqual(st, 413)
        st, hdrs, body = self.call("POST", "/admin/setup", {"csrf": token, "username": "boss", "email": "boss@example.org",
                                                           "password": PW, "password2": PW}, cookies=jar)
        self.assertEqual(st, 303, body)
        self.assertEqual(dict(hdrs)["Location"], "/admin")
        self.jar(hdrs, jar)
        st, _, body = self.call("GET", "/admin/players", cookies=jar)
        self.assertEqual(st, 200)
        self.assertIn("Players", body)
        # the public site and the game protocol are untouched
        self.assertEqual(self.call("GET", "/")[0], 200)
        self.assertEqual(self.call("GET", "/administrator")[0], 404)


if __name__ == "__main__":
    unittest.main()
