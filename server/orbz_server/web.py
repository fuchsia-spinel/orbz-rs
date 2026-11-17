"""The public web site: a home page, the leaderboards the game shows, and a page for every player.

Read-only and script-free. Every response is a finished HTML page (or a stylesheet / picture); there is no JavaScript anywhere
and the Content-Security-Policy forbids it (`default-src 'none'`), so even a page that somehow carried a script tag would not
run it. Nothing here writes to the database.

Pages (GET / HEAD only):
    /                       home: what this is, how to connect, top players
    /ranks[?page=n]         player ranks (the game's Ranks window)
    /solo                   the Solo challenges, best score of each
    /solo/<n>[?page=n]      one challenge's leaderboard (n counts from 1, like "Challenge #n" in the game)
    /courses                every verified course
    /course/<digest>[?page] one course's leaderboard
    /player/<id>            a player: rank, rating, every personal best with a link to that board
    /search?name=<text>     find a player by name (an exact name goes straight to the player)
    /static/style.css, /static/img/<name>

What comes in through the address is checked before anything else happens (see `handle`): the whole request target must be
short and made of a small safe alphabet, the path must match one of the patterns above exactly, only the query parameters that
page knows are accepted, each at most once, and each must match its own strict pattern (a page number, a player name). Anything
else is answered with a plain error page that does not repeat what was sent. Every value that reaches the HTML (names, course
titles, numbers) goes through `html.escape`; ids and ranks are formatted from integers.
"""
import hashlib
import html
import logging
import os
import re
import threading
import time
from collections import OrderedDict, deque
from urllib.parse import parse_qsl

from .ipaddr import net_key
from . import webassets

log = logging.getLogger("orbz_server.web")

NAV = (("/", "Home"), ("/ranks", "Player Ranks"), ("/solo", "Solo Challenges"), ("/courses", "Courses"))

CSP = ("default-src 'none'; img-src 'self'; style-src 'self'; form-action 'self'; base-uri 'none'; "
       "frame-ancestors 'none'")

_TARGET_OK = re.compile(r"^/[A-Za-z0-9._~/?=&%+-]{0,511}\Z")
_PAGE = re.compile(r"^[1-9][0-9]{0,3}\Z")
_SORT = re.compile(r"^-?[0-9]{1,6}\Z")
_CTRL = re.compile(r"[\x00-\x1f\x7f^]")
_IMG = re.compile(r"^/static/img/([a-z0-9][a-z0-9_.-]{0,60}\.(?:png|jpg))\Z")
MAX_ID = 2 ** 31 - 1


def clock_text(ms):
    """A time in milliseconds as m:ss.t (1:05.3)."""
    ms = max(0, int(ms))
    return "%d:%02d.%d" % (ms // 60000, ms // 1000 % 60, ms // 100 % 10)


class Bad(Exception):
    def __init__(self, status):
        self.status = status


def e(s):
    return html.escape(str(s), quote=True)


def n(v):
    return "{:,}".format(int(v))


def when(ts):
    try:
        return time.strftime("%Y-%m-%d", time.gmtime(int(ts)))
    except (ValueError, OverflowError, OSError):
        return "-"


def v_page(v):
    if not _PAGE.match(v):
        raise Bad(400)
    return int(v)


def v_name(v):
    if not (1 <= len(v) <= 32) or _CTRL.search(v) or len(v.encode("utf-8")) > 32:
        raise Bad(400)
    return v


def _like(s):
    return s.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")


STYLE = """\
:root{--navy:#0a1040;--panel:rgba(8,14,64,.86);--edge:#d62828;--gold:#ffe94a;--ink:#f4f6ff;--dim:#aab4f0;--row:rgba(255,255,255,.06)}
*{box-sizing:border-box}
html{background:#1a1fa8}
body{margin:0;color:var(--ink);font:16px/1.45 Verdana,Tahoma,Arial,sans-serif;background:#1a1fa8 url(/static/img/background.jpg) center top/cover fixed no-repeat;min-height:100vh}
a{color:#9fd0ff}a:hover{color:var(--gold)}a:focus-visible{outline:2px solid var(--gold);outline-offset:2px}
header{max-width:1000px;margin:0 auto;padding:14px 16px 0;display:flex;flex-wrap:wrap;align-items:center;gap:8px 20px}
header img.logo{height:84px;width:auto;display:block}
.sitename{font-size:1.9rem;font-weight:bold;color:var(--gold);text-shadow:2px 2px 0 #7a0c0c}
nav{display:flex;flex-wrap:wrap;gap:6px;margin-left:auto}
nav a{display:block;padding:7px 14px;color:var(--ink);background:var(--panel);border:2px solid var(--edge);text-decoration:none;font-weight:bold;border-radius:3px}
nav a:hover,nav a[aria-current]{background:var(--edge);color:#fff}
main{max-width:1000px;margin:14px auto;padding:0 16px}
.panel{background:var(--panel);border:2px solid var(--edge);border-radius:4px;padding:16px 20px;margin:0 0 16px}
h1,h2,h3{color:var(--gold);text-shadow:2px 2px 0 #7a0c0c;margin:.2em 0 .5em;line-height:1.15}
h1{font-size:1.8rem}h2{font-size:1.35rem}
p{margin:.5em 0}.dim{color:var(--dim)}.small{font-size:.85rem}
table{width:100%;border-collapse:collapse}
th{text-align:left;color:var(--gold);border-bottom:2px solid var(--edge);padding:5px 8px;white-space:nowrap}
td{padding:5px 8px;border-bottom:1px solid rgba(255,255,255,.12);vertical-align:middle}
tbody tr:nth-child(odd){background:var(--row)}
td.num,th.num{text-align:right;font-variant-numeric:tabular-nums}
td.rank{width:4.5em;color:var(--gold);font-weight:bold}
.medal{width:20px;height:20px;vertical-align:middle;margin-right:4px}
.scroll{overflow-x:auto}
.cards{display:grid;grid-template-columns:repeat(auto-fill,minmax(210px,1fr));gap:12px;margin:0;padding:0;list-style:none}
.card{display:block;background:rgba(0,0,0,.28);border:2px solid #31398f;border-radius:4px;text-decoration:none;color:var(--ink);overflow:hidden;height:100%}
.card:hover{border-color:var(--gold)}
.card img{display:block;width:100%;height:auto;aspect-ratio:4/3;object-fit:cover;background:#101a70}
.card .noimg{aspect-ratio:4/3;background:linear-gradient(135deg,#1b2399,#0a1040)}
.card .body{padding:8px 10px}.card b{color:var(--gold)}
.hero{display:flex;flex-wrap:wrap;gap:16px;align-items:center}
.hero img{max-width:100%;height:auto}
.sprite{display:inline-block;width:204px;height:53px;background-repeat:no-repeat;background-position:0 0;margin:4px 8px 4px 0;vertical-align:middle}
.sprite:hover,.sprite:focus-visible{background-position:0 -53px}
.sprite.solo{background-image:url(/static/img/btn-solo.png)}
.sprite.ranks{background-image:url(/static/img/btn-ranks.png)}
.pic{width:220px;max-width:100%}
.sr{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}
.pager{display:flex;gap:10px;align-items:center;margin:10px 0 0}
.pager a,.pager span{padding:4px 12px;border:2px solid var(--edge);border-radius:3px;text-decoration:none;background:rgba(0,0,0,.25)}
.pager span{opacity:.5}
.cols{display:grid;grid-template-columns:repeat(auto-fit,minmax(280px,1fr));gap:16px}
.stat{display:inline-block;margin:0 22px 6px 0}.stat b{display:block;font-size:1.5rem;color:var(--gold)}
form.search{display:flex;gap:6px}
form.search input[type=text]{width:12em;padding:6px 8px;border:2px solid var(--edge);border-radius:3px;background:#fff;color:#000;font:inherit}
form.search button{padding:6px 12px;border:2px solid var(--edge);border-radius:3px;background:var(--edge);color:#fff;font:inherit;font-weight:bold;cursor:pointer}
code{background:rgba(0,0,0,.4);padding:1px 5px;border-radius:3px}
pre{background:rgba(0,0,0,.45);padding:10px 12px;border-radius:3px;overflow-x:auto}
footer{max-width:1000px;margin:0 auto 30px;padding:0 16px;color:var(--dim);font-size:.82rem}
.narrow{max-width:520px;margin-left:auto;margin-right:auto}
.aform label{display:block;font-weight:bold;margin:.5em 0 .15em}
.aform input[type=text],.aform input[type=password],.aform input[type=email],.aform textarea{width:100%;max-width:100%;padding:7px 9px;border:2px solid var(--edge);border-radius:3px;background:#fff;color:#000;font:inherit}
.aform button{padding:7px 16px;border:2px solid var(--edge);border-radius:3px;background:var(--edge);color:#fff;font:inherit;font-weight:bold;cursor:pointer;margin-top:6px}
.aform button:hover{background:#f03a3a}
.aform.inline{display:inline-block;margin:0 6px 4px 0}.aform.inline button{margin:0;padding:3px 10px;font-size:.9rem}
.aform.inline input[type=text]{width:12em;padding:4px 8px}
.aform.danger button{background:#7a0c0c}
.aform .small{display:block}
.subnav{display:flex;flex-wrap:wrap;gap:6px;align-items:center;margin-bottom:10px}
.subnav a{padding:5px 12px;color:var(--ink);border:2px solid var(--edge);border-radius:3px;text-decoration:none;background:rgba(0,0,0,.25)}
.subnav a[aria-current]{background:var(--edge);color:#fff}.subnav .grow{flex:1}
.notice{margin:.6em 0;padding:8px 12px;border:2px solid #3aa655;border-radius:3px;background:rgba(58,166,85,.2)}
.notice.bad{border-color:var(--edge);background:rgba(214,40,40,.25)}
td.acts{white-space:nowrap}
@media (max-width:640px){header img.logo{height:60px}nav{margin-left:0}body{background-attachment:scroll}.panel{padding:12px}}
"""


class Web:
    def __init__(self, app, now=time.time):
        self.app, self.cfg, self.db, self.rank = app, app.cfg, app.db, app.rank
        self.now = now
        self.catalog = webassets.load_catalog(self.cfg.web_dir)
        self.images = webassets.asset_names(self.catalog)
        self.have_images = {n for n in self.images if self._image_path(n)}
        self._files = {}
        self._cache = OrderedDict()
        self._hits = {}
        self._lock = threading.Lock()
        self._css = STYLE.encode("ascii")
        self._css_tag = '"%s"' % hashlib.sha256(self._css).hexdigest()[:16]
        self.routes = [
            (re.compile(r"^/\Z"), self.home, {}),
            (re.compile(r"^/ranks\Z"), self.ranks, {"page": v_page}),
            (re.compile(r"^/solo\Z"), self.solo_index, {}),
            (re.compile(r"^/solo/([0-9]{1,4})\Z"), self.solo_board, {"page": v_page}),
            (re.compile(r"^/courses\Z"), self.courses_index, {}),
            (re.compile(r"^/course/([0-9a-f]{64})\Z"), self.course_board, {"page": v_page}),
            (re.compile(r"^/player/([0-9]{1,10})\Z"), self.player, {}),
            (re.compile(r"^/search\Z"), self.search, {"name": v_name}),
        ]

    # ------------------------------------------------------------------ entry point
    def handle(self, method, target, ip, if_none_match=""):
        """-> (status, headers dict, body bytes). Never raises for a bad request."""
        try:
            if method not in ("GET", "HEAD"):
                return self._error(405, {"Allow": "GET, HEAD"})
            if not _TARGET_OK.match(target):
                return self._error(400 if len(target) <= 512 else 414)
            path, _, query = target.partition("?")
            if path == "/static/style.css":
                return self._static(self._css, "text/css; charset=utf-8", self._css_tag, if_none_match)
            m = _IMG.match(path)
            if m:
                return self._image(m.group(1), if_none_match)
            if self._limited(ip):
                return self._error(429, {"Retry-After": "30"})
            for rx, fn, spec in self.routes:
                mm = rx.match(path)
                if mm:
                    params = self._params(query, spec)
                    return self._run(fn, target, mm.groups(), params)
            return self._error(404)
        except Bad as b:
            return self._error(b.status)
        except Exception:
            log.exception("web request failed for %s", ip)
            return self._error(500)

    # ------------------------------------------------------------------ validation of what the address carries
    @staticmethod
    def _params(query, spec):
        if not query:
            return {}
        if not spec:
            raise Bad(400)
        try:
            pairs = parse_qsl(query, keep_blank_values=True, strict_parsing=True, encoding="utf-8", errors="strict",
                              max_num_fields=len(spec))
        except ValueError:
            raise Bad(400)
        out = {}
        for k, v in pairs:
            if k not in spec or k in out:        # unknown or repeated parameter
                raise Bad(400)
            out[k] = spec[k](v)
        return out

    def _limited(self, ip):
        limit = self.cfg.web_requests_per_minute
        if limit <= 0:
            return False
        t = self.now()
        with self._lock:
            if len(self._hits) > 20000:
                self._hits = {k: d for k, d in self._hits.items() if d and t - d[-1] < 60}
            d = self._hits.setdefault(net_key(ip), deque())
            while d and t - d[0] >= 60:
                d.popleft()
            if len(d) >= limit:
                return True
            d.append(t)
        return False

    # ------------------------------------------------------------------ responses
    def _headers(self, ctype, extra=None):
        h = {"Content-Type": ctype,
             "Content-Security-Policy": CSP,
             "X-Content-Type-Options": "nosniff",
             "X-Frame-Options": "DENY",
             "Referrer-Policy": "no-referrer",
             "Cross-Origin-Resource-Policy": "same-origin",
             "Strict-Transport-Security": "max-age=31536000"}
        if extra:
            h.update(extra)
        return h

    def _error(self, status, extra=None):
        text = {400: "That address is not valid.", 404: "There is nothing at this address.",
                405: "This site only answers GET requests.", 414: "That address is too long.",
                429: "Too many requests. Please wait a moment.", 500: "Something went wrong on our side."}.get(status, "Error")
        body = self.layout("Error", '<div class="panel"><h1>%s</h1><p>%s</p><p><a href="/">Back to the home page</a></p></div>'
                           % (status, e(text)))
        h = self._headers("text/html; charset=utf-8", dict(extra or {}, **{"Cache-Control": "no-store"}))
        return status, h, body.encode("utf-8")

    def _static(self, data, ctype, etag, inm):
        h = self._headers(ctype, {"Cache-Control": "public, max-age=86400", "ETag": etag})
        if inm and inm.strip() == etag:
            return 304, h, b""
        return 200, h, data

    def _image_path(self, name):
        if not self.cfg.web_dir or name not in self.images:
            return None
        p = os.path.join(self.cfg.web_dir, "img", name)
        try:
            if os.path.isfile(p) and 0 < os.path.getsize(p) <= 4 << 20:
                return p
        except OSError:
            pass
        return None

    def _image(self, name, inm):
        if name not in self.images:
            return self._error(404)
        with self._lock:
            ent = self._files.get(name)
        if ent is None:
            p = self._image_path(name)
            if p is None:
                return self._error(404)
            with open(p, "rb") as f:
                data = f.read()
            ent = (data, '"%s"' % hashlib.sha256(data).hexdigest()[:16])
            with self._lock:
                self._files[name] = ent
        ctype = "image/png" if name.endswith(".png") else "image/jpeg"
        return self._static(ent[0], ctype, ent[1], inm)

    def _run(self, fn, target, groups, params):
        ttl = self.cfg.web_cache_seconds
        cacheable = ttl > 0 and fn != self.search
        key = target
        t = self.now()
        if cacheable:
            with self._lock:
                c = self._cache.get(key)
                if c and c[0] > t:
                    return c[1]
        r = fn(*groups, **params)
        status, body = r
        if status == 303:                             # a redirect: `body` is its extra headers
            return status, self._headers("text/html; charset=utf-8", dict(body, **{"Cache-Control": "no-store"})), b""
        res = (status, self._headers("text/html; charset=utf-8", {"Cache-Control": "public, max-age=%d" % max(0, ttl)}),
               body.encode("utf-8"))
        if cacheable and status == 200:
            with self._lock:
                self._cache[key] = (t + ttl, res)
                while len(self._cache) > 512:
                    self._cache.popitem(last=False)
        return res

    # ------------------------------------------------------------------ layout pieces
    def layout(self, title, body, active=""):
        name = self.cfg.web_site_name
        logo = "logo.png" in self.have_images
        links = "".join('<a href="%s"%s>%s</a>' % (href, ' aria-current="page"' if href == active else "", e(label))
                        for href, label in NAV)
        head = ('<a href="/"><img class="logo" src="/static/img/logo.png" alt="%s" width="187" height="75"></a>' % e(name)
                if logo else '<a class="sitename" href="/">%s</a>' % e(name))
        search = ('<form class="search" action="/search" method="get"><label class="sr" for="q">Player name</label>'
                  '<input id="q" type="text" name="name" maxlength="32" placeholder="Find a player" autocomplete="off">'
                  '<button type="submit">Search</button></form>')
        return ('<!doctype html>\n<html lang="en"><head><meta charset="utf-8">'
                '<meta name="viewport" content="width=device-width, initial-scale=1">'
                '<meta name="referrer" content="no-referrer">'
                '<title>%s</title><link rel="stylesheet" href="/static/style.css"></head><body>'
                '<header>%s<nav aria-label="Main">%s</nav>%s</header><main>%s</main>'
                '<footer><p>Orbz and its artwork belong to their makers. This site shows the rankings of an unofficial '
                'community server; it is not affiliated with them.</p></footer></body></html>\n'
                % (e(title + " - " + name if title != name else name), head, links, search, body))

    def plink(self, pid, name):
        return '<a href="/player/%d">%s</a>' % (int(pid), e(name))

    def img(self, name, cls="", alt=""):
        if name in self.have_images:
            return '<img class="%s" src="/static/img/%s" alt="%s">' % (cls, e(name), e(alt))
        return ""

    def medal_for(self, score, ch):
        if not ch:
            return ""
        for kind in ("gold", "silver", "bronze"):
            if ch.get(kind) and score >= ch[kind]:
                return kind
        return ""

    def medal_cell(self, kind):
        if not kind:
            return ""
        icon = self.img(kind + "-small.png", "medal", kind.capitalize() + " medal")
        return icon + (e(kind.capitalize()) if not icon else "")

    def pager(self, base, page, pages):
        if pages <= 1:
            return ""
        prev = '<a href="%s?page=%d" rel="prev">&laquo; Previous</a>' % (base, page - 1) if page > 1 else "<span>&laquo; Previous</span>"
        nxt = '<a href="%s?page=%d" rel="next">Next &raquo;</a>' % (base, page + 1) if page < pages else "<span>Next &raquo;</span>"
        return '<div class="pager">%s<span>Page %d of %d</span>%s</div>' % (prev, page, pages, nxt)

    def course_of(self, sort):
        return self.catalog["courses"].get(str(int(sort)), {"name": "", "image": ""})

    def challenge_count(self):
        return len(self.catalog["challenges"])

    def challenge(self, idx):
        ch = self.catalog["challenges"]
        return ch[idx] if 0 <= idx < len(ch) else None

    def course_name(self, idx):
        ch = self.challenge(idx)
        return self.course_of(ch["course"])["name"] if ch else ""

    # ------------------------------------------------------------------ ranking queries (same order as the game's `range`)
    def _since(self):
        return int(self.now()) - 86400 * self.cfg.stats_days

    def ranked_total(self):
        return self.db.scalar("SELECT COUNT(*) FROM players p WHERE " + self.rank.ACTIVE, {"since": self._since()}, 0)

    def ranked_rows(self, limit, offset):
        return self.db.q(
            "SELECT p.id, p.name, p.rating,"
            " (SELECT COUNT(*) FROM match_players mp WHERE mp.player_id = p.id AND mp.ts >= :since) AS m,"
            " (SELECT COALESCE(SUM(win),0) FROM match_players mp WHERE mp.player_id = p.id AND mp.ts >= :since) AS w,"
            " (SELECT COALESCE(SUM(targets),0) FROM match_players mp WHERE mp.player_id = p.id AND mp.ts >= :since) AS t"
            " FROM players p WHERE " + self.rank.ACTIVE +
            " ORDER BY p.rating DESC, p.id ASC LIMIT :n OFFSET :o",
            {"since": self._since(), "n": limit, "o": offset})

    def rank_table(self, rows, first):
        out = ['<div class="scroll"><table><thead><tr><th>Rank</th><th>Player</th><th class="num">Wins</th>'
               '<th class="num">Matches</th><th class="num">Targets</th><th class="num">Rating</th></tr></thead><tbody>']
        for i, r in enumerate(rows):
            out.append('<tr><td class="rank">%d</td><td>%s</td><td class="num">%s</td><td class="num">%s</td>'
                       '<td class="num">%s</td><td class="num">%s</td></tr>'
                       % (first + i, self.plink(r["id"], r["name"]), n(r["w"]), n(r["m"]), n(r["t"]), n(round(r["rating"]))))
        out.append("</tbody></table></div>")
        return "".join(out)

    # ------------------------------------------------------------------ pages
    def home(self):
        cfg = self.cfg
        total = self.ranked_total()
        players = self.db.scalar("SELECT COUNT(*) FROM players WHERE disabled = 0", (), 0)
        solo = self.db.scalar("SELECT COUNT(*) FROM solo_scores s JOIN players p ON p.id = s.player_id WHERE p.disabled = 0", (), 0)
        top = self.ranked_rows(10, 0)
        sprites = ""
        for href, img, label in (("/solo", "btn-solo.png", "Solo Challenges"), ("/ranks", "btn-ranks.png", "Player Ranks")):
            if img in self.have_images:
                sprites += '<a class="sprite %s" href="%s"><span class="sr">%s</span></a>' % (img[4:-4], href, e(label))
        if not sprites:
            sprites = '<a href="/solo">Solo Challenges</a> &middot; <a href="/ranks">Player Ranks</a>'
        if cfg.public_url:
            connect = ('<p>Point the game at this server by putting one line in a file called <code>orbz.cfg</code> next to '
                       '<code>orbz.exe</code>:</p><pre>server = %s</pre>' % e(cfg.public_url))
        else:
            connect = ('<p>Put the address of this server in a file called <code>orbz.cfg</code> next to <code>orbz.exe</code>, '
                       'as <code>server = https://&lt;address&gt;:&lt;port&gt;</code>.</p>')
        download = ""
        if cfg.web_download_url:
            download = '<p><a href="%s">Download the port</a></p>' % e(cfg.web_download_url)
        body = (
            '<div class="panel"><div class="hero"><div><h1>%(name)s rankings</h1>'
            '<p>This is a community server for a Rust port of the game Orbz, originally made by 21-6 Productions. '
            'To play on this server, you need to download a new Rust port that works with the server. '
            '<br /><br /><b>This was made with AI assistance</b>. It basically wasn\'t getting done otherwise. '
            '<br /><br /><b>The Linux and macOS versions are untested</b>. Please send me any bug reports. '
            '<br /><br />Questions? Bug reports? Email <a href="mailto:fuchsia.spinel@pm.me">Fuchsia</a>.</p><p>%(sprites)s</p></div></div></div>'
            '<div class="cols"><div class="panel"><h2>About the port</h2>'
            '<p>This port is unofficial. The official game\'s data is being distributed with it, but only '
            'because the community was already doing that.</p>'
            '<p>Features:</p>'
            '<ul><li>All traffic is TLS encrypted (the original had weak encryption over HTTP).</li>'
            '<li>The server handles connections, so no more port forwarding (dedicated servers were removed, though).</li>'
            '<li>Online leaderboards for all courses, including modded courses (if they were added to the server). '
            'For now, only coursepackv6 (included in the download) is supported.</li></ul>'
            '%(download)s</div>'
            '<div class="panel"><h2>Play on this server</h2>'
            '<p>Create an account from the game\'s sign-in window, then your results appear here.</p>%(connect)s</div></div>'
            '<div class="panel"><h2>At a glance</h2>'
            '<span class="stat"><b>%(players)s</b>players</span><span class="stat"><b>%(total)s</b>ranked in the last %(days)d days</span>'
            '<span class="stat"><b>%(solo)s</b>Solo high scores</span></div>'
            '<div class="panel"><h2>Top players</h2>%(table)s<p class="small dim">You are ranked when you have played an online '
            'match in the last %(days)d days. <a href="/ranks">All ranks</a></p></div>'
            % {"name": e(cfg.web_site_name), "sprites": sprites, "download": download, "connect": connect,
               "players": n(players), "total": n(total), "solo": n(solo), "days": cfg.stats_days,
               "table": self.rank_table(top, 1) if top else "<p>No one is ranked yet.</p>"})
        return 200, self.layout(cfg.web_site_name, body, "/")

    def ranks(self, page=1):
        size = self.cfg.web_page_size
        total = self.ranked_total()
        pages = max(1, -(-total // size))
        if page > pages:
            raise Bad(404)
        rows = self.ranked_rows(size, (page - 1) * size)
        body = ('<div class="panel"><h1>Player Ranks</h1><p class="dim">Players who have played an online match in the last %d days, '
                'best rating first.</p>%s%s</div>'
                % (self.cfg.stats_days, self.rank_table(rows, (page - 1) * size + 1) if rows else "<p>No one is ranked yet.</p>",
                   self.pager("/ranks", page, pages)))
        return 200, self.layout("Player Ranks", body, "/ranks")

    def best_of_challenge(self, c):
        return self.db.one("SELECT s.score, p.id, p.name FROM solo_scores s JOIN players p ON p.id = s.player_id "
                           "WHERE s.challenge = ? AND p.disabled = 0 ORDER BY s.score DESC, s.ts ASC, p.id ASC LIMIT 1", (c,))

    def medal_legend(self, ch):
        parts = []
        for kind in ("gold", "silver", "bronze"):
            if ch.get(kind):
                parts.append('%s%s' % (self.img(kind + ".png", "medal", kind.capitalize()) or e(kind.capitalize()) + " ",
                                       n(ch[kind])))
        return " &nbsp; ".join(parts)

    def solo_index(self):
        count = self.challenge_count()
        if count:
            ids = list(range(count))
        else:
            ids = [r[0] for r in self.db.q("SELECT DISTINCT challenge FROM solo_scores ORDER BY challenge LIMIT 500")]
        rows = []
        for c in ids:
            ch = self.challenge(c)
            best = self.best_of_challenge(c)
            course = self.course_name(c)
            rows.append('<tr><td><a href="/solo/%d">Challenge #%d</a></td><td>%s</td><td>%s</td><td class="num">%s</td><td>%s</td></tr>'
                        % (c + 1, c + 1, e(course) or "&nbsp;", self.medal_legend(ch) if ch else "",
                           n(best["score"]) if best else "-", self.plink(best["id"], best["name"]) if best else ""))
        body = ('<div class="panel"><h1>Solo Challenges</h1><p class="dim">The best score anyone has posted on each challenge, '
                'with the scores that earn a medal. Choose a challenge for its leaderboard.</p>'
                '<div class="scroll"><table><thead><tr><th>Challenge</th><th>Course</th><th>Medals at</th>'
                '<th class="num">Best</th><th>Held by</th></tr></thead><tbody>%s</tbody></table></div></div>'
                % ("".join(rows) if rows else '<tr><td colspan="5">No scores yet.</td></tr>'))
        return 200, self.layout("Solo Challenges", body, "/solo")

    def solo_board(self, num, page=1):
        idx = int(num) - 1
        count = self.challenge_count()
        if idx < 0 or (count and idx >= count) or idx > self.cfg.max_challenge:
            raise Bad(404)
        ch = self.challenge(idx)
        size = self.cfg.web_page_size
        total = self.db.scalar("SELECT COUNT(*) FROM solo_scores s JOIN players p ON p.id = s.player_id "
                               "WHERE s.challenge = ? AND p.disabled = 0", (idx,), 0)
        pages = max(1, -(-total // size))
        if page > pages:
            raise Bad(404)
        rows = self.db.q("SELECT s.score, s.ts, p.id, p.name FROM solo_scores s JOIN players p ON p.id = s.player_id "
                         "WHERE s.challenge = ? AND p.disabled = 0 ORDER BY s.score DESC, s.ts ASC, p.id ASC LIMIT ? OFFSET ?",
                         (idx, size, (page - 1) * size))
        first = (page - 1) * size + 1
        trs = "".join('<tr><td class="rank">%d</td><td>%s</td><td class="num">%s</td><td>%s</td><td>%s</td></tr>'
                      % (first + i, self.plink(r["id"], r["name"]), n(r["score"]), self.medal_cell(self.medal_for(r["score"], ch)),
                         e(when(r["ts"]))) for i, r in enumerate(rows))
        course = self.course_name(idx)
        pic = self.course_of(ch["course"])["image"] if ch else ""
        head = '<h1>Challenge #%d</h1>' % (idx + 1)
        info = ""
        if course:
            info += "<p><b>%s</b>" % e(course)
            if ch and ch["minutes"]:
                info += " &middot; %d minute%s" % (ch["minutes"], "" if ch["minutes"] == 1 else "s")
            info += "</p>"
        if ch and ch["tip"]:
            info += '<p class="dim">%s</p>' % e(ch["tip"])
        if ch:
            info += "<p>%s</p>" % self.medal_legend(ch)
        art = ('<div class="pic">%s</div>' % self.img(pic, "", course)) if pic else ""
        nav = ""
        if idx > 0:
            nav += '<a href="/solo/%d">&laquo; Challenge #%d</a> ' % (idx, idx)
        nav += '<a href="/solo">All challenges</a>'
        if not count or idx + 1 < count:
            nav += ' <a href="/solo/%d">Challenge #%d &raquo;</a>' % (idx + 2, idx + 2)
        body = ('<div class="panel"><div class="hero">%s<div>%s%s</div></div><p class="small">%s</p></div>'
                '<div class="panel"><h2>Leaderboard</h2>%s%s</div>'
                % (art, head, info, nav,
                   ('<div class="scroll"><table><thead><tr><th>Place</th><th>Player</th><th class="num">Score</th><th>Medal</th>'
                    '<th>Date</th></tr></thead><tbody>%s</tbody></table></div>' % trs) if rows else "<p>No scores yet.</p>",
                   self.pager("/solo/%d" % (idx + 1), page, pages)))
        return 200, self.layout("Challenge #%d" % (idx + 1), body, "/solo")

    def courses(self):
        return self.db.q("SELECT c.hash, c.name, c.sort, (SELECT COUNT(*) FROM course_scores s JOIN players p ON p.id = s.player_id "
                         "WHERE s.hash = c.hash AND p.disabled = 0) AS n FROM courses c WHERE c.approved = 1 "
                         "ORDER BY c.sort, c.name, c.hash LIMIT 500")

    def courses_index(self):
        cards = []
        for c in self.courses():
            pic = self.course_of(c["sort"])["image"]
            art = self.img(pic, "", c["name"]) if pic else ""
            cards.append('<li><a class="card" href="/course/%s">%s<div class="body"><b>%s</b><br><span class="dim small">%s score%s</span></div></a></li>'
                         % (e(c["hash"]), art or '<div class="noimg"></div>', e(c["name"] or "Course"), n(c["n"]),
                            "" if c["n"] == 1 else "s"))
        body = ('<div class="panel"><h1>Courses</h1><p class="dim">Every course this server has verified: the official ones and the '
                'ones from course packs. Each has its own leaderboard.</p>%s</div>'
                % ('<ul class="cards">%s</ul>' % "".join(cards) if cards else "<p>No courses have been added yet.</p>"))
        return 200, self.layout("Courses", body, "/courses")

    def course_row(self, h):
        return self.db.one("SELECT hash, name, sort FROM courses WHERE hash = ? AND approved = 1", (h,))

    def course_board(self, h, page=1):
        c = self.course_row(h)
        if c is None:
            raise Bad(404)
        size = self.cfg.web_page_size
        total = self.db.scalar("SELECT COUNT(*) FROM course_scores s JOIN players p ON p.id = s.player_id "
                               "WHERE s.hash = ? AND p.disabled = 0", (h,), 0)
        pages = max(1, -(-total // size))
        if page > pages:
            raise Bad(404)
        rows = self.db.q("SELECT s.score, s.ts, p.id, p.name FROM course_scores s JOIN players p ON p.id = s.player_id "
                         "WHERE s.hash = ? AND p.disabled = 0 ORDER BY s.score DESC, s.ts ASC, p.id ASC LIMIT ? OFFSET ?",
                         (h, size, (page - 1) * size))
        first = (page - 1) * size + 1
        trs = "".join('<tr><td class="rank">%d</td><td>%s</td><td class="num">%s</td><td>%s</td></tr>'
                      % (first + i, self.plink(r["id"], r["name"]), n(r["score"]), e(when(r["ts"]))) for i, r in enumerate(rows))
        fast = self.db.q("SELECT s.ms, s.ts, p.id, p.name FROM course_times s JOIN players p ON p.id = s.player_id "
                         "WHERE s.hash = ? AND p.disabled = 0 ORDER BY s.ms ASC, s.ts ASC, p.id ASC LIMIT ?", (h, size))
        ftrs = "".join('<tr><td class="rank">%d</td><td>%s</td><td class="num">%s</td><td>%s</td></tr>'
                       % (1 + i, self.plink(r["id"], r["name"]), clock_text(r["ms"]), e(when(r["ts"]))) for i, r in enumerate(fast))
        pic = self.course_of(c["sort"])["image"]
        art = ('<div class="pic">%s</div>' % self.img(pic, "", c["name"])) if pic else ""
        users = [ch for ch in range(self.challenge_count()) if self.challenge(ch)["course"] == c["sort"]]
        also = ""
        if users:
            also = '<p class="small">Solo challenges on this course: %s</p>' % ", ".join(
                '<a href="/solo/%d">#%d</a>' % (u + 1, u + 1) for u in users)
        body = ('<div class="panel"><div class="hero">%s<div><h1>%s</h1><p class="dim">Course leaderboard: the best one-round score of every player, and the fastest time. Points are worth more the sooner they are scored.</p>%s'
                '<p class="small"><a href="/courses">All courses</a></p></div></div></div>'
                '<div class="panel"><h2>Leaderboard</h2>%s%s</div>'
                '<div class="panel"><h2>Fastest times</h2>%s</div>'
                % (art, e(c["name"] or "Course"), also,
                   ('<div class="scroll"><table><thead><tr><th>Place</th><th>Player</th><th class="num">Score</th><th>Date</th></tr></thead>'
                    '<tbody>%s</tbody></table></div>' % trs) if rows else "<p>No scores yet.</p>",
                   self.pager("/course/" + h, page, pages),
                   ('<div class="scroll"><table><thead><tr><th>Place</th><th>Player</th><th class="num">Time</th><th>Date</th></tr></thead>'
                    '<tbody>%s</tbody></table></div>' % ftrs) if fast else "<p>No times yet.</p>"))
        return 200, self.layout(c["name"] or "Course", body, "/courses")

    def player(self, pid):
        pid = int(pid)
        if not 1 <= pid <= MAX_ID:
            raise Bad(404)
        p = self.db.one("SELECT id, name, rating, created FROM players WHERE id = ? AND disabled = 0", (pid,))
        if p is None:
            raise Bad(404)
        now = int(self.now())
        rank = self.rank.rank_of(pid, now)
        m, w, t = self.rank.stats_of(pid, now)
        total = self.ranked_total()
        solo = self.db.q(
            "SELECT s.challenge, s.score, s.ts, 1 + (SELECT COUNT(*) FROM solo_scores o JOIN players q ON q.id = o.player_id "
            "WHERE o.challenge = s.challenge AND q.disabled = 0 AND (o.score > s.score OR (o.score = s.score AND "
            "(o.ts < s.ts OR (o.ts = s.ts AND o.player_id < s.player_id))))) AS pos "
            "FROM solo_scores s WHERE s.player_id = ? ORDER BY s.challenge LIMIT 1000", (pid,))
        cour = self.db.q(
            "SELECT c.hash, c.name, c.sort, s.score, s.ts, 1 + (SELECT COUNT(*) FROM course_scores o JOIN players q ON q.id = o.player_id "
            "WHERE o.hash = s.hash AND q.disabled = 0 AND (o.score > s.score OR (o.score = s.score AND "
            "(o.ts < s.ts OR (o.ts = s.ts AND o.player_id < s.player_id))))) AS pos "
            "FROM course_scores s JOIN courses c ON c.hash = s.hash AND c.approved = 1 WHERE s.player_id = ? "
            "ORDER BY c.sort, c.name LIMIT 1000", (pid,))
        ctimes = {r["hash"]: r["ms"] for r in self.db.q("SELECT hash, ms FROM course_times WHERE player_id = ? LIMIT 1000", (pid,))}
        medals = {"gold": 0, "silver": 0, "bronze": 0}
        srows = []
        for r in solo:
            ch = self.challenge(r["challenge"])
            kind = self.medal_for(r["score"], ch)
            if kind:
                medals[kind] += 1
            srows.append('<tr><td><a href="/solo/%d">Challenge #%d</a></td><td>%s</td><td class="num">%s</td><td>%s</td>'
                         '<td class="num">%s</td><td>%s</td></tr>'
                         % (r["challenge"] + 1, r["challenge"] + 1, e(self.course_name(r["challenge"])) or "&nbsp;", n(r["score"]),
                            self.medal_cell(kind), n(r["pos"]), e(when(r["ts"]))))
        crows = ['<tr><td><a href="/course/%s">%s</a></td><td class="num">%s</td><td class="num">%s</td><td class="num">%s</td><td>%s</td></tr>'
                 % (e(r["hash"]), e(r["name"] or "Course"), n(r["score"]), n(r["pos"]),
                    clock_text(ctimes[r["hash"]]) if r["hash"] in ctimes else "&nbsp;", e(when(r["ts"]))) for r in cour]
        rank_txt = ("#%s <span class=\"dim small\">of %s ranked</span>" % (n(rank), n(total))) if rank > 0 else \
            '<span class="dim">not ranked</span>'
        medal_txt = ""
        if solo and self.catalog["challenges"]:
            medal_txt = " &nbsp; ".join('%s%d' % (self.img(k + ".png", "medal", k.capitalize()) or e(k.capitalize()) + " ", medals[k])
                                        for k in ("gold", "silver", "bronze"))
        body = ('<div class="panel"><h1>%s</h1><span class="stat"><b>%s</b>rank</span><span class="stat"><b>%s</b>rating</span>'
                '<span class="stat"><b>%s</b>wins</span><span class="stat"><b>%s</b>matches</span><span class="stat"><b>%s</b>targets</span>'
                '<p class="small dim">Rank, wins, matches and targets count the last %d days. Member since %s.</p>%s</div>'
                '<div class="panel"><h2>Solo challenges</h2>%s</div><div class="panel"><h2>Courses</h2>%s</div>'
                % (e(p["name"]), rank_txt, n(round(p["rating"])), n(w), n(m), n(t), self.cfg.stats_days, e(when(p["created"])),
                   ("<p>%s</p>" % medal_txt) if medal_txt else "",
                   ('<div class="scroll"><table><thead><tr><th>Challenge</th><th>Course</th><th class="num">Best score</th><th>Medal</th>'
                    '<th class="num">Place</th><th>Date</th></tr></thead><tbody>%s</tbody></table></div>' % "".join(srows))
                   if srows else "<p>No Solo scores yet.</p>",
                   ('<div class="scroll"><table><thead><tr><th>Course</th><th class="num">Best score</th><th class="num">Place</th>'
                    '<th class="num">Best time</th><th>Date</th></tr></thead><tbody>%s</tbody></table></div>' % "".join(crows)) if crows else "<p>No course scores yet.</p>"))
        return 200, self.layout(p["name"], body, "")

    def search(self, name=None):
        if name is None:
            raise Bad(400)
        name = name.strip()
        if not name:
            raise Bad(400)
        hit = self.db.one("SELECT id FROM players WHERE name = ? AND disabled = 0", (name,))
        if hit is not None:
            return 303, {"Location": "/player/%d" % hit["id"]}
        rows = self.db.q("SELECT id, name FROM players WHERE name LIKE ? ESCAPE '\\' AND disabled = 0 ORDER BY name LIMIT 25",
                         (_like(name) + "%",))
        items = "".join("<li>%s</li>" % self.plink(r["id"], r["name"]) for r in rows)
        body = ('<div class="panel"><h1>Find a player</h1>%s</div>'
                % (("<p>Players whose name starts with what you typed:</p><ul>%s</ul>" % items) if items
                   else "<p>No player has a name that starts with that.</p>"))
        return 200, self.layout("Find a player", body, "")
