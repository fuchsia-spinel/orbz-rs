"""The administration page: /admin on the same HTTPS port as everything else (no JavaScript, like the public site).

First visit
    While no administrator exists, /admin shows a setup form: user name, e-mail address, password. Submitting it creates the
    account and signs you in. By default the form also asks for a setup code that the server prints in its log at start-up
    (`admin_setup_code_required`, on unless you turn it off): without it, whoever happened to reach a freshly deployed server
    first could claim it. `python -m orbz_server admin-web setup-code` prints it again. The e-mail address is only used for
    a notice when the password is changed (and only if the server has mail settings); nothing depends on it.

Every later sign-in
    user name + password. There is NO second factor: the password is the only thing between the internet and this page, so
    make it long and unique, and consider limiting /admin to your own address in the proxy (see docs/CLOUD.md).

What protects it
    * passwords: scrypt (same as players), compared in constant time, a dummy hash is checked for unknown user names so the
      answer does not reveal which names exist; failures are throttled per client (IPv6: per /64) and overall (so someone
      with many addresses can lock the sign-in for a while, but cannot get in faster);
    * sessions: random 256-bit tokens (only their hash is stored) in `Secure; HttpOnly; SameSite=Strict` cookies limited to
      /admin, ended by logout, by `admin_idle_minutes` without a request, by `admin_session_hours` in total, and by a change of
      the client's network address;
    * forms: every POST carries a CSRF token derived from the cookie under the server secret, and a present Origin header must
      name this site (set `public_url` when a proxy rewrites Host);
    * pages: `Cache-Control: no-store`, noindex, the same strict Content-Security-Policy as the public site (no script, forms
      may only post to this site), every value escaped;
    * everything that matters is written to the audit log (shown on the Account page).

A forgotten password: `python -m orbz_server admin-web reset` on the server removes the administrator so the first-visit setup
can be done again.
"""
import hashlib
import hmac
import logging
import re
import secrets
import sqlite3
import threading
from urllib.parse import parse_qsl, urlsplit

from . import auth
from .ipaddr import net_key
from .rank import RankService
from .web import Bad, e, n, when

log = logging.getLogger("orbz_server.admin")

MAX_BODY = 8192
PAGE = 50
COOKIE_SESSION, COOKIE_ANON = "orbz_admin", "orbz_csrf"

_NAME = re.compile(r"^[A-Za-z0-9_.-]{3,32}\Z")
_CRC = re.compile(r"^-?[0-9]{1,12}\Z")
_HASH = re.compile(r"^[0-9a-f]{64}\Z")
_INT = re.compile(r"^[0-9]{1,10}\Z")
_CTRL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
_CTRL1 = re.compile(r"[\x00-\x1f\x7f]")

NOTICES = {"done": "Done.", "bad": "That did not work.", "pw": "Password changed. Your other sessions were signed out.",
           "out": "Other sessions signed out.", "wrong": "The confirmation did not match, nothing was deleted."}

NAV = (("/admin", "Overview"), ("/admin/players", "Players"), ("/admin/matches", "Matches"), ("/admin/maps", "Maps"), ("/admin/courses", "Courses"),
       ("/admin/messages", "Messages"), ("/admin/account", "Account"))


def _sha(s):
    return hashlib.sha256(s.encode("utf-8")).hexdigest()


class Req:
    def __init__(self, method, path, query, ip, headers, form, now):
        self.method, self.path, self.query, self.ip, self.headers, self.form, self.now = method, path, query, ip, headers, form, now
        self.cookies = {}
        self.out = []                 # Set-Cookie lines to send
        self.session = None
        self.token = ""               # the cookie value that identifies this client for CSRF purposes


def _cookie_line(name, value, delete=False):
    return "%s=%s; Path=/admin; Secure; HttpOnly; SameSite=Strict%s" % (name, "" if delete else value, "; Max-Age=0" if delete else "")


class AdminWeb:
    def __init__(self, app, now=None):
        self.app, self.cfg, self.db, self.web, self.th = app, app.cfg, app.db, app.web, app.throttle
        self._now = now
        self._dummy = None
        self._secret_key = None
        self._lock = threading.Lock()

    # ------------------------------------------------------------------ small pieces
    def now(self):
        return (self._now or self.app.now)()

    @property
    def mailer(self):
        return self.app.rank.mailer

    def secret(self):
        if self._secret_key is None:
            with self._lock:
                if self._secret_key is None:
                    self.db.x("INSERT OR IGNORE INTO meta (k, v) VALUES ('admin_secret', ?)", (secrets.token_hex(32),))
                    v = self.app.rank._meta_get("admin_secret", "")
                    if len(v) != 64:              # damaged value: replace it
                        v = secrets.token_hex(32)
                        self.app.rank._meta_set("admin_secret", v)
                    self._secret_key = bytes.fromhex(v)
        return self._secret_key

    def mac(self, *parts):
        return hmac.new(self.secret(), "|".join(parts).encode("utf-8"), hashlib.sha256).hexdigest()

    def has_admin(self):
        return bool(self.db.scalar("SELECT COUNT(*) FROM admin_user", (), 0))

    def setup_code(self):
        v = self.app.rank._meta_get("admin_setup_code", "")
        if not v:
            v = "%s-%s" % (secrets.token_hex(4), secrets.token_hex(4))
            self.app.rank._meta_set("admin_setup_code", v)
        return v

    def announce(self):
        """Called once at start-up (cli.cmd_serve): say in the log how to create the administrator, if there is none yet."""
        if not self.cfg.admin_enabled or self.has_admin():
            return
        where = (self.cfg.public_url or "https://<this server>") + "/admin"
        if self.cfg.admin_setup_code_required:
            log.warning("admin page: no administrator yet. Open %s and create one with this setup code: %s", where, self.setup_code())
        else:
            log.warning("admin page: no administrator yet and admin_setup_code_required is off: the first visitor to %s "
                        "will create the account. Do it now.", where)

    def reset(self):
        """Remove the administrator and every session (CLI `admin-web reset`)."""
        with self.db.transaction():
            for t in ("admin_user", "admin_sessions"):
                self.db.x("DELETE FROM %s" % t)
            self.db.x("DELETE FROM meta WHERE k = 'admin_setup_code'")
        self.db.x("INSERT INTO admin_audit (ts, ip, event, detail) VALUES (?,?,?,?)", (int(self.now()), "cli", "reset", "administrator removed"))

    def audit(self, req, event, detail=""):
        self.db.x("INSERT INTO admin_audit (ts, ip, event, detail) VALUES (?,?,?,?)", (req.now, net_key(req.ip), event, detail[:200]))
        log.info("admin %s from %s %s", event, net_key(req.ip), detail[:80])

    # ------------------------------------------------------------------ entry point
    def handle(self, method, target, ip, headers, body=b""):
        """-> (status, [(header, value), ...], body bytes). Never raises for a bad request."""
        now = int(self.now())
        try:
            path, _, qs = target.partition("?")
            form = {}
            if method == "POST":
                form = dict(reversed(parse_qsl(body.decode("utf-8", "replace"), keep_blank_values=True, max_num_fields=24)))
            query = dict(reversed(parse_qsl(qs[:300], keep_blank_values=True, max_num_fields=8)))
            req = Req(method, path.rstrip("/") or "/", query, ip, headers, form, now)
            lines = headers.get_all("Cookie") if hasattr(headers, "get_all") else [headers.get("Cookie", "")]
            for part in ";".join(x for x in (lines or []) if x).split(";"):   # a proxy may send several Cookie lines (HTTP/2 splits them)
                k, _, v = part.strip().partition("=")
                if k in (COOKIE_SESSION, COOKIE_ANON) and re.match(r"^[A-Za-z0-9_-]{20,80}\Z", v):
                    req.cookies[k] = v
            if method == "POST":
                self.check_origin(req)
            had_cookie = COOKIE_SESSION in req.cookies or COOKIE_ANON in req.cookies
            self.identify(req)
            if method == "POST":
                if not hmac.compare_digest(req.form.get("csrf", ""), self.csrf(req)):
                    log.warning("admin: refused a POST to %s from %s: %s", req.path, net_key(ip),
                                "the browser sent no admin cookie (cookies blocked, or a proxy dropped them)" if not had_cookie else
                                "the form's token does not match the cookie (an old page, or the server's secret changed)"
                                if req.form.get("csrf") else "the form carried no token")
                    raise Bad(403)
                return self.post(req)
            return self.get(req)
        except Bad as b:
            return self.error(b.status)
        except Exception:
            log.exception("admin page error")
            return self.error(500)

    def check_origin(self, req):
        origin = req.headers.get("Origin")
        if origin is None:
            return
        allowed = {req.headers.get("Host", "")}
        if self.cfg.public_url:
            allowed.add(urlsplit(self.cfg.public_url).netloc)
        if origin == "null" and req.headers.get("Sec-Fetch-Site") == "same-origin":
            return                              # browsers say so themselves; a page from another site is "cross-site" here
        if origin == "null" or urlsplit(origin).netloc not in allowed:
            log.warning("admin: refused a POST from origin %r (set public_url if a proxy changes the Host header)", origin[:80])
            raise Bad(403)

    def identify(self, req):
        tok = req.cookies.get(COOKIE_SESSION)
        if tok:
            row = self.db.one("SELECT * FROM admin_sessions WHERE token_hash = ?", (_sha(tok),))
            if row and self.session_ok(row, req):
                req.session = row
                self.db.x("UPDATE admin_sessions SET last_seen = ? WHERE token_hash = ?", (req.now, row["token_hash"]))
                req.token = tok
            elif row:
                self.db.x("DELETE FROM admin_sessions WHERE token_hash = ?", (row["token_hash"],))
        if not req.token:
            req.token = req.cookies.get(COOKIE_ANON, "")
            if not req.token:
                req.token = secrets.token_urlsafe(24)
                req.out.append(_cookie_line(COOKIE_ANON, req.token))

    def session_ok(self, row, req):
        if req.now - row["created"] > self.cfg.admin_session_hours * 3600:
            return False
        if req.now - row["last_seen"] > self.cfg.admin_idle_minutes * 60:
            return False
        if net_key(row["ip"]) != net_key(req.ip):
            self.audit(req, "session-ip-changed", "the session was ended because the address changed")
            return False
        return True

    def csrf(self, req):
        return self.mac("csrf", req.token)[:40]

    # ------------------------------------------------------------------ responses
    def layout(self, title, body):
        """The site's page frame, with one change: the referrer policy is same-origin, not no-referrer. A browser submitting a form
        under "no-referrer" sends `Origin: null` even to the very site the page came from, which the Origin check (rightly) refuses."""
        return self.web.layout(title, body).replace('<meta name="referrer" content="no-referrer">',
                                                    '<meta name="referrer" content="same-origin">', 1)

    def respond(self, req, status, title, body, extra=()):
        page = self.layout(title, body).encode("utf-8")
        h = self.web._headers("text/html; charset=utf-8", {"Cache-Control": "no-store", "X-Robots-Tag": "noindex, nofollow", "Referrer-Policy": "same-origin"})
        out = list(h.items()) + [("Set-Cookie", c) for c in req.out] + list(extra)
        return status, out, page

    def redirect(self, req, to, note=""):
        if note:
            to += ("&" if "?" in to else "?") + "n=" + note
        h = self.web._headers("text/plain; charset=utf-8", {"Cache-Control": "no-store", "Location": to, "Referrer-Policy": "same-origin"})
        return 303, list(h.items()) + [("Set-Cookie", c) for c in req.out], b""

    def error(self, status):
        text = {403: "That request was refused. Go back, reload the page and try again.", 404: "There is nothing at this address.",
                405: "That is not allowed.", 500: "Something went wrong on our side."}.get(status, "Error")
        body = self.layout("Error", '<div class="panel"><h1>%d</h1><p>%s</p><p><a href="/admin">Back to the admin page</a></p></div>'
                               % (status, e(text))).encode("utf-8")
        h = self.web._headers("text/html; charset=utf-8", {"Cache-Control": "no-store", "X-Robots-Tag": "noindex, nofollow", "Referrer-Policy": "same-origin"})
        return status, list(h.items()), body

    def form(self, req, action, inner, button, extra_cls=""):
        return ('<form method="post" action="%s" class="aform %s" autocomplete="off">%s'
                '<input type="hidden" name="csrf" value="%s"><button type="submit">%s</button></form>'
                % (e(action), extra_cls, inner, self.csrf(req), e(button)))

    @staticmethod
    def field(name, label, kind="text", hint="", maxlen=100, value="", extra=""):
        return ('<p><label for="%s">%s</label><input id="%s" name="%s" type="%s" maxlength="%d" value="%s" required %s>%s</p>'
                % (name, e(label), name, name, kind, maxlen, e(value), extra, ('<span class="small dim">%s</span>' % e(hint)) if hint else ""))

    def shell(self, req, title, inner):
        nav = "".join('<a href="%s"%s>%s</a>' % (h, ' aria-current="page"' if h == req.path else "", e(t)) for h, t in NAV)
        out = self.form(req, "/admin/logout", "", "Sign out", "inline")
        note = NOTICES.get(req.query.get("n", ""), "")
        return ('<div class="panel"><div class="subnav">%s<span class="grow"></span>%s</div>%s<h1>%s</h1>%s</div>'
                % (nav, out, ('<p class="notice">%s</p>' % e(note)) if note else "", e(title), inner))

    def notice_box(self, text, bad=True):
        return '<p class="notice%s">%s</p>' % (" bad" if bad else "", e(text))

    # ------------------------------------------------------------------ GET
    def get(self, req):
        p = req.path
        if p == "/admin":
            if req.session:
                return self.dashboard(req)
            return self.entry(req)
        if not req.session:
            if p in ("/admin/players", "/admin/matches", "/admin/maps", "/admin/courses", "/admin/messages", "/admin/account") or p.startswith("/admin/player/"):
                return self.redirect(req, "/admin")
            raise Bad(404)
        if p == "/admin/players":
            return self.players(req)
        m = re.match(r"^/admin/player/([0-9]{1,10})\Z", p)
        if m:
            return self.player(req, int(m.group(1)))
        if p == "/admin/matches":
            return self.matches(req)
        if p == "/admin/maps":
            return self.maps(req)
        if p == "/admin/courses":
            return self.courses(req)
        if p == "/admin/messages":
            return self.messages(req)
        if p == "/admin/account":
            return self.account(req)
        raise Bad(404)

    def entry(self, req, error="", values=None, status=200):
        """What an anonymous visitor sees: the setup form or the sign-in form."""
        v = values or {}
        if not self.has_admin():
            return self.setup_page(req, error, v, status)
        body = ('<div class="panel narrow"><h1>Administration</h1>%s%s</div>'
                % (self.notice_box(error) if error else "",
                   self.form(req, "/admin/login", self.field("username", "User name", maxlen=32, value=v.get("username", ""),
                                                             extra='autocomplete="username"') +
                             self.field("password", "Password", "password", maxlen=128, extra='autocomplete="current-password"'),
                             "Sign in")))
        return self.respond(req, status, "Administration", body)

    def setup_page(self, req, error, v, status):
        code = ""
        if self.cfg.admin_setup_code_required:
            code = self.field("code", "Setup code", maxlen=40, hint="printed in the server log when it started; "
                              "`python -m orbz_server admin-web setup-code` shows it again", extra='autocomplete="off"')
        inner = (self.field("username", "Administrator user name", maxlen=32, value=v.get("username", ""),
                            hint="3-32 letters, digits, . _ -", extra='autocomplete="username"') +
                 self.field("email", "E-mail address", "email", maxlen=100, value=v.get("email", ""),
                            hint="only used for a notice when the password is changed", extra='autocomplete="email"') +
                 self.field("password", "Password", "password", maxlen=128, hint="at least %d characters" % self.cfg.admin_min_password,
                            extra='autocomplete="new-password"') +
                 self.field("password2", "Password again", "password", maxlen=128, extra='autocomplete="new-password"') + code)
        body = ('<div class="panel narrow"><h1>Set up the administrator</h1>'
                '<p>This page has no administrator yet. Choose the user name, e-mail address and a long, unique password; the '
                'account is created and you are signed in. There is no second sign-in step, so the password is what protects this page.</p>%s%s</div>'
                % (self.notice_box(error) if error else "", self.form(req, "/admin/setup", inner, "Create the administrator")))
        return self.respond(req, status, "Set up the administrator", body)

    # ------------------------------------------------------------------ POST: sign-in and setup
    def post(self, req):
        p = req.path
        if p == "/admin/setup":
            return self.do_setup(req)
        if p == "/admin/login":
            return self.do_login(req)
        if not req.session:
            return self.redirect(req, "/admin")
        return self.admin_post(req)

    def fail_limited(self, req, kind, per_ip, overall, window=900):
        return (self.th.limited(kind, req.ip, per_ip, window, req.now) or self.th.limited(kind, "*", overall, window * 4, req.now))

    def too_many(self, req, v=None):
        return self.entry(req, "Too many attempts. Wait a few minutes and try again.", v, 429)

    def valid_new_password(self, pw, pw2, name):
        mn = self.cfg.admin_min_password
        if pw != pw2:
            return "The two passwords are not the same."
        if len(pw) < mn or len(pw) > 128 or _CTRL1.search(pw):
            return "The password must be %d to 128 characters, without control characters." % mn
        if name and pw.lower() == name.lower():
            return "The password must not be the user name."
        if len(set(pw)) < 5:
            return "That password is too repetitive."
        return ""

    def do_setup(self, req):
        if self.has_admin():
            return self.redirect(req, "/admin")
        f = req.form
        v = {"username": f.get("username", "")[:32], "email": f.get("email", "")[:100]}
        if self.fail_limited(req, "adminsetup", 8, 30):
            return self.too_many(req, v)
        self.th.hit("adminsetup", req.ip, req.now)
        self.th.hit("adminsetup", "*", req.now)
        if self.cfg.admin_setup_code_required:
            given = re.sub(r"\s", "", f.get("code", "")).lower()
            if not hmac.compare_digest(given.encode(), self.setup_code().encode()):
                self.audit(req, "setup-bad-code")
                return self.entry(req, "That setup code is not right.", v, 403)
        name, email, pw = f.get("username", ""), f.get("email", "").strip(), f.get("password", "")
        if not _NAME.match(name):
            return self.entry(req, "The user name must be 3-32 letters, digits, . _ or -.", v, 400)
        if not RankService.valid_email(email):
            return self.entry(req, "That e-mail address does not look right.", v, 400)
        err = self.valid_new_password(pw, f.get("password2", ""), name)
        if err:
            return self.entry(req, err, v, 400)
        try:
            self.db.x("INSERT INTO admin_user (id, name, email, pass_hash, created) VALUES (1,?,?,?,?)",
                      (name, email, auth.hash_password(pw), req.now))
        except sqlite3.IntegrityError:
            return self.redirect(req, "/admin")
        self.db.x("DELETE FROM meta WHERE k = 'admin_setup_code'")
        self.audit(req, "setup", name)
        return self.sign_in(req)

    def purge(self, now):
        self.db.x("DELETE FROM admin_sessions WHERE created < ? OR last_seen < ?",
                  (now - self.cfg.admin_session_hours * 3600, now - self.cfg.admin_idle_minutes * 60))

    def sign_in(self, req):
        """Start a session with a new random token (never one that was on a form), then back to the overview."""
        self.purge(req.now)
        self.db.x("UPDATE admin_user SET last_login = ? WHERE id = 1", (req.now,))
        tok = secrets.token_urlsafe(32)
        self.db.x("INSERT INTO admin_sessions (token_hash, created, last_seen, ip) VALUES (?,?,?,?)", (_sha(tok), req.now, req.now, net_key(req.ip)))
        self.audit(req, "login")
        req.out.append(_cookie_line(COOKIE_SESSION, tok))
        req.out.append(_cookie_line(COOKIE_ANON, "", True))
        return self.redirect(req, "/admin")

    def do_login(self, req):
        if not self.has_admin():
            return self.redirect(req, "/admin")
        user, pw = req.form.get("username", "")[:64], req.form.get("password", "")[:200]
        v = {"username": user[:32]}
        if self.fail_limited(req, "adminfail", 8, 60):
            return self.too_many(req, v)
        a = self.db.one("SELECT * FROM admin_user WHERE id = 1")
        if self._dummy is None:
            self._dummy = auth.hash_password(secrets.token_hex(8))
        same = hmac.compare_digest(user.lower().encode(), a["name"].lower().encode())
        ok = auth.verify_password(pw, a["pass_hash"] if same else self._dummy) and same
        if not ok:
            self.th.hit("adminfail", req.ip, req.now)
            self.th.hit("adminfail", "*", req.now)
            self.audit(req, "login-failed")
            return self.entry(req, "Wrong user name or password.", v, 401)
        return self.sign_in(req)

    # ------------------------------------------------------------------ GET pages (signed in)
    def count(self, sql, args=()):
        return int(self.db.scalar(sql, args, 0))

    def dashboard(self, req):
        c, now = self.count, req.now
        stats = [("Players", c("SELECT COUNT(*) FROM players")),
                 ("Signed in now", c("SELECT COUNT(*) FROM sessions WHERE last_seen >= ?", (now - self.cfg.session_ttl,))),
                 ("Matches, 24 h", c("SELECT COUNT(*) FROM matches WHERE ts >= ?", (now - 86400,))),
                 ("Solo scores", c("SELECT COUNT(*) FROM solo_scores")),
                 ("Maps waiting", c("SELECT COUNT(*) FROM maps WHERE approved = 0")),
                 ("Courses waiting", c("SELECT COUNT(*) FROM courses WHERE approved = 0")),
                 ("Disabled players", c("SELECT COUNT(*) FROM players WHERE disabled = 1"))]
        cards = "".join('<span class="stat"><b>%s</b>%s</span>' % (n(v), e(k)) for k, v in stats)
        return self.respond(req, 200, "Administration", self.shell(req, "Overview", cards + self.audit_table(8, "Recent admin activity")))

    def audit_table(self, limit, title):
        rows = self.db.q("SELECT * FROM admin_audit ORDER BY id DESC LIMIT ?", (limit,))
        tr = "".join("<tr><td>%s</td><td>%s</td><td>%s</td><td>%s</td></tr>"
                     % (e(self.stamp(r["ts"])), e(r["ip"]), e(r["event"]), e(r["detail"])) for r in rows)
        return ('<h2>%s</h2><div class="scroll"><table><thead><tr><th>Time (UTC)</th><th>From</th><th>Event</th><th>Detail</th></tr></thead>'
                '<tbody>%s</tbody></table></div>' % (e(title), tr or '<tr><td colspan="4" class="dim">Nothing yet.</td></tr>'))

    @staticmethod
    def stamp(ts):
        import time
        return time.strftime("%Y-%m-%d %H:%M:%S", time.gmtime(int(ts)))

    def page_no(self, req):
        v = req.query.get("page", "1")
        return int(v) if re.match(r"^[1-9][0-9]{0,4}\Z", v) else 1

    def pager(self, req, base, page, total, extra=""):
        pages = max(1, (total + PAGE - 1) // PAGE)
        prev = ('<a href="%s?page=%d%s">Previous</a>' % (base, page - 1, extra)) if page > 1 else "<span>Previous</span>"
        nxt = ('<a href="%s?page=%d%s">Next</a>' % (base, page + 1, extra)) if page < pages else "<span>Next</span>"
        return '<div class="pager">%s<span class="dim" style="border:0;opacity:1">Page %d of %d</span>%s</div>' % (prev, page, pages, nxt)

    def mini(self, req, action, label, hidden=(), cls=""):
        inner = "".join('<input type="hidden" name="%s" value="%s">' % (e(k), e(v)) for k, v in hidden)
        return self.form(req, action, inner, label, "inline " + cls)

    def players(self, req):
        q = req.query.get("q", "")[:32]
        page = self.page_no(req)
        like = "%" + q.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%"
        total = self.count("SELECT COUNT(*) FROM players WHERE name LIKE ? ESCAPE '\\'", (like,))
        rows = self.db.q("SELECT * FROM players WHERE name LIKE ? ESCAPE '\\' ORDER BY id DESC LIMIT ? OFFSET ?", (like, PAGE, (page - 1) * PAGE))
        back = [("q", q), ("page", str(page))]
        tr = ""
        for r in rows:
            acts = self.mini(req, "/admin/players/%d/%s" % (r["id"], "enable" if r["disabled"] else "disable"),
                             "Enable" if r["disabled"] else "Disable", back)
            acts += self.mini(req, "/admin/players/%d/logout" % r["id"], "Sign out", back)
            tr += ('<tr><td class="num">%d</td><td><a href="/admin/player/%d">%s</a></td><td>%s</td><td class="num">%d</td><td>%s</td><td>%s</td>'
                   '<td class="acts">%s</td></tr>'
                   % (r["id"], r["id"], e(r["name"]), e(r["email"]), round(r["rating"]), e(when(r["last_login"]) if r["last_login"] else "never"),
                      "disabled" if r["disabled"] else "", acts))
        search = ('<form method="get" action="/admin/players" class="aform inline"><label class="sr" for="pq">Name</label>'
                  '<input id="pq" name="q" maxlength="32" value="%s" placeholder="Player name"><button type="submit">Search</button></form>' % e(q))
        table = ('<div class="scroll"><table><thead><tr><th class="num">ID</th><th>Name</th><th>E-mail</th><th class="num">Rating</th>'
                 '<th>Last login</th><th></th><th></th></tr></thead><tbody>%s</tbody></table></div>'
                 % (tr or '<tr><td colspan="7" class="dim">No players.</td></tr>'))
        extra = "&q=" + q if re.match(r"^[A-Za-z0-9_.-]*\Z", q) and q else ""
        return self.respond(req, 200, "Players", self.shell(req, "Players (%s)" % n(total), search + table + self.pager(req, "/admin/players", page, total, extra)))

    def player(self, req, pid):
        r = self.db.one("SELECT * FROM players WHERE id = ?", (pid,))
        if not r:
            raise Bad(404)
        sessions = self.count("SELECT COUNT(*) FROM sessions WHERE player_id = ?", (pid,))
        info = ('<p><b>%s</b> (#%d)<br>E-mail: %s<br>Rating: %d<br>Created: %s &middot; last login: %s &middot; last address: %s<br>Status: %s &middot; '
                'open sessions: %d</p><p><a href="/player/%d">Public page</a></p>'
                % (e(r["name"]), r["id"], e(r["email"] or "-"), round(r["rating"]), when(r["created"]),
                   when(r["last_login"]) if r["last_login"] else "never", e(r["last_ip"] or "-"),
                   "disabled" if r["disabled"] else "active", sessions, r["id"]))
        acts = (self.mini(req, "/admin/players/%d/%s" % (pid, "enable" if r["disabled"] else "disable"), "Enable" if r["disabled"] else "Disable",
                          [("to", "player")]) + self.mini(req, "/admin/players/%d/logout" % pid, "Sign out everywhere", [("to", "player")]))
        delete = ('<h2>Delete this player</h2><p>This removes the account, its scores and match history for good. Type the name to confirm.</p>' +
                  self.form(req, "/admin/players/%d/delete" % pid,
                            '<p><label for="confirm">Name</label><input id="confirm" name="confirm" maxlength="32" required autocomplete="off"></p>',
                            "Delete player", "danger"))
        return self.respond(req, 200, "Player", self.shell(req, r["name"], info + acts + delete))

    def matches(self, req):
        """Recent rated matches, the doubtful ones marked, each with a button that takes it back."""
        from .rank import score_ceiling
        c, page = self.cfg, self.page_no(req)
        total = self.count("SELECT COUNT(*) FROM matches")
        rows = self.db.q("SELECT m.*, (SELECT name FROM players WHERE id = m.reporter) AS rname FROM matches m ORDER BY id DESC LIMIT ? OFFSET ?",
                         (PAGE, (page - 1) * PAGE))
        tr = ""
        for m in rows:
            who, flags = "", []
            for r in self.db.q("SELECT mp.*, p.name FROM match_players mp JOIN players p ON p.id = mp.player_id WHERE mp.match_id = ? "
                               "ORDER BY mp.score DESC", (m["id"],)):
                who += "%s %s/%s, " % (e(r["name"]), n(r["score"]), n(r["targets"]))
                if r["score"] * 100 >= 85 * score_ceiling(r["targets"], c) and r["score"] > 0:
                    flags.append("%s near the highest possible score" % e(r["name"]))
                if r["player_id"] != m["reporter"] and not self.db.one(
                        "SELECT 1 FROM joins WHERE host = ? AND player = ?", (m["reporter"], r["player_id"])):
                    flags.append("%s: no record of joining" % e(r["name"]))
            seen_ok = self.db.scalar("SELECT COUNT(*) FROM verdicts WHERE match_id = ? AND ok = 1", (m["id"],), 0)
            seen_bad = self.db.scalar("SELECT COUNT(*) FROM verdicts WHERE match_id = ? AND ok = 0", (m["id"],), 0)
            if seen_bad:
                flags.insert(0, "<b>disputed: %d of %d players saw other scores</b>" % (seen_bad, seen_ok + seen_bad))
            elif seen_ok:
                flags.append("confirmed by %d player%s" % (seen_ok, "" if seen_ok == 1 else "s"))
            if m["disputed"] == 2:
                flags.append("looked at by an administrator and kept")
            if m["unrated"]:
                flags.append("moved no ratings: the host's daily limit")
            if m["void"]:
                status = "void" + ("; taken back after the players disagreed" if seen_bad else "")
            else:
                status = "; ".join(flags) or ""
            if m["void"]:
                acts = self.mini(req, "/admin/matches/%d/restore" % m["id"], "Restore", [("page", str(page))]) if m["snapshot"] else ""
            else:
                acts = self.mini(req, "/admin/matches/%d/void" % m["id"], "Void", [("page", str(page))], "danger")
            tr += ('<tr><td class="num">%d</td><td>%s</td><td>%s</td><td class="num">%d s / %d</td><td>%s</td><td>%s</td><td class="acts">%s</td></tr>'
                   % (m["id"], e(when(m["ts"])), e(m["rname"] or "-"), m["duration"], m["rounds"], who.rstrip(", ") or "-", status, acts))
        table = ('<div class="scroll"><table><thead><tr><th class="num">ID</th><th>When</th><th>Posted by</th><th class="num">Time / rounds</th>'
                 '<th>Players (score/targets)</th><th>Check</th><th></th></tr></thead><tbody>%s</tbody></table></div>'
                 % (tr or '<tr><td colspan="7" class="dim">No matches yet.</td></tr>'))
        hosts = ""
        for hid, hname, hn, hw, hd, hu, why in self.app.rank.host_flags(req.now):
            hosts += '<tr><td>%s</td><td class="num">%d</td><td class="num">%d</td><td>%s</td></tr>' % (e(hname), hn, hw, e(why))
        if hosts:
            hosts = ('<h2>Hosts worth a look</h2><div class="scroll"><table><thead><tr><th>Host</th><th class="num">Matches</th><th class="num">Won</th>'
                     '<th>Why</th></tr></thead><tbody>%s</tbody></table></div><p class="small dim">A host that shows its players the same false scores it posts '
                     'cannot be caught by their reports; it can only be noticed here and is held to a daily rating limit.</p>' % hosts)
        note = ('<p class="small dim">Voiding takes a match back: the rating changes are reversed and the players lose it from their records. '
                'A game host can only name players the master brought into its game, and no score above the highest possible one is accepted; '
                'matches marked here are the ones worth a look. The players of a game also report the scores they saw: a match some of them saw differently is marked disputed, and is taken back by itself when two or more did (from different addresses, none of them the host\'s) and they outnumber those who saw the same. Restoring such a match puts the ratings back, keeps it from being taken back again, and counts against the players who disagreed: after a few of those their word no longer counts.</p>')
        return self.respond(req, 200, "Matches", self.shell(req, "Matches (%s)" % n(total), hosts + note + table + self.pager(req, "/admin/matches", page, total)))

    def maps(self, req):
        rows = self.db.q("SELECT * FROM maps ORDER BY approved ASC, first_seen DESC LIMIT 300")
        tr = ""
        for r in rows:
            acts = (self.mini(req, "/admin/maps/approve", "Approve", [("crc", r["crc"])]) if not r["approved"] else "") + \
                self.mini(req, "/admin/maps/delete", "Delete", [("crc", r["crc"])], "danger")
            tr += ("<tr><td><code>%s</code></td><td>%s</td><td>%s</td><td class=\"num\">%d</td><td class=\"acts\">%s</td></tr>"
                   % (e(r["crc"]), e(r["name"] or "-"), "approved" if r["approved"] else "WAITING", r["seen"], acts))
        add = self.form(req, "/admin/maps/approve", '<p><label for="crc">Map CRC</label><input id="crc" name="crc" maxlength="14" required> '
                        '<label for="name">Name</label><input id="name" name="name" maxlength="48"></p>', "Approve a map by CRC")
        table = ('<div class="scroll"><table><thead><tr><th>CRC</th><th>Name</th><th>Status</th><th class="num">Seen</th><th></th></tr></thead>'
                 '<tbody>%s</tbody></table></div>' % (tr or '<tr><td colspan="5" class="dim">No maps yet.</td></tr>'))
        return self.respond(req, 200, "Maps", self.shell(req, "Maps", table + "<h2>Add</h2>" + add))

    def courses(self, req):
        rows = self.db.q("SELECT c.*, (SELECT COUNT(*) FROM course_scores s WHERE s.hash = c.hash) AS n FROM courses c "
                         "ORDER BY approved ASC, sort, name LIMIT 500")
        tr = ""
        for r in rows:
            acts = (self.mini(req, "/admin/courses/approve", "Approve", [("hash", r["hash"])]) if not r["approved"] else "") + \
                self.mini(req, "/admin/courses/delete", "Delete", [("hash", r["hash"])], "danger")
            tr += ("<tr><td>%s</td><td><code>%s</code></td><td>%s</td><td class=\"num\">%d</td><td class=\"acts\">%s</td></tr>"
                   % (e(r["name"] or "-"), e(r["hash"][:16]), "approved" if r["approved"] else "WAITING", r["n"], acts))
        table = ('<div class="scroll"><table><thead><tr><th>Name</th><th>Digest</th><th>Status</th><th class="num">Scores</th><th></th></tr></thead>'
                 '<tbody>%s</tbody></table></div>' % (tr or '<tr><td colspan="5" class="dim">No courses yet.</td></tr>'))
        return self.respond(req, 200, "Courses", self.shell(req, "Courses", table))

    def messages(self, req):
        rows = self.db.q("SELECT * FROM messages ORDER BY id DESC LIMIT 50")
        tr = ""
        for r in rows:
            acts = self.mini(req, "/admin/messages/toggle", "Turn off" if r["active"] else "Turn on", [("id", str(r["id"]))]) + \
                self.mini(req, "/admin/messages/delete", "Delete", [("id", str(r["id"]))], "danger")
            tr += ("<tr><td class=\"num\">%d</td><td>%s</td><td><b>%s</b> %s</td><td class=\"acts\">%s</td></tr>"
                   % (r["id"], "on" if r["active"] else "off", e(r["header"]), e(r["body"][:160]), acts))
        add = self.form(req, "/admin/messages/add",
                        '<p><label for="header">Headline</label><input id="header" name="header" maxlength="60" required></p>'
                        '<p><label for="body">Text</label><textarea id="body" name="body" maxlength="1000" rows="4" required></textarea></p>',
                        "Publish message")
        table = ('<div class="scroll"><table><thead><tr><th class="num">ID</th><th>Shown</th><th>Message</th><th></th></tr></thead>'
                 '<tbody>%s</tbody></table></div>' % (tr or '<tr><td colspan="4" class="dim">No messages.</td></tr>'))
        return self.respond(req, 200, "Messages", self.shell(req, "Messages", "<p class=\"dim\">Players see the newest active message once, in the game.</p>"
                                                          + table + "<h2>New message</h2>" + add))

    def account(self, req):
        a = self.db.one("SELECT * FROM admin_user WHERE id = 1")
        sessions = self.count("SELECT COUNT(*) FROM admin_sessions")
        info = ('<p>Signed in as <b>%s</b> &middot; notices go to <b>%s</b> &middot; open admin sessions: %d</p>'
                % (e(a["name"]), e(a["email"]), sessions))
        pw = self.form(req, "/admin/account/password",
                       self.field("current", "Current password", "password", maxlen=128, extra='autocomplete="current-password"') +
                       self.field("password", "New password", "password", maxlen=128, hint="at least %d characters" % self.cfg.admin_min_password,
                                  extra='autocomplete="new-password"') +
                       self.field("password2", "New password again", "password", maxlen=128, extra='autocomplete="new-password"'),
                       "Change password")
        out = self.form(req, "/admin/account/signout-others", "", "Sign out all other sessions", "inline")
        return self.respond(req, 200, "Account", self.shell(req, "Account", info + "<h2>Password</h2>" + pw + "<h2>Sessions</h2>" + out
                                                           + self.audit_table(50, "Audit log")
                                                           + '<p class="small dim">To change the e-mail address, or if you forget the password, run '
                                                             '<code>python -m orbz_server admin-web reset</code> on the server and set the account up again.</p>'))

    # ------------------------------------------------------------------ POST: actions (signed in)
    def admin_post(self, req):
        f, p = req.form, req.path
        if p == "/admin/logout":
            self.db.x("DELETE FROM admin_sessions WHERE token_hash = ?", (req.session["token_hash"],))
            self.audit(req, "logout")
            req.out.append(_cookie_line(COOKIE_SESSION, "", True))
            return self.redirect(req, "/admin")
        if p == "/admin/account/signout-others":
            self.db.x("DELETE FROM admin_sessions WHERE token_hash != ?", (req.session["token_hash"],))
            self.audit(req, "signout-others")
            return self.redirect(req, "/admin/account", "out")
        if p == "/admin/account/password":
            return self.change_password(req)
        m = re.match(r"^/admin/players/([0-9]{1,10})/(disable|enable|logout|delete)\Z", p)
        if m:
            return self.player_action(req, int(m.group(1)), m.group(2))
        m = re.match(r"^/admin/matches/([0-9]{1,10})/restore\Z", p)
        if m:
            done = self.app.rank.restore_match(int(m.group(1)), req.now)
            if done is None:
                return self.redirect(req, "/admin/matches", "bad")
            self.audit(req, "match-restore", "#%s: %s" % (m.group(1), ", ".join("%d:%d/%d" % t for t in done)))
            page = req.form.get("page", "1")
            return self.redirect(req, "/admin/matches" + ("?page=" + page if re.match(r"^[0-9]{1,5}\Z", page) else ""), "done")
        m = re.match(r"^/admin/matches/([0-9]{1,10})/void\Z", p)
        if m:
            done = self.app.rank.void_match(int(m.group(1)))
            if done is None:
                return self.redirect(req, "/admin/matches", "bad")
            self.audit(req, "match-void", "#%s: %s" % (m.group(1), ", ".join("%d:%d/%d" % t for t in done)))
            page = req.form.get("page", "1")
            return self.redirect(req, "/admin/matches" + ("?page=" + page if re.match(r"^[0-9]{1,5}\Z", page) else ""), "done")
        if p in ("/admin/maps/approve", "/admin/maps/delete"):
            crc = f.get("crc", "").strip()
            if not _CRC.match(crc):
                return self.redirect(req, "/admin/maps", "bad")
            if p.endswith("approve"):
                name = _CTRL1.sub("", f.get("name", ""))[:48]
                self.db.x("INSERT INTO maps (crc, platform, name, approved, first_seen, seen) VALUES (?,?,?,1,?,0) "
                          "ON CONFLICT(crc) DO UPDATE SET approved = 1, name = CASE WHEN excluded.name != '' THEN excluded.name ELSE name END",
                          (crc, "", name, req.now))
                self.audit(req, "map-approve", crc)
            else:
                self.db.x("DELETE FROM maps WHERE crc = ?", (crc,))
                self.audit(req, "map-delete", crc)
            return self.redirect(req, "/admin/maps", "done")
        if p in ("/admin/courses/approve", "/admin/courses/delete"):
            h = f.get("hash", "")
            if not _HASH.match(h) or not self.db.one("SELECT 1 FROM courses WHERE hash = ?", (h,)):
                return self.redirect(req, "/admin/courses", "bad")
            if p.endswith("approve"):
                self.db.x("UPDATE courses SET approved = 1 WHERE hash = ?", (h,))
                self.audit(req, "course-approve", h[:16])
            else:
                with self.db.transaction():
                    self.db.x("DELETE FROM course_scores WHERE hash = ?", (h,))
                    self.db.x("DELETE FROM course_times WHERE hash = ?", (h,))
                    self.db.x("DELETE FROM courses WHERE hash = ?", (h,))
                self.audit(req, "course-delete", h[:16])
            return self.redirect(req, "/admin/courses", "done")
        if p == "/admin/messages/add":
            head, body = _CTRL1.sub(" ", f.get("header", "")).strip()[:60], _CTRL.sub("", f.get("body", "")).strip()[:1000]
            if not head or not body:
                return self.redirect(req, "/admin/messages", "bad")
            self.db.x("INSERT INTO messages (ts, header, body) VALUES (?,?,?)", (req.now, head, body))
            self.audit(req, "message-add", head[:40])
            return self.redirect(req, "/admin/messages", "done")
        if p in ("/admin/messages/toggle", "/admin/messages/delete"):
            mid = f.get("id", "")
            if not _INT.match(mid):
                return self.redirect(req, "/admin/messages", "bad")
            if p.endswith("toggle"):
                self.db.x("UPDATE messages SET active = 1 - active WHERE id = ?", (int(mid),))
            else:
                self.db.x("DELETE FROM messages WHERE id = ?", (int(mid),))
            self.audit(req, "message-" + p.rsplit("/", 1)[-1], mid)
            return self.redirect(req, "/admin/messages", "done")
        raise Bad(404)

    def player_action(self, req, pid, act):
        r = self.db.one("SELECT * FROM players WHERE id = ?", (pid,))
        if not r:
            return self.redirect(req, "/admin/players", "bad")
        back = "/admin/player/%d" % pid if req.form.get("to") == "player" else "/admin/players"
        if back == "/admin/players":
            q, page = req.form.get("q", "")[:32], req.form.get("page", "1")
            if re.match(r"^[A-Za-z0-9_.-]*\Z", q) and re.match(r"^[0-9]{1,5}\Z", page):
                back += "?page=%s%s" % (page, ("&q=" + q) if q else "")
        if act in ("disable", "enable"):
            self.db.x("UPDATE players SET disabled = ? WHERE id = ?", (1 if act == "disable" else 0, pid))
            if act == "disable":
                self.db.x("DELETE FROM sessions WHERE player_id = ?", (pid,))
        elif act == "logout":
            self.db.x("DELETE FROM sessions WHERE player_id = ?", (pid,))
        else:
            if req.form.get("confirm", "").strip().lower() != r["name"].lower():
                return self.redirect(req, back, "wrong")
            with self.db.transaction():
                for sql in ("DELETE FROM sessions WHERE player_id = ?", "DELETE FROM solo_scores WHERE player_id = ?",
                            "DELETE FROM course_scores WHERE player_id = ?", "DELETE FROM course_times WHERE player_id = ?",
                            "DELETE FROM match_players WHERE player_id = ?",
                            "DELETE FROM players WHERE id = ?"):
                    self.db.x(sql, (pid,))
            back = "/admin/players"
        self.audit(req, "player-" + act, "%s #%d" % (r["name"], pid))
        return self.redirect(req, back, "done")

    def change_password(self, req):
        f = req.form
        if self.fail_limited(req, "adminfail", 8, 60):
            return self.redirect(req, "/admin/account", "bad")
        a = self.db.one("SELECT * FROM admin_user WHERE id = 1")
        if not auth.verify_password(f.get("current", "")[:200], a["pass_hash"]):
            self.th.hit("adminfail", req.ip, req.now)
            self.th.hit("adminfail", "*", req.now)
            self.audit(req, "password-change-failed")
            return self.redirect(req, "/admin/account", "bad")
        if self.valid_new_password(f.get("password", ""), f.get("password2", ""), a["name"]):
            return self.redirect(req, "/admin/account", "bad")
        self.db.x("UPDATE admin_user SET pass_hash = ? WHERE id = 1", (auth.hash_password(f["password"]),))
        self.db.x("DELETE FROM admin_sessions WHERE token_hash != ?", (req.session["token_hash"],))
        self.audit(req, "password-changed")
        try:
            self.mailer.send(a["email"], "%s admin password changed" % self.cfg.web_site_name,
                             "The administrator password on %s was changed from %s. If that was not you, run "
                             "`python -m orbz_server admin-web reset` on the server now.\n" % (self.cfg.web_site_name, net_key(req.ip)))
        except Exception:
            log.exception("password-change notice not sent")
        return self.redirect(req, "/admin/account", "pw")
