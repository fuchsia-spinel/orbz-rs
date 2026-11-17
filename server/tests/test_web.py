"""The public web site: pages, links, validation of everything the address carries, and no script anywhere."""
import json
import os
import re
import shutil
import sys
import tempfile
import unittest
from types import SimpleNamespace

from helpers import Env, T0
import htmlcheck
from orbz_server import webassets
from orbz_server.config import Config
from orbz_server.web import Web

H1, H2 = "a" * 64, "b" * 64
PNG = b"\x89PNG\r\n\x1a\n" + b"x" * 40
EVIL = '<script>alert(1)</script>'
EVIL2 = '"><img src=x onerror=alert(2)>'

CATALOG = {"version": 1,
           "challenges": [{"course": 0, "bronze": 100, "silver": 500, "gold": 1000, "minutes": 3, "rounds": 1, "bots": 0, "tip": "Hit <b>stars</b>."},
                          {"course": 1, "bronze": 200, "silver": 600, "gold": 1200, "minutes": 1, "rounds": 1, "bots": 0, "tip": ""}],
           "courses": {"0": {"name": "Boot Camp", "image": "bootcamp.jpg"}, "1": {"name": "Moon Base", "image": ""}}}


class Site(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="orbz-web-")
        os.makedirs(os.path.join(self.tmp, "img"))
        with open(os.path.join(self.tmp, "catalog.json"), "w") as f:
            json.dump(CATALOG, f)
        for n in ("logo.png", "gold.png", "gold-small.png", "bootcamp.jpg", "btn-solo.png"):
            with open(os.path.join(self.tmp, "img", n), "wb") as f:
                f.write(PNG)
        self.e = Env(web_dir=self.tmp, web_page_size=10, web_requests_per_minute=0)
        self.e.cfg.web_dir = self.tmp
        self.now = T0 + 100
        self.web = self.make_web()
        db = self.e.db
        self.ids = {}
        for i, name in enumerate(["alpha", "bravo", "charlie", EVIL, EVIL2, "delta"]):
            pid, tok = self.e.make(name, email="p%d@example.org" % i) if "<" not in name and '"' not in name else (self.raw_player(name), None)
            self.ids[name] = pid
            self.tok = self.tok if tok is None and hasattr(self, "tok") else tok or getattr(self, "tok", None)
        for pid, rating in zip(self.ids.values(), (1600, 1550, 1500, 1450, 1400, 1300)):
            db.x("UPDATE players SET rating = ? WHERE id = ?", (rating, pid))
        self.pids = list(self.ids.values())
        # alpha, bravo and the script-named player played a match (ranked); the others did not
        for k, pid in enumerate(self.pids[:2] + [self.ids[EVIL]]):
            db.x("INSERT INTO matches (ts,crc,platform,duration,rounds,players,sig,ip) VALUES (?,?,?,?,?,?,?,?)",
                 (T0 + 50, "1", "pc", 300, 3, 2, "s%d" % k, "ip"))
            db.x("INSERT INTO match_players (match_id,player_id,ts,score,targets,win) VALUES (?,?,?,?,?,?)",
                 (k + 1, pid, T0 + 50, 3000, 7 + k, 1 if k == 0 else 0))
        scores = {0: [(self.pids[0], 1500), (self.pids[1], 700), (self.pids[2], 150), (self.ids[EVIL], 1500)], 1: [(self.pids[1], 300)]}
        for ch, rows in scores.items():
            for j, (pid, sc) in enumerate(rows):
                db.x("INSERT INTO solo_scores VALUES (?,?,?,?)", (pid, ch, sc, T0 + 10 + j))
        db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,1,?)", (H1, "Boot Camp", 0, T0))
        db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,0,?)", (H2, "Unverified", 5, T0))
        db.x("INSERT INTO course_scores VALUES (?,?,?,?)", (self.pids[0], H1, 4000, T0 + 5))
        db.x("INSERT INTO course_scores VALUES (?,?,?,?)", (self.pids[1], H1, 4200, T0 + 6))
        db.x("INSERT INTO course_scores VALUES (?,?,?,?)", (self.pids[1], H2, 99, T0 + 6))

    def raw_player(self, name):
        cur = self.e.db.x("INSERT INTO players (name, pass_hash, created, rating) VALUES (?,?,?,1500)", (name, "x", T0))
        return cur.lastrowid

    def make_web(self):
        app = SimpleNamespace(cfg=self.e.cfg, db=self.e.db, rank=self.e.svc)
        return Web(app, now=lambda: self.now)

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def get(self, target, method="GET", ip="9.9.9.9", inm=""):
        st, h, body = self.web.handle(method, target, ip, inm)
        return st, h, body.decode("utf-8", "replace")

    def all_pages(self):
        a, b, c, d, ev = self.pids[0], self.pids[1], self.pids[2], self.pids[3], self.pids[4]
        return ["/", "/ranks", "/solo", "/solo/1", "/solo/2", "/courses", "/course/" + H1, "/player/%d" % a, "/player/%d" % d,
                "/player/%d" % ev, "/search?name=al", "/static/style.css"]


class Pages(Site):
    def test_every_page_renders(self):
        for t in self.all_pages():
            st, h, body = self.get(t)
            self.assertEqual(st, 200, t)
            self.assertIn("Content-Security-Policy", h, t)

    def test_every_page_is_well_formed_html(self):
        """Nothing a browser would have to repair: balanced and correctly nested tags, unique ids, escaped ampersands, doctype/title/charset."""
        variants = {"plain": {}, "with an address and a download link": {"public_url": "https://orbz.example.com:8443",
                                                                           "web_download_url": "https://example.org/orbz?a=1&b=2"}}
        for label, cfg in variants.items():
            for k, v in cfg.items():
                setattr(self.e.cfg, k, v)
            self.web = self.make_web()
            for t in self.all_pages():
                if t.endswith(".css"):
                    continue
                st, _, body = self.get(t)
                self.assertEqual(htmlcheck.check(body), [], "%s (%s)" % (t, label))
            self.assertEqual(htmlcheck.check(self.get("/nothing-here")[2]), [])          # the error page too
        self.assertIn("https://example.org/orbz?a=1&amp;b=2", self.get("/")[2])          # the download link is shown, escaped

    def test_the_html_checker_catches_what_it_is_for(self):
        doc = '<!doctype html>\n<html lang="en"><head><meta charset="utf-8"><title>t</title></head><body>%s</body></html>'
        for broken in ('<ul><li>a</li><div>b</div></ul>',                       # a panel left inside an unclosed list
                       '<div><ul><li>a</li></div>', '<p>text<div>block</div></p>', '<a href="/x"><a href="/y">z</a></a>',
                       '<div>open', '</div>', '<img src="/a.png">', '<div id="a"></div><div id="a"></div>',
                       '<p>fish & chips</p>', '<label for="nope">x</label>', '<table><td>x</td></table>'):
            self.assertNotEqual(htmlcheck.check(doc % broken), [], broken)
        self.assertEqual(htmlcheck.check(doc % '<div><ul><li>a</li></ul><p>x &amp; y<br></p><img src="/a" alt=""></div>'), [])

    def test_home_has_info_and_top_players(self):
        st, _, body = self.get("/")
        self.assertIn("About the port", body)
        self.assertIn("alpha", body)
        self.assertNotIn("orbz.cfg</code> next to <code>orbz.exe</code>:</p><pre>", body)     # no public_url configured
        self.e.cfg.public_url = "https://orbz.example.com:8443"
        self.web = self.make_web()
        self.assertIn("server = https://orbz.example.com:8443", self.get("/")[2])

    def test_ranks_order_matches_the_games_range_verb(self):
        _, _, body = self.get("/ranks")
        names = re.findall(r'<td class="rank">(\d+)</td><td><a href="/player/(\d+)">', body)
        game = self.e.call("range^1^10", token=self.tok).split("^")
        game_ids = game[2::7]
        self.assertEqual([int(i) for _, i in names], [int(i) for i in game_ids])
        self.assertEqual([int(r) for r, _ in names], list(range(1, len(names) + 1)))
        self.assertNotIn("delta", body)                                    # never played: not ranked

    def test_solo_board_places_medals_and_links(self):
        _, _, body = self.get("/solo/1")
        rows = re.findall(r'<td class="rank">(\d+)</td><td><a href="/player/(\d+)">(.*?)</a></td><td class="num">([\d,]+)</td>', body)
        self.assertEqual([(r[0], int(r[1]), r[3]) for r in rows],
                         [("1", self.pids[0], "1,500"), ("2", self.ids[EVIL], "1,500"), ("3", self.pids[1], "700"), ("4", self.pids[2], "150")])
        self.assertIn("Boot Camp", body)
        self.assertIn("Hit &lt;b&gt;stars&lt;/b&gt;.", body)               # catalogue text is escaped too
        self.assertIn("Gold medal", body)

    def test_solo_index_lists_challenges_with_best(self):
        _, _, body = self.get("/solo")
        self.assertIn('href="/solo/1"', body)
        self.assertIn('href="/solo/2"', body)
        self.assertIn('href="/player/%d"' % self.pids[0], body)

    def test_course_board_and_unverified_courses(self):
        _, _, body = self.get("/course/" + H1)
        self.assertLess(body.index("bravo"), body.index("alpha"))          # 4200 before 4000
        self.assertEqual(self.get("/course/" + H2)[0], 404)                # not approved: not public
        self.assertNotIn(H2, self.get("/courses")[2])
        self.assertIn(H1, self.get("/courses")[2])

    def test_player_page_shows_rank_and_every_best_with_board_links(self):
        a = self.pids[0]
        _, _, body = self.get("/player/%d" % a)
        self.assertIn("alpha", body)
        self.assertIn("#1", body)                                          # current rank
        self.assertIn('href="/solo/1"', body)
        self.assertIn("1,500", body)
        self.assertIn('href="/course/%s"' % H1, body)
        self.assertIn("4,000", body)
        # bravo: second on challenge 1 (tie broken by earlier time puts alpha first), only verified courses are listed
        _, _, bb = self.get("/player/%d" % self.pids[1])
        self.assertIn('href="/solo/2"', bb)
        self.assertNotIn(H2, bb)
        # a player who never played a match is "not ranked", not an error
        self.assertIn("not ranked", self.get("/player/%d" % self.pids[5])[2])

    def test_places_on_player_page_use_the_same_tie_break_as_the_board(self):
        _, _, body = self.get("/player/%d" % self.ids[EVIL])
        row = re.search(r'Challenge #1</a></td>.*?</tr>', body, re.S).group(0)
        self.assertRegex(row, r'<td class="num">2</td>')                   # same score as alpha, later: place 2

    def test_every_player_name_is_a_link_to_the_player_page(self):
        for t in ("/", "/ranks", "/solo", "/solo/1", "/course/" + H1, "/search?name=al"):
            _, _, body = self.get(t)
            for name in ("alpha", "bravo"):
                for m in re.finditer(r"(?<![\w>])%s(?![\w<])" % name, re.sub(r"<title>.*?</title>", "", body)):
                    self.assertTrue(body[:m.start()].endswith('">') and body[m.end():].startswith("</a>"), (t, name))

    def test_disabled_players_disappear_everywhere(self):
        a = self.pids[0]
        self.e.db.x("UPDATE players SET disabled = 1 WHERE id = ?", (a,))
        self.web = self.make_web()
        self.assertEqual(self.get("/player/%d" % a)[0], 404)
        for t in ("/", "/ranks", "/solo", "/solo/1", "/course/" + H1, "/search?name=alpha"):
            self.assertNotIn("alpha", self.get(t)[2], t)

    def test_search(self):
        st, h, _ = self.get("/search?name=Alpha")                          # exact, any case: straight to the player
        self.assertEqual((st, h["Location"]), (303, "/player/%d" % self.pids[0]))
        _, _, body = self.get("/search?name=br")
        self.assertIn("bravo", body)
        self.assertNotIn("alpha", body)
        self.assertIn("No player", self.get("/search?name=zzz")[2])
        # LIKE wildcards in the input are literal characters, not patterns
        for q in ("%25", "_", "%25%25%25"):
            self.assertIn("No player", self.get("/search?name=" + q)[2], q)

    def test_pages_are_paged(self):
        for i in range(25):
            pid = self.raw_player("filler%02d" % i)
            self.e.db.x("INSERT INTO solo_scores VALUES (?,?,?,?)", (pid, 1, 10 + i, T0))
        self.web = self.make_web()
        _, _, p1 = self.get("/solo/2")
        _, _, p3 = self.get("/solo/2?page=3")
        self.assertIn('href="/solo/2?page=2"', p1)
        self.assertIn("Page 3 of 3", p3)
        self.assertEqual(self.get("/solo/2?page=4")[0], 404)

    def test_pages_are_cached_briefly(self):
        calls = []
        orig = self.web.ranked_rows
        self.web.ranked_rows = lambda *a: calls.append(1) or orig(*a)
        self.get("/ranks")
        self.get("/ranks")
        self.assertEqual(len(calls), 1)
        self.now += 20
        self.get("/ranks")
        self.assertEqual(len(calls), 2)


class NoScript(Site):
    def test_no_script_no_handlers_no_inline_style_on_any_page(self):
        for t in self.all_pages() + ["/nope", "/ranks?page=x"]:
            st, h, body = self.get(t)
            if t.endswith(".css"):
                continue
            low = body.lower()
            self.assertNotIn("<script", low, t)
            self.assertNotRegex(low, r"<[^>]+\son\w+\s*=", t)
            self.assertNotIn("javascript:", low, t)
            self.assertNotRegex(low, r"<[^>]+\sstyle\s*=", t)
            self.assertNotIn("<iframe", low)
            self.assertNotIn("<object", low)
            self.assertNotIn("<embed", low)
            self.assertNotIn("<link rel=\"stylesheet\" href=\"http", low)
            self.assertNotRegex(low, r'(src|href)="(?!/|#|mailto:)', t)             # only same-site links and pictures

    def test_hostile_names_are_escaped(self):
        for pid in (self.ids[EVIL], self.ids[EVIL2]):
            for t in ("/player/%d" % pid, "/ranks", "/solo/1", "/"):
                body = self.get(t)[2]
                self.assertNotIn(EVIL, body)
                self.assertNotIn(EVIL2, body)
                self.assertNotIn("<img src=x", body)
        self.assertIn("&lt;script&gt;alert(1)&lt;/script&gt;", self.get("/player/%d" % self.ids[EVIL])[2])
        self.assertIn("&quot;&gt;&lt;img src=x onerror=alert(2)&gt;", self.get("/player/%d" % self.ids[EVIL2])[2])

    def test_content_security_policy_forbids_scripts_and_foreign_content(self):
        _, h, _ = self.get("/")
        csp = h["Content-Security-Policy"]
        self.assertIn("default-src 'none'", csp)
        self.assertNotIn("script-src", csp)                                # nothing re-allows scripts
        self.assertNotIn("unsafe", csp)
        self.assertNotIn("*", csp)
        self.assertIn("frame-ancestors 'none'", csp)
        self.assertEqual(h["X-Content-Type-Options"], "nosniff")
        self.assertEqual(h["Referrer-Policy"], "no-referrer")

    def test_stylesheet_has_no_scriptable_or_external_content(self):
        _, _, css = self.get("/static/style.css")
        self.assertNotRegex(css.lower(), r"expression\(|javascript:|@import|behavior:|-moz-binding")
        for u in re.findall(r"url\(([^)]*)\)", css):
            self.assertTrue(u.startswith("/static/img/"), u)


class Validation(Site):
    def test_bad_input_is_refused_before_it_reaches_the_database(self):
        calls = []
        real = self.e.db.q
        self.e.db.q = lambda *a, **k: calls.append(a) or real(*a, **k)
        bad = {
            "/ranks?page=0": 400, "/ranks?page=-1": 400, "/ranks?page=abc": 400, "/ranks?page=1.5": 400, "/ranks?page=": 400,
            "/ranks?page=00001": 400, "/ranks?page=99999": 400, "/ranks?page=1&page=2": 400, "/ranks?page=1&x=2": 400,
            "/ranks?x=1": 400, "/ranks?page=1;page=2": 400, "/ranks?%70age=1&%70age=2": 400, "/ranks?page=1&": 400, "/ranks?&": 400,
            "/ranks?page": 400, "/solo?page=1": 400, "/?a=b": 400, "/player/1?x=1": 400,
            "/player/0": 404, "/player/abc": 404, "/player/-1": 404, "/player/99999999999": 404, "/player/2147483648": 404,
            "/player/01x": 404, "/player/%31": 404, "/player/1/": 404, "/player/": 404, "/player": 404, "/player/1%00": 404,
            "/solo/0": 404, "/solo/3": 404, "/solo/abc": 404, "/solo/-1": 404, "/solo/1e1": 404, "/solo/00001": 404, "/solo/1/": 404,
            "/course/" + "a" * 63: 404, "/course/" + "A" * 64: 404, "/course/" + "g" * 64: 404, "/course/" + "a" * 65: 404,
            "/course/" + "c" * 64: 404, "/course/../ranks": 404, "/course/%61" + "a" * 63: 404,
            "/search": 400, "/search?name=": 400, "/search?name=%00": 400, "/search?name=a%0Ab": 400, "/search?name=%ff%fe": 400,
            "/search?name=" + "a" * 33: 400, "/search?name=a%5Eb": 400, "/search?name=a&name=b": 400, "/search?q=a": 400,
            "/search?name=%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4%C3%A4": 400,
            "/static/img/../../etc/passwd": 404, "/static/img/..%2f..%2fetc%2fpasswd": 404, "/static/img/logo.png/": 404,
            "/static/img/LOGO.PNG": 404, "/static/img/secret.png": 404, "/static/img/catalog.json": 404, "/static/img/": 404,
            "/static/catalog.json": 404, "/static/style.css.map": 404, "/etc/passwd": 404, "//": 404, "/admin": 404,
            "/ranks/": 404, "/Ranks": 404,
        }
        for target, status in bad.items():
            st, h, body = self.get(target)
            self.assertEqual(st, status, target)
            self.assertNotIn("alpha", body.lower().replace("alpha-numeric", ""), target)
        self.assertEqual(calls, [], "no SQL ran for any of the refused requests")

    def test_characters_outside_the_alphabet_and_long_targets(self):
        for t in ("/ranks?page=1 ", "/ranks\x00", "/ra<nks", "/ranks?a=\"", "/ranks?a='", "/ranks#x", "/ranks\\x", "/ranks\n",
                  "/ränks", "/ranks?page=1\r\nSet-Cookie:x=1", "ranks", ""):
            self.assertEqual(self.get(t)[0], 400, repr(t))
        self.assertEqual(self.get("/" + "a" * 600)[0], 414)
        self.assertEqual(self.get("/ranks?" + "a=1&" * 300)[0], 414)

    def test_errors_never_repeat_what_was_sent(self):
        for t in ("/search?name=XYZZY%00MARKER", "/player/XYZZYMARKER", "/ranks?XYZZYMARKER=1", "/ranks?page=XYZZYMARKER",
                  "/search?name=XYZZYMARKER", "/solo/XYZZYMARKER", "/course/" + "d" * 64):
            self.assertNotIn("XYZZY", self.get(t)[2], t)
            self.assertNotIn("dddd", self.get(t)[2], t)

    def test_random_addresses_never_crash_or_carry_script(self):
        import random
        rnd = random.Random(7)
        parts = ["/", "ranks", "solo", "player", "course", "search", "page", "name", "=", "&", "?", "1", "0", "99999999999", "%", "%25",
                 "%00", "%ff", "%3C", "+", "a" * 64, "-", ".", "_", "~", "static", "img", "logo.png", "bravo", "%E2%82%AC", "2147483647"]
        seen = set()
        for _ in range(4000):
            t = "/" + "".join(rnd.choice(parts) for _ in range(rnd.randint(1, 7)))
            st, h, body = self.get(t)
            seen.add(st)
            self.assertIn(st, (200, 303, 304, 400, 404, 414), t)
            self.assertNotIn("<script", body.lower(), t)
        self.assertTrue({200, 400, 404} <= seen)

    def test_only_get_and_head(self):
        for m in ("POST", "PUT", "DELETE", "PATCH", "OPTIONS"):
            st, h, _ = self.get("/", method=m)
            self.assertEqual((st, h["Allow"]), (405, "GET, HEAD"), m)

    def test_ids_in_pages_are_numbers_only(self):
        for t in self.all_pages():
            for href in re.findall(r'href="(/player/[^"]*)"', self.get(t)[2]):
                self.assertRegex(href, r"^/player/[1-9][0-9]{0,9}$")

    def test_rate_limit(self):
        self.e.cfg.web_requests_per_minute = 5
        self.web = self.make_web()
        codes = [self.get("/ranks", ip="3.3.3.3")[0] for _ in range(8)]
        self.assertEqual(codes, [200] * 5 + [429] * 3)
        self.assertEqual(self.get("/ranks", ip="4.4.4.4")[0], 200)         # per address
        self.assertEqual(self.get("/static/style.css", ip="3.3.3.3")[0], 200)   # the stylesheet is not counted
        self.now += 61
        self.assertEqual(self.get("/ranks", ip="3.3.3.3")[0], 200)

    def test_a_failing_query_gives_a_plain_500(self):
        self.web.ranked_total = lambda: 1 / 0
        st, _, body = self.get("/ranks")
        self.assertEqual(st, 500)
        self.assertNotIn("ZeroDivision", body)


class Static(Site):
    def test_pictures_come_only_from_the_catalogue_and_the_fixed_list(self):
        st, h, body = self.get("/static/img/logo.png")
        self.assertEqual((st, h["Content-Type"]), (200, "image/png"))
        self.assertEqual(self.get("/static/img/bootcamp.jpg")[1]["Content-Type"], "image/jpeg")
        with open(os.path.join(self.tmp, "img", "stray.png"), "wb") as f:
            f.write(PNG)
        self.assertEqual(self.get("/static/img/stray.png")[0], 404)         # in the folder but not on the list
        self.assertEqual(self.get("/static/img/silver.png")[0], 404)        # on the list, not installed

    def test_etag_gives_304(self):
        _, h, _ = self.get("/static/style.css")
        st, _, body = self.get("/static/style.css", inm=h["ETag"])
        self.assertEqual((st, body), (304, ""))

    def test_head_has_no_body_but_same_status(self):
        st, h, body = self.get("/ranks", method="HEAD")
        self.assertEqual(st, 200)

    def test_site_works_without_any_artwork(self):
        shutil.rmtree(self.tmp)
        self.e.cfg.web_dir = ""
        self.web = self.make_web()
        for t in self.all_pages():
            self.assertEqual(self.get(t)[0], 200, t)
        self.assertNotIn("<img", self.get("/")[2])
        self.assertIn("Challenge #1", self.get("/solo")[2])
        self.assertEqual(self.get("/solo/1")[0], 200)

    def test_oversized_picture_is_ignored(self):
        with open(os.path.join(self.tmp, "img", "gold.png"), "wb") as f:
            f.write(b"x" * ((4 << 20) + 1))
        self.web = self.make_web()
        self.assertEqual(self.get("/static/img/gold.png")[0], 404)


class Assets(unittest.TestCase):
    SOLO = '''%i = 0;
$Challenge::tip[%i] = "Be quick.";
$Challenge::course[%i] = 3;
$Challenge::timeLimit[%i] = 2;
$Challenge::goldMedal[%i] = 10000;
$Challenge::silverMedal[%i] = 6000;
$Challenge::bronzeMedal[%i] = 2000;
%i++;
$Challenge::tip[%i] = "Again.";
$Challenge::course[%i] = 4;
$Challenge::goldMedal[%i] = 9;
$Challenge::silverMedal[%i] = 5;
$Challenge::bronzeMedal[%i] = 1;
'''

    def test_parse_solo(self):
        ch = webassets.parse_solo(self.SOLO)
        self.assertEqual(len(ch), 2)
        self.assertEqual(ch[0], {"course": 3, "bronze": 2000, "silver": 6000, "gold": 10000, "minutes": 2, "rounds": 0, "bots": 0, "tip": "Be quick."})
        self.assertEqual((ch[1]["course"], ch[1]["gold"]), (4, 9))

    def test_the_real_solo_script_gives_35_challenges(self):
        path = os.path.join(os.path.dirname(__file__), "..", "..", "crates", "orbz", "scripts", "base", "fps", "client", "scripts", "solo.cs")
        if not os.path.exists(path):
            self.skipTest("the port's script folder is not next to the server")
        with open(path, "rb") as f:
            ch = webassets.parse_solo(f.read().decode("latin-1"))
        self.assertEqual(len(ch), 35)
        self.assertTrue(all(c["gold"] > c["silver"] > c["bronze"] > 0 for c in ch))

    def test_build_copies_only_the_listed_files_and_writes_a_catalogue(self):
        game = tempfile.mkdtemp(prefix="orbz-game-")
        out = tempfile.mkdtemp(prefix="orbz-out-")
        try:
            def put(rel, data=PNG):
                p = os.path.join(game, rel)
                os.makedirs(os.path.dirname(p), exist_ok=True)
                with open(p, "wb") as f:
                    f.write(data)
            put("fps/client/ui/orbz/logo.png")
            put("fps/client/ui/orbz/icons/goldMedalBig.png")
            try:
                import io
                from PIL import Image
                buf = io.BytesIO()
                Image.new("RGB", (640, 480), (10, 20, 200)).save(buf, "JPEG")
                jpeg = buf.getvalue()
            except ImportError:
                jpeg = b"notreallyajpeg"                                     # copied as it is when Pillow is missing
            put("fps/client/ui/orbz/courses/Moon.jpg", jpeg)
            put("fps/client/ui/orbz/private.txt", b"secret")
            put("fps/client/scripts/solo.cs", self.SOLO.encode())
            put("fps/data/missions/m.mis", b'new ScriptObject(MissionInfo) {\n name = "Moon Base";\n sortIndex = "3";\n image = "fps/client/ui/orbz/courses/Moon.jpg";\n};\n')
            files, challenges, courses, notes = webassets.build([game], out)
            self.assertEqual((challenges, courses), (2, 1))
            self.assertEqual(sorted(os.listdir(os.path.join(out, "img"))), sorted(["logo.png", "gold.png", "moon.jpg"]))
            cat = webassets.load_catalog(out)
            self.assertEqual(cat["courses"]["3"], {"name": "Moon Base", "image": "moon.jpg"})
            self.assertTrue(any("missing" in n for n in notes))                  # the other fixed pictures were not there
        finally:
            shutil.rmtree(game, ignore_errors=True)
            shutil.rmtree(out, ignore_errors=True)

    def test_a_damaged_or_hostile_catalogue_is_cleaned(self):
        d = tempfile.mkdtemp(prefix="orbz-cat-")
        try:
            self.assertEqual(webassets.load_catalog(d), {"challenges": [], "courses": {}})        # none
            for text in ("not json", "[1,2]", "null"):
                with open(os.path.join(d, "catalog.json"), "w") as f:
                    f.write(text)
                self.assertEqual(webassets.load_catalog(d), {"challenges": [], "courses": {}}, text)
            with open(os.path.join(d, "catalog.json"), "w") as f:
                json.dump({"challenges": [{"course": "x", "gold": True, "tip": 5}, 7],
                           "courses": {"1": {"name": "N" * 200, "image": "../../etc/passwd"}, "zz": {"name": "bad"}, "2": {"name": "ok\\'s", "image": "a.png"}}}, f)
            cat = webassets.load_catalog(d)
            self.assertEqual(cat["challenges"], [{"course": 0, "bronze": 0, "silver": 0, "gold": 0, "minutes": 0, "rounds": 0, "bots": 0, "tip": ""}])
            self.assertEqual(len(cat["courses"]["1"]["name"]), 48)
            self.assertEqual(cat["courses"]["1"]["image"], "")
            self.assertNotIn("zz", cat["courses"])
            self.assertEqual(cat["courses"]["2"]["image"], "a.png")
            self.assertEqual(cat["courses"]["2"]["name"], "ok's")                 # an older catalogue kept the script's quoting
            self.assertEqual(webassets.asset_names(cat) - set(webassets.FIXED), {"a.png"})
        finally:
            shutil.rmtree(d, ignore_errors=True)


class ConfigChecks(unittest.TestCase):
    def test_settings_are_validated(self):
        Config(public_url="https://orbz.example.com:8443", web_download_url="https://example.com/dl/orbz.zip").validate()
        for kw in ({"public_url": "http://x.example"}, {"public_url": "https://x.example/<script>"}, {"public_url": 'https://x"onload=1'},
                   {"public_url": "javascript:alert(1)"}, {"web_download_url": "https://a b"}, {"web_page_size": 5}, {"web_page_size": 1000},
                   {"web_cache_seconds": -1}, {"web_requests_per_minute": -1}, {"web_site_name": ""}, {"web_site_name": "x" * 41},
                   {"web_site_name": "a\nb"}):
            with self.assertRaises(ValueError, msg=str(kw)):
                Config(**kw).validate()

    def test_web_can_be_switched_off(self):
        from orbz_server.app import App
        from orbz_server.db import Database
        from orbz_server.master import open_udp_socket
        from helpers import MailStub
        app = App(Config(web_enabled=False), mailer=MailStub(), udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"))
        self.assertIsNone(app.web)


if __name__ == "__main__":
    unittest.main()
