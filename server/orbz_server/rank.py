"""Ranking service: a port of the PHP `OrbzServer` verbs, with identity taken from the login session.

Payloads are the text after "Response: ": fields separated by '^', success starts with "1", failure with "0^<code>".
Code 8 (new) means "login required".
"""
import hashlib
import math
import re
import secrets

from . import auth

LOGIN_REQUIRED = "0^8"
UNKNOWN = "0^-1"

# Verbs usable without a session. Everything else needs the bearer token from `validate`/`create`.
_HASH = re.compile(r"^[0-9a-f]{64}\Z")
# a finished Courses round cannot take less than a second nor more than a day
MIN_COURSE_MS = 1000
MAX_COURSE_MS = 24 * 3600 * 1000
PUBLIC_VERBS = frozenset(["create", "validate", "getpass", "ver"])

_CTRL = re.compile(r"[\x00-\x1f\x7f^]+")
_CTRL_NL = re.compile(r"[\x00-\x09\x0b\x0c\x0e-\x1f\x7f^]+")
_INT = re.compile(r"^-?[0-9]{1,15}\Z")
_PLATFORM = re.compile(r"^[A-Za-z0-9_]{1,16}\Z")
_PLATFORM0 = re.compile(r"^[A-Za-z0-9_]{0,16}\Z")
_EMAIL = re.compile(r"^[^\s@^]{1,64}@[A-Za-z0-9.-]{1,255}\.[A-Za-z]{2,}\Z")


def clean(s):
    return _CTRL.sub(" ", str(s)).strip()


def is_int(s):
    return isinstance(s, str) and _INT.match(s) is not None


def vercmp(a, b):
    def parts(v):
        return [int(p) if p.isdigit() else p for p in re.split(r"[^0-9A-Za-z]+", v) if p]
    pa, pb = parts(a), parts(b)
    for x, y in zip(pa, pb):
        if x == y:
            continue
        if isinstance(x, int) and isinstance(y, int):
            return -1 if x < y else 1
        return -1 if str(x) < str(y) else 1
    return (len(pa) > len(pb)) - (len(pa) < len(pb))


def score_ceiling(hits, cfg, factor=1.0):
    """The most a player can have scored with `hits` target hits (see Config.score_max_target_points). Real play stays far
    below it: it assumes every hit is worth the most, in one unbroken streak, with the farthest shot the map allows."""
    hits = max(0, int(hits))
    per = cfg.score_max_target_points + 150 + (max(0, cfg.score_max_shot_distance - 100) // 50) * 25
    return int(factor * (hits * per + 25 * hits * (hits - 1) // 2))


class Ctx:
    """Who is asking."""
    __slots__ = ("ip", "session", "now")

    def __init__(self, ip, session=None, now=0):
        self.ip, self.session, self.now = ip, session, now


class NullMailer:
    def send(self, to, subject, body):
        return False


class RankService:
    def __init__(self, db, cfg, sessions, throttle, mailer=None):
        self.db, self.cfg, self.sessions, self.th = db, cfg, sessions, throttle
        self.mailer = mailer or NullMailer()
        self.last_verb = ""

    # ------------------------------------------------------------------ dispatch
    def handle(self, query, ctx):
        f = query.split("^")
        verb = f.pop(0).strip().lower()
        self.last_verb = verb
        fn = getattr(self, "v_" + verb, None) if re.match(r"^[a-z]+$", verb) else None
        if fn is None:
            return UNKNOWN
        if verb not in PUBLIC_VERBS and ctx.session is None:
            return LOGIN_REQUIRED
        if verb == "ver" and not self.cfg.public_version_check and ctx.session is None:
            return LOGIN_REQUIRED
        return fn(f, ctx)

    # ------------------------------------------------------------------ helpers
    @staticmethod
    def field(f, i):
        return f[i] if i < len(f) else ""

    @staticmethod
    def fail(code):
        return "0^%s" % code

    def player(self, pid):
        try:
            return self.db.one("SELECT * FROM players WHERE id = ?", (int(pid),))
        except (ValueError, TypeError):
            return None

    @staticmethod
    def valid_password(pw):
        n = len(pw.encode("utf-8"))
        return 5 <= n <= 64 and not _CTRL.search(pw)

    @staticmethod
    def valid_email(e):
        return len(e) <= 100 and _EMAIL.match(e) is not None

    def since(self, now):
        return now - 86400 * self.cfg.stats_days

    def _own(self, pid, ctx):
        """The player row for `pid`, but only if `pid` is the logged-in player."""
        if not is_int(pid) or ctx.session is None or int(pid) != ctx.session.player_id:
            return None
        p = self.player(pid)
        return None if (p is None or p["disabled"]) else p

    # ------------------------------------------------------------------ ranking
    ACTIVE = ("p.disabled = 0 AND EXISTS (SELECT 1 FROM match_players mp "
              "WHERE mp.player_id = p.id AND mp.ts >= :since)")

    def rank_of(self, pid, now):
        me = self.db.one("SELECT p.id, p.rating FROM players p WHERE p.id = :id AND " + self.ACTIVE,
                         {"id": int(pid), "since": self.since(now)})
        if me is None:
            return 0
        n = self.db.scalar("SELECT COUNT(*) FROM players p WHERE " + self.ACTIVE +
                           " AND (p.rating > :r OR (p.rating = :r AND p.id < :id))",
                           {"since": self.since(now), "r": me["rating"], "id": me["id"]}, 0)
        return 1 + n

    def stats_of(self, pid, now):
        r = self.db.one("SELECT COUNT(*) AS m, COALESCE(SUM(win),0) AS w, COALESCE(SUM(targets),0) AS t "
                        "FROM match_players WHERE player_id = ? AND ts >= ?", (int(pid), self.since(now)))
        return r["m"], r["w"], r["t"]

    # ------------------------------------------------------------------ accounts
    def v_create(self, f, ctx):
        name = self.field(f, 0).strip()
        pw, email = self.field(f, 1), self.field(f, 2).strip()
        publisher = clean(self.field(f, 3))
        if not (5 <= len(name.encode("utf-8")) <= 32) or _CTRL.search(name):
            return self.fail(2)
        if not self.valid_password(pw):
            return self.fail(3)
        if not self.valid_email(email):
            return self.fail(4)
        if self.th.limited("create", ctx.ip, self.cfg.creates_per_ip_per_hour, 3600, ctx.now):
            return self.fail(9)
        if self.db.scalar("SELECT 1 FROM players WHERE name = ?", (name,)):
            return self.fail(1)
        ph = auth.hash_password(pw)
        try:
            cur = self.db.x("INSERT INTO players (name, pass_hash, email, publisher, created, last_login, last_ip, rating) "
                            "VALUES (?,?,?,?,?,?,?,?)", (name, ph, email, publisher[:40], ctx.now, ctx.now, ctx.ip,
                                                         float(self.cfg.elo_start)))
        except Exception:                      # lost a race for the same name
            return self.fail(1)
        self.th.hit("create", ctx.ip, ctx.now)
        pid = cur.lastrowid
        return "1^%d^0^%s" % (pid, self.sessions.create(pid, ctx.ip, ctx.now))

    def v_validate(self, f, ctx):
        name, pw = self.field(f, 0).strip(), self.field(f, 1)
        mx, win = self.cfg.login_fails_max, self.cfg.login_fails_window
        ipkey = "i" + ctx.ip
        if self.th.limited("loginfail", ipkey, mx * 3, win, ctx.now):
            return self.fail(9)
        p = self.db.one("SELECT * FROM players WHERE name = ?", (name,))
        if p is None:
            self.th.hit("loginfail", ipkey, ctx.now)       # name guessing counts against the address
            return self.fail(1)
        pkey = "p%d" % p["id"]
        if self.th.limited("loginfail", pkey, mx, win, ctx.now):
            return self.fail(9)
        good = auth.verify_password(pw, p["pass_hash"])
        if not good and p["pending_hash"] and auth.verify_password(pw, p["pending_hash"]):
            # first login with the e-mailed password: it becomes the real one
            self.db.x("UPDATE players SET pass_hash = pending_hash, pending_hash = '' WHERE id = ?", (p["id"],))
            good = True
        if not good:
            self.th.hit("loginfail", pkey, ctx.now)
            self.th.hit("loginfail", ipkey, ctx.now)
            return self.fail(2)
        if p["disabled"]:
            return self.fail(3)
        self.db.x("UPDATE players SET last_login = ?, last_ip = ? WHERE id = ?", (ctx.now, ctx.ip, p["id"]))
        token = self.sessions.create(p["id"], ctx.ip, ctx.now)
        return "1^%d^%d^%s" % (p["id"], self.rank_of(p["id"], ctx.now), token)

    def v_logout(self, f, ctx):
        self.sessions.revoke(ctx.session.token_hash)
        return "1"

    def v_whoami(self, f, ctx):
        return "1^%d^%s^%d" % (ctx.session.player_id, clean(ctx.session.name), self.rank_of(ctx.session.player_id, ctx.now))

    def v_getpass(self, f, ctx):
        """Forgot password: mail a new one. The old one keeps working until the new one is used."""
        p = self.db.one("SELECT * FROM players WHERE name = ?", (self.field(f, 0).strip(),))
        if p is None:
            return self.fail(1)
        if p["disabled"]:
            return self.fail(3)
        if self.th.limited("getpass", ctx.ip, 10, 3600, ctx.now):
            return self.fail(9)
        self.th.hit("getpass", ctx.ip, ctx.now)
        if not p["email"] or p["reset_at"] > ctx.now - self.cfg.reset_mail_interval:
            return self.fail(9)
        alphabet = "abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789"
        pw = "".join(secrets.choice(alphabet) for _ in range(12))
        body = ("Hello %s,\r\n\r\nA new Orbz password was requested for your player name.\r\n\r\n"
                "    Player name: %s\r\n    New password: %s\r\n\r\n"
                "Your old password still works until you sign in with the new one.\r\n" % (p["name"], p["name"], pw))
        if not self.mailer.send(p["email"], "Your Orbz password", body):
            return self.fail(5)
        self.db.x("UPDATE players SET pending_hash = ?, reset_at = ? WHERE id = ?", (auth.hash_password(pw), ctx.now, p["id"]))
        return "1"

    def v_chgpass(self, f, ctx):
        p = self._own(self.field(f, 0), ctx)
        if p is None:
            return self.fail(9)
        pw = self.field(f, 1)
        if not self.valid_password(pw):
            return self.fail(2)
        self.db.x("UPDATE players SET pass_hash = ?, pending_hash = '' WHERE id = ?", (auth.hash_password(pw), p["id"]))
        self.sessions.revoke_player(p["id"], except_hash=ctx.session.token_hash)    # other devices must log in again
        return "1"

    def v_chgemail(self, f, ctx):
        p = self._own(self.field(f, 0), ctx)
        if p is None:
            return self.fail(9)
        email = self.field(f, 1).strip()
        if not self.valid_email(email):
            return self.fail(4)
        self.db.x("UPDATE players SET email = ? WHERE id = ?", (email, p["id"]))
        return "1"

    # ------------------------------------------------------------------ matches
    def v_result(self, f, ctx):
        """result^crc^platform^duration^rounds^players^(id^score^targets)*players -- posted by the hosting game server."""
        crc, platform, duration, rounds, count = (self.field(f, i) for i in range(5))
        if not (is_int(crc) and is_int(duration) and is_int(rounds) and is_int(count) and _PLATFORM.match(platform)):
            return self.fail(2)
        count, duration = int(count), int(duration)
        c = self.cfg
        if count < 2 or count > c.max_players_per_match or len(f) < 5 + 3 * count:
            return self.fail(2)
        if duration < c.min_match_seconds or duration > c.max_match_seconds:
            return self.fail(2)
        if not (1 <= int(rounds) <= c.max_rounds_per_match) or duration < c.min_seconds_per_round * int(rounds):
            return self.fail(2)
        acct = "a%d" % ctx.session.player_id
        if self.th.limited("result", acct, c.results_per_account_per_min, 60, ctx.now) or \
                self.th.limited("result", ctx.ip, c.results_per_account_per_min * 3, 60, ctx.now):
            return self.fail(3)
        if not self.map_allowed(crc, platform, ctx):
            return self.fail(1)
        rows, seen = [], set()
        for i in range(count):
            pid, score, targets = self.field(f, 5 + 3 * i), self.field(f, 6 + 3 * i), self.field(f, 7 + 3 * i)
            if not (is_int(pid) and is_int(score) and is_int(targets)):
                return self.fail(2)
            if int(pid) == 0:
                continue
            if int(pid) in seen:
                return self.fail(4)
            seen.add(int(pid))
            p = self.player(pid)
            if p is None or p["disabled"]:
                return self.fail(5)
            rows.append({"id": int(pid), "score": int(score), "targets": max(0, int(targets)), "rating": float(p["rating"])})
        if len(rows) < 2:
            return self.fail(2)
        # what no honest game can produce: a reporter who was not playing, scores beyond what the rounds allow, or a
        # match in which nothing happened at all
        rnd = int(rounds)
        if c.result_reporter_must_play and ctx.session.player_id not in seen:
            return self.fail(6)
        if any(r["score"] < 0 or r["targets"] > c.max_targets_per_round * rnd or r["score"] > score_ceiling(r["targets"], c)
               for r in rows):
            return self.fail(7)
        if all(r["score"] == 0 and r["targets"] == 0 for r in rows):
            return self.fail(7)
        group = ",".join(str(i) for i in sorted(seen))
        self.th.hit("result", acct, ctx.now)
        self.th.hit("result", ctx.ip, ctx.now)
        # a retried post of the same result must not count twice
        sig = hashlib.sha1((crc + "|" + ",".join(sorted("%d:%d:%d" % (r["id"], r["score"], r["targets"]) for r in rows)))
                           .encode()).hexdigest()
        if self.db.scalar("SELECT 1 FROM matches WHERE sig = ? AND ts >= ?", (sig, ctx.now - 120)):
            return "1"
        if self.th.limited("group", group, c.rated_matches_per_group_per_hour, 3600, ctx.now):
            return self.fail(3)
        self.th.hit("group", group, ctx.now)
        n, k = len(rows), float(c.elo_k)
        hi = max(r["score"] for r in rows)
        lo = min(r["score"] for r in rows)
        with self.db.transaction():
            cur = self.db.x("INSERT INTO matches (ts, crc, platform, duration, rounds, players, sig, ip, reporter) "
                            "VALUES (?,?,?,?,?,?,?,?,?)", (ctx.now, crc, platform, duration, int(rounds), count, sig, ctx.ip,
                                                           ctx.session.player_id))
            mid = cur.lastrowid
            for i, r in enumerate(rows):
                delta = 0.0
                for j, o in enumerate(rows):
                    if i == j:
                        continue
                    actual = 1.0 if r["score"] > o["score"] else (0.0 if r["score"] < o["score"] else 0.5)
                    expect = 1.0 / (1.0 + math.pow(10.0, (o["rating"] - r["rating"]) / 400.0))
                    delta += actual - expect
                delta *= k / (n - 1)
                win = 1 if (hi > lo and r["score"] == hi) else 0
                self.db.x("INSERT INTO match_players (match_id, player_id, ts, score, targets, win, rating_delta) "
                          "VALUES (?,?,?,?,?,?,?)", (mid, r["id"], ctx.now, r["score"], r["targets"], win, delta))
                self.db.x("UPDATE players SET rating = MAX(0, rating + ?) WHERE id = ?", (delta, r["id"]))
        return "1"

    # ------------------------------------------------------------------ rank queries
    def v_rank(self, f, ctx):
        out, n = ["1"], 0
        for pid in f:
            if not is_int(pid) or int(pid) <= 0:
                continue
            n += 1
            if n > 64:
                break
            out += [str(int(pid)), str(self.rank_of(pid, ctx.now))]
        return "^".join(out)

    def v_range(self, f, ctx):
        top, bottom = self.field(f, 0), self.field(f, 1)
        if not (is_int(top) and is_int(bottom)):
            return self.fail(2)
        top = max(1, int(top))
        limit = max(0, min(100, int(bottom) - top + 1))
        rows = self.db.q("SELECT p.id, p.name, p.rating FROM players p WHERE " + self.ACTIVE +
                         " ORDER BY p.rating DESC, p.id ASC LIMIT :n OFFSET :o",
                         {"since": self.since(ctx.now), "n": limit, "o": top - 1})
        out = ["1", str(len(rows))]
        for i, r in enumerate(rows):
            m, w, t = self.stats_of(r["id"], ctx.now)
            out += [str(r["id"]), str(top + i), clean(r["name"]), str(m), str(w), str(t), str(int(round(r["rating"])))]
        return "^".join(out)

    def v_lookup(self, f, ctx):
        p = self.player(self.field(f, 0)) if is_int(self.field(f, 0)) else None
        if p is None or p["disabled"]:
            return self.fail(1)
        m, w, t = self.stats_of(p["id"], ctx.now)
        rank = self.rank_of(p["id"], ctx.now)
        return "^".join(["1", str(rank) if rank > 0 else "-", str(p["id"]), clean(p["name"]), str(m), str(w), str(t)])

    # ------------------------------------------------------------------ maps
    def map_allowed(self, crc, platform, ctx):
        row = self.db.one("SELECT approved FROM maps WHERE crc = ?", (crc,))
        if row is None:
            acct = "a%d" % ctx.session.player_id if ctx.session else ctx.ip
            if self.th.limited("newmap", acct, self.cfg.new_maps_per_account_per_hour, 3600, ctx.now):
                return False
            self.th.hit("newmap", acct, ctx.now)
            learn = self.cfg.maps_mode != "strict"
            self.db.x("INSERT OR IGNORE INTO maps (crc, platform, approved, first_seen, seen) VALUES (?,?,?,?,1)",
                      (crc, platform[:16], 1 if learn else 0, ctx.now))
            return learn
        self.db.x("UPDATE maps SET seen = seen + 1 WHERE crc = ?", (crc,))
        return bool(row["approved"])

    def v_getmap(self, f, ctx):
        crc, platform = self.field(f, 0), self.field(f, 1)
        if not is_int(crc) or not _PLATFORM0.match(platform) or not self.map_allowed(crc, platform, ctx):
            return "-1"
        return "1^" + clean(self.db.scalar("SELECT name FROM maps WHERE crc = ?", (crc,), ""))

    # ------------------------------------------------------------------ solo high scores
    def _meta_get(self, k, default=""):
        return self.db.scalar("SELECT v FROM meta WHERE k = ?", (k,), default)

    def _meta_set(self, k, v):
        self.db.x("INSERT OR REPLACE INTO meta (k, v) VALUES (?,?)", (k, str(v)))

    def v_score(self, f, ctx):
        """score^crc^platform^player^challenge^score^cap^refresh   (player 0 = only fetch)"""
        crc, platform, player, challenge, score, cap = (self.field(f, i) for i in range(6))
        max_c = self.cfg.max_challenge
        if is_int(player) and int(player) > 0:
            p = self._own(player, ctx)
            if p is None:
                return self.fail(9)
            if not (is_int(challenge) and 0 <= int(challenge) <= max_c and is_int(score) and 0 < int(score) <= self.cfg.max_solo_score
                    and is_int(crc) and _PLATFORM.match(platform)):
                return self.fail(2)
            if not self.map_allowed(crc, platform, ctx):
                return self.fail(1)
            old = self.db.scalar("SELECT score FROM solo_scores WHERE player_id = ? AND challenge = ?", (p["id"], int(challenge)))
            if old is None or int(score) > old:
                self.db.x("INSERT OR REPLACE INTO solo_scores (player_id, challenge, score, ts) VALUES (?,?,?,?)",
                          (p["id"], int(challenge), int(score), ctx.now))
                self._meta_set("scores_ts", ctx.now)
        ts = self._meta_get("scores_ts", "0")
        if int(ts) == 0:
            ts = ctx.now                       # never -1 / empty: the client reads those as "no data"
            self._meta_set("scores_ts", ts)
        out = ["1", str(ts)]
        cap = min(int(cap), max_c) if is_int(cap) else -1
        for c in range(0, cap + 1):
            for r in self.db.q("SELECT s.score, p.name FROM solo_scores s JOIN players p ON p.id = s.player_id "
                               "WHERE s.challenge = ? AND p.disabled = 0 ORDER BY s.score DESC, s.ts ASC LIMIT 10", (c,)):
                out += [str(c), str(r["score"]), clean(r["name"])]
        return "^".join(out)

    # ------------------------------------------------------------------ course high scores
    def course_ceiling(self, row, ms):
        """The highest score a finished round of this course can have (see score_ceiling). Bonus targets: one shows up every
        30 s, so at most ms/30000 + 1 hits on them; without a time, 20."""
        c = self.cfg
        n = row["targets"] if (row is not None and row["targets"] is not None) else c.course_assumed_targets
        bonus = (int(ms) // 30000 + 1) if (ms != "" and is_int(ms)) else 20
        return score_ceiling(n + bonus, c, c.course_score_multiplier)

    def v_cscore(self, f, ctx):
        """cscore^hash^name^player^score^ms   (player 0 = only fetch; score and ms may be empty)
        -> 1^verified^yourBest^count^score^name^score^name...^yourBestMs^count^ms^name^ms^name...   (top 10 of each), or 0^code.
        `hash` is the course digest (coursehash.py). In strict mode only imported courses are verified: asking about an
        unknown digest answers verified 0 with no scores, and posting a score for one fails with 0^3.
        `ms` is the time a finished round took (milliseconds); only the fastest per player and course is kept. Older clients
        send no `ms` and ignore the times at the end of the answer."""
        h, name, player, score, ms = (self.field(f, i) for i in range(5))
        if not _HASH.match(h):
            return self.fail(2)
        row = self.db.one("SELECT approved, targets FROM courses WHERE hash = ?", (h,))
        pid = None
        if is_int(player) and int(player) > 0:
            p = self._own(player, ctx)
            if p is None:
                return self.fail(9)
            pid = p["id"]
            if score != "":
                if not (is_int(score) and 0 < int(score)):     # the ceiling below is the upper bound
                    return self.fail(2)
                if ms != "" and not (is_int(ms) and MIN_COURSE_MS <= int(ms) <= MAX_COURSE_MS):
                    return self.fail(2)
                if int(score) > self.course_ceiling(row, ms):
                    return self.fail(7)
                if row is None and self.cfg.courses_mode == "learn":
                    acct = "a%d" % ctx.session.player_id
                    if self.th.limited("newmap", acct, self.cfg.new_maps_per_account_per_hour, 3600, ctx.now):
                        return self.fail(9)
                    self.th.hit("newmap", acct, ctx.now)
                    self.db.x("INSERT OR IGNORE INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,0,1,?)",
                              (h, clean(name)[:48], ctx.now))
                    row = self.db.one("SELECT approved, targets FROM courses WHERE hash = ?", (h,))
                if row is None or not row["approved"]:
                    return self.fail(3)
                old = self.db.scalar("SELECT score FROM course_scores WHERE player_id = ? AND hash = ?", (pid, h))
                if old is None or int(score) > old:
                    self.db.x("INSERT OR REPLACE INTO course_scores (player_id, hash, score, ts) VALUES (?,?,?,?)",
                              (pid, h, int(score), ctx.now))
                if ms != "":
                    oldms = self.db.scalar("SELECT ms FROM course_times WHERE player_id = ? AND hash = ?", (pid, h))
                    if oldms is None or int(ms) < oldms:
                        self.db.x("INSERT OR REPLACE INTO course_times (player_id, hash, ms, ts) VALUES (?,?,?,?)",
                                  (pid, h, int(ms), ctx.now))
        verified = 1 if (row is not None and row["approved"]) else 0
        best = best_ms = ""
        if pid is not None:
            best = self.db.scalar("SELECT score FROM course_scores WHERE player_id = ? AND hash = ?", (pid, h), "")
            best_ms = self.db.scalar("SELECT ms FROM course_times WHERE player_id = ? AND hash = ?", (pid, h), "")
        top = fast = []
        if verified:
            top = self.db.q("SELECT s.score, p.name FROM course_scores s JOIN players p ON p.id = s.player_id "
                            "WHERE s.hash = ? AND p.disabled = 0 ORDER BY s.score DESC, s.ts ASC LIMIT 10", (h,))
            fast = self.db.q("SELECT s.ms, p.name FROM course_times s JOIN players p ON p.id = s.player_id "
                             "WHERE s.hash = ? AND p.disabled = 0 ORDER BY s.ms ASC, s.ts ASC LIMIT 10", (h,))
        out = ["1", str(verified), str(best), str(len(top))]
        for t in top:
            out += [str(t["score"]), clean(t["name"])]
        out += [str(best_ms), str(len(fast))]
        for t in fast:
            out += [str(t["ms"]), clean(t["name"])]
        return "^".join(out)

    # ------------------------------------------------------------------ version / messages
    def _latest_message(self, after):
        return self.db.one("SELECT * FROM messages WHERE active = 1 AND id > ? ORDER BY id DESC LIMIT 1", (int(after),))

    def v_ver(self, f, ctx):
        client = clean(self.field(f, 0))
        last = self.field(f, 2)
        latest = self.cfg.latest_version
        newer = bool(latest) and bool(client) and vercmp(client, latest) < 0
        shown = latest or client or "0"
        m = self._latest_message(int(last) if is_int(last) else 0)
        raw = self.db.one("SELECT body FROM messages WHERE id = ?", (m["id"],)) if m else None
        body = raw["body"].replace("\r\n", "\n").replace("\r", "\n").replace("\n", "\\n") if raw else ""
        return "^".join(["1" if newer else "0", shown, clean(self.cfg.install_url), clean(self.cfg.patch_url),
                         str(m["id"]) if m else "", clean(m["header"]) if m else "", _CTRL_NL.sub(" ", body).strip() if m else ""])

    def v_msgs(self, f, ctx):
        a = self.field(f, 0)
        m = self._latest_message(int(a) if is_int(a) else 0)
        if not m:
            return "1"
        body = m["body"].replace("\r\n", "\n").replace("\r", "\n").replace("\n", "\\n")
        return "1^%d^%s^%s" % (m["id"], clean(m["header"]), _CTRL_NL.sub(" ", body).strip())
