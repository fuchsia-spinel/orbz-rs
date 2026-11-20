import unittest

from helpers import Env, T0
from orbz_server import auth
from orbz_server.rank import vercmp


class Accounts(unittest.TestCase):
    def setUp(self):
        self.e = Env()

    def test_create_validation(self):
        c = self.e.call
        self.assertEqual(c("create^abc^secret1^a@b.co^21-6"), "0^2")
        self.assertEqual(c("create^alphaone^abc^a@b.co^21-6"), "0^3")
        self.assertEqual(c("create^alphaone^secret1^nope^21-6"), "0^4")
        self.assertEqual(c("create^alphaone^secret^1^a@b.co^21-6"), "0^4")      # '^' in a field shifts the rest
        self.assertEqual(c("create^alpha\x01one^secret1^a@b.co^21-6"), "0^2")

    def test_create_login_and_duplicates(self):
        pid, tok = self.e.make("alphaone")
        self.assertEqual(pid, 1)
        self.assertEqual(self.e.call("create^ALPHAONE^secret1^a@b.co^21-6"), "0^1")
        self.assertEqual(self.e.call("validate^nobody1^x"), "0^1")
        self.assertEqual(self.e.call("validate^alphaone^wrong"), "0^2")
        r = self.e.call("validate^ALPHAone^secret1").split("^")
        self.assertEqual(r[:3], ["1", "1", "0"])
        self.assertGreater(len(r[3]), 30)

    def test_password_is_not_stored_in_clear(self):
        self.e.make("alphaone", pw="s3cr3t-pw")
        h = self.e.db.scalar("SELECT pass_hash FROM players WHERE id = 1")
        self.assertTrue(h.startswith("scrypt$"))
        self.assertNotIn("s3cr3t-pw", h)

    def test_lockout_and_expiry(self):
        self.e.make("bravoxx", ip="2.2.2.2")
        for _ in range(10):
            self.e.call("validate^bravoxx^bad", ip="9.9.9.9")
        self.assertEqual(self.e.call("validate^bravoxx^secret1", ip="9.9.9.9"), "0^9")
        self.assertTrue(self.e.call("validate^bravoxx^secret1", ip="9.9.9.9", now=T0 + 1000).startswith("1^1^"))

    def test_name_guessing_is_limited_per_address(self):
        for i in range(30):
            self.assertEqual(self.e.call("validate^ghost%02d^x" % i, ip="7.7.7.7"), "0^1")
        self.assertEqual(self.e.call("validate^ghost99^x", ip="7.7.7.7"), "0^9")

    def test_create_rate_limit(self):
        for i in range(5):
            self.e.make("player%02d" % i, ip="3.3.3.3")
        self.assertEqual(self.e.call("create^another1^secret1^a@b.co^21-6", ip="3.3.3.3"), "0^9")

    def test_disabled_account(self):
        pid, tok = self.e.make("alphaone")
        self.e.db.x("UPDATE players SET disabled = 1 WHERE id = ?", (pid,))
        self.assertEqual(self.e.call("validate^alphaone^secret1"), "0^3")
        self.assertEqual(self.e.call("whoami", token=tok), "0^8")            # existing sessions die with the account


class Gating(unittest.TestCase):
    def setUp(self):
        self.e = Env()
        self.id, self.tok = self.e.make("alphaone")

    def test_everything_but_the_public_verbs_needs_a_session(self):
        for q in ("rank^1", "range^1^10", "lookup^1", "score^0^0^0^0^0^1^", "getmap^1^windows", "msgs^0", "whoami",
                  "result^1^windows^300^3^2^1^1^1^2^1^1", "chgpass^1^abcdef", "chgemail^1^a@b.co", "bogus"):
            want = "0^-1" if q == "bogus" else "0^8"
            self.assertEqual(self.e.call(q), want, q)
            self.assertNotEqual(self.e.call(q, token=self.tok), "0^8", q)
        self.assertEqual(self.e.call("logout"), "0^8")

    def test_public_verbs_work_without_a_session(self):
        self.assertTrue(self.e.call("ver^2.1^windows^0^3^21-6^0^1^0^0^0").startswith("0^"))
        self.assertEqual(self.e.call("validate^nobody1^x"), "0^1")
        self.assertEqual(self.e.call("getpass^nobody1"), "0^1")

    def test_version_check_can_be_gated_too(self):
        e = Env(public_version_check=False)
        self.assertEqual(e.call("ver^2.1^windows^0^3^21-6^0^1^0^0^0"), "0^8")

    def test_garbage_tokens(self):
        for t in ("x", "A" * 500, "' OR 1=1 --", "\x00"):
            self.assertEqual(self.e.call("whoami", token=t), "0^8")

    def test_logout_revokes_only_this_session(self):
        tok2 = self.e.call("validate^alphaone^secret1").split("^")[3]
        self.assertEqual(self.e.call("logout", token=self.tok), "1")
        self.assertEqual(self.e.call("whoami", token=self.tok), "0^8")
        self.assertTrue(self.e.call("whoami", token=tok2).startswith("1^1^alphaone"))

    def test_session_expiry(self):
        c = self.e.cfg
        self.assertTrue(self.e.call("whoami", token=self.tok, now=T0 + c.session_ttl - 5).startswith("1^"))
        # sliding window: the use above refreshed it; idle for longer than the ttl kills it
        later = T0 + c.session_ttl - 5 + c.session_ttl + 10
        self.assertEqual(self.e.call("whoami", token=self.tok, now=later), "0^8")

    def test_absolute_session_age(self):
        c = self.e.cfg
        t = T0
        while t < T0 + c.session_max_age - 3600:           # keep it alive by using it
            t += c.session_ttl // 2
            self.assertTrue(self.e.call("whoami", token=self.tok, now=t).startswith("1^"))
        self.assertEqual(self.e.call("whoami", token=self.tok, now=T0 + c.session_max_age + 10), "0^8")

    def test_session_limit_per_player(self):
        toks = [self.e.call("validate^alphaone^secret1", now=T0 + i).split("^")[3] for i in range(8)]
        alive = [t for t in [self.tok] + toks if self.e.call("whoami", token=t, now=T0 + 20).startswith("1^")]
        self.assertEqual(len(alive), self.e.cfg.max_sessions_per_player)
        self.assertIn(toks[-1], alive)
        self.assertNotIn(self.tok, alive)

    def test_tokens_are_stored_hashed(self):
        stored = [r[0] for r in self.e.db.q("SELECT token_hash FROM sessions")]
        self.assertTrue(stored and self.tok not in stored)

    def test_ip_binding_option(self):
        e = Env(bind_session_to_ip=True)
        _, tok = e.make("alphaone", ip="1.1.1.1")
        self.assertTrue(e.call("whoami", token=tok, ip="1.1.1.1").startswith("1^"))
        self.assertEqual(e.call("whoami", token=tok, ip="2.2.2.2"), "0^8")


class Profile(unittest.TestCase):
    def setUp(self):
        self.e = Env()
        self.a, self.ta = self.e.make("alphaone")
        self.b, self.tb = self.e.make("bravoxx", ip="2.2.2.2")

    def test_only_own_account_can_change(self):
        self.assertEqual(self.e.call("chgpass^%d^newpass1" % self.a, token=self.tb), "0^9")
        self.assertEqual(self.e.call("chgemail^%d^x@example.org" % self.a, token=self.tb), "0^9")
        self.assertEqual(self.e.call("chgpass^55^newpass1", token=self.ta), "0^9")

    def test_chgpass(self):
        self.assertEqual(self.e.call("chgpass^%d^abc" % self.a, token=self.ta), "0^2")
        other = self.e.call("validate^alphaone^secret1").split("^")[3]
        self.assertEqual(self.e.call("chgpass^%d^newpass1" % self.a, token=self.ta), "1")
        self.assertEqual(self.e.call("validate^alphaone^secret1"), "0^2")
        self.assertTrue(self.e.call("validate^alphaone^newpass1").startswith("1^1^"))
        self.assertTrue(self.e.call("whoami", token=self.ta).startswith("1^"))     # this session survives
        self.assertEqual(self.e.call("whoami", token=other), "0^8")                # other sessions are revoked

    def test_chgemail(self):
        self.assertEqual(self.e.call("chgemail^%d^zzz" % self.a, token=self.ta), "0^4")
        self.assertEqual(self.e.call("chgemail^%d^new@example.org" % self.a, token=self.ta), "1")
        self.assertEqual(self.e.db.scalar("SELECT email FROM players WHERE id = ?", (self.a,)), "new@example.org")

    def test_forgot_password(self):
        e = self.e
        self.assertEqual(e.call("getpass^nobodyhere"), "0^1")
        self.assertEqual(e.call("getpass^alphaone"), "1")
        to, subj, body = e.mail.sent[0]
        self.assertEqual(to, "alphaone@example.org")
        pw = body.split("New password: ")[1].split()[0]
        self.assertEqual(e.call("getpass^alphaone", now=T0 + 5), "0^9")                   # rate limited
        self.assertTrue(e.call("validate^alphaone^" + pw, now=T0 + 20).startswith("1^1^"))
        self.assertEqual(e.call("validate^alphaone^secret1", now=T0 + 21), "0^2")        # old one gone after the new is used

    def test_forgot_password_mail_failure(self):
        self.e.mail.send = lambda *a: False
        self.assertEqual(self.e.call("getpass^alphaone"), "0^5")


class Matches(unittest.TestCase):
    def setUp(self):
        self.e = Env(latest_version="2.2", install_url="http://x/i", patch_url="http://x/p")
        self.ids, self.toks = {}, {}
        for i, n in enumerate(("alphaone", "bravoxx", "charliexx", "deltaxxx")):
            self.ids[n], self.toks[n] = self.e.make(n, ip="2.2.2.%d" % i)
        self.host = self.toks["alphaone"]

    def post(self, q, tok=None, now=None, joined=True):
        """Post a result as the reporter; by default the master has brought every player in it into the reporter's game."""
        tok = tok or self.host
        if joined and q.startswith("result^"):
            f = q.split("^")
            reporter = {t: i for n, t in self.toks.items() for i in (self.ids[n],)}[tok]
            for k in range(int(f[5])):
                if len(f) > 5 + 3 * k + 1 and f[6 + 3 * k].isdigit():
                    self.e.svc.note_join(reporter, int(f[6 + 3 * k]), self.e.now if now is None else now)
        return self.e.call(q, token=tok, now=now)

    def test_a_result_may_only_name_players_that_joined_the_reporters_game(self):
        q = "result^12345^windows^300^3^2^1^100^10^2^50^5"
        self.assertEqual(self.post(q, joined=False), "0^8")
        # joined somebody else's game, not this one
        self.e.svc.note_join(self.ids["charliexx"], self.ids["bravoxx"], self.e.now)
        self.assertEqual(self.post(q, joined=False), "0^8")
        # joined, but a day and more ago
        self.e.svc.note_join(self.ids["alphaone"], self.ids["bravoxx"], self.e.now - 86401)
        self.assertEqual(self.post(q, joined=False), "0^8")
        # the master brings them in again: accepted (and the reporter itself needs no record)
        self.e.svc.note_join(self.ids["alphaone"], self.ids["bravoxx"], self.e.now - 3600)
        self.assertEqual(self.post(q, joined=False), "1")

    def test_the_join_check_can_be_turned_off(self):
        e = Env(result_players_must_have_joined=False)
        _, t1 = e.make("alphaone", ip="2.2.2.1")
        e.make("bravoxx", ip="2.2.2.2")
        self.assertEqual(e.call("result^12345^windows^300^3^2^1^100^10^2^50^5", token=t1), "1")

    def test_old_join_records_are_dropped(self):
        self.e.svc.note_join(1, 2, self.e.now - 10 * 86400)
        self.e.svc.note_join(1, 3, self.e.now)
        self.assertEqual(self.e.db.scalar("SELECT COUNT(*) FROM joins"), 1)
        self.e.svc.note_join(5, 5, self.e.now)           # nobody joins themselves
        self.e.svc.note_join(0, 5, self.e.now)           # a guest host has no account
        self.assertEqual(self.e.db.scalar("SELECT COUNT(*) FROM joins"), 1)

    def test_result_and_rank(self):
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^100^10^2^50^5"), "1")
        self.assertEqual(self.post("rank^1^2^3"), "1^1^1^2^2^3^0")
        r = [self.e.db.scalar("SELECT rating FROM players WHERE id=%d" % i) for i in (1, 2)]
        self.assertAlmostEqual(r[0], 1516, places=2)
        self.assertAlmostEqual(r[1], 1484, places=2)
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^100^10^2^50^5"), "1")      # duplicate post
        self.assertEqual(self.e.db.scalar("SELECT COUNT(*) FROM matches"), 1)
        self.assertEqual(self.e.db.scalar("SELECT reporter FROM matches"), 1)                  # who posted it is recorded

    def test_result_validation(self):
        p = self.post
        self.assertEqual(p("result^12345^windows^300^3^2^1^100^10^0^50^5"), "0^2")             # one registered player only
        self.assertEqual(p("result^12345^windows^300^3^2^1^100^10^1^50^5"), "0^4")             # duplicate id
        self.assertEqual(p("result^12345^windows^300^3^2^1^100^10^99^50^5"), "0^5")            # unknown player
        self.assertEqual(p("result^12345^windows^3^3^2^1^100^10^2^50^5"), "0^2")               # too short
        self.assertEqual(p("result^12345^windows^300^3^3^1^100^10^2^50"), "0^2")               # truncated

    def test_implausible_results_are_refused(self):
        p, b = self.post, self.toks["bravoxx"]
        # reporter (account 1) is not among the players
        self.assertEqual(p("result^12345^windows^300^3^2^2^100^10^3^50^5"), "0^6")
        self.assertEqual(p("result^12345^windows^300^3^2^2^100^10^3^50^5", tok=b), "1")        # bravoxx is player 2
        # scores / targets beyond what the rounds allow, and a match in which nothing happened
        self.assertEqual(p("result^12345^windows^300^3^2^1^99999999^10^2^50^5"), "0^7")
        self.assertEqual(p("result^12345^windows^300^3^2^1^100^100000^2^50^5"), "0^7")
        self.assertEqual(p("result^12345^windows^300^3^2^1^0^0^2^0^0"), "0^7")
        # round count and time per round
        self.assertEqual(p("result^12345^windows^300^0^2^1^100^10^2^50^5"), "0^2")
        self.assertEqual(p("result^12345^windows^300^101^2^1^100^10^2^50^5"), "0^2")
        self.assertEqual(p("result^12345^windows^30^20^2^1^100^10^2^50^5"), "0^2")
        self.e.cfg.result_reporter_must_play = False
        self.assertEqual(p("result^12345^windows^300^3^2^2^101^10^3^50^5"), "1")

    def test_match_score_is_bounded_by_the_targets_hit(self):
        p = self.post
        # 3 targets: at most 3 * (1000 + 150 + 950) + 25 * 3 = 6375 with the default limits
        self.assertEqual(p("result^12345^windows^300^3^2^1^6375^3^2^0^0"), "1")
        self.assertEqual(p("result^12345^windows^300^3^2^1^6376^3^2^0^0"), "0^7")
        # a long streak is worth a lot more than the old flat limit: 65 targets in one round
        self.assertEqual(p("result^12345^windows^300^1^2^1^90000^65^2^500^20"), "1")
        self.assertEqual(p("result^12345^windows^300^1^2^1^100^0^2^0^0"), "0^7")        # points without any target hit
        self.assertEqual(p("result^12345^windows^300^1^2^1^-5^1^2^3^1"), "0^7")          # negative

    def test_same_group_cannot_farm_rating(self):
        self.e.cfg.rated_matches_per_group_per_hour = 3
        for i in range(3):
            self.assertEqual(self.post("result^12345^windows^300^3^2^1^%d^10^2^50^5" % (100 + i)), "1")
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^500^10^2^50^5"), "0^3")
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^100^10^2^50^5"), "1")      # a retry is not a new match
        # a different group is unaffected
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^100^10^3^50^5"), "1")

    def test_three_way_and_stats(self):
        self.post("result^12345^windows^300^3^2^1^100^10^2^50^5")
        self.assertEqual(self.post("result^12345^windows^400^3^4^1^10^1^2^20^2^3^20^9^0^5^0"), "1")
        p = self.post("lookup^1").split("^")
        self.assertEqual((p[0], p[3], p[4], p[5], p[6]), ("1", "alphaone", "2", "1", "11"))
        r = self.post("range^1^2").split("^")
        self.assertEqual((r[0], r[1], len(r)), ("1", "2", 2 + 14))
        self.assertEqual(self.post("range^2^2").split("^")[1], "1")
        self.assertEqual(self.post("range^50^99"), "1^0")
        self.assertEqual(self.post("lookup^77"), "0^1")

    def test_stats_window(self):
        self.post("result^12345^windows^300^3^2^1^100^10^2^50^5")
        later = self.e.now + 40 * 86400
        tok = self.e.call("validate^alphaone^secret1", now=later).split("^")[3]
        self.assertEqual(self.post("rank^1", tok=tok, now=later), "1^1^0")
        self.assertEqual(self.post("range^1^50", tok=tok, now=later), "1^0")

    def test_result_rate_limit_is_per_account(self):
        for i in range(20):
            self.post("result^12345^windows^300^3^2^1^%d^10^2^50^5" % (100 + i))
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^999^10^2^50^5"), "0^3")
        # another account is not affected by the first one's limit
        self.assertEqual(self.post("result^12345^windows^300^3^2^1^998^10^2^50^5", tok=self.toks["bravoxx"]), "1")

    def test_maps(self):
        e = self.e
        e.cfg.maps_mode = "strict"
        self.assertEqual(self.post("getmap^777^windows"), "-1")
        self.assertEqual(self.post("result^778^windows^300^3^2^1^100^10^2^50^5".replace("778", "778")), "0^1")
        e.db.x('UPDATE maps SET approved = 1, name = "Ring^Road" WHERE crc = "777"')
        self.assertEqual(self.post("getmap^777^windows"), "1^Ring Road")
        e.cfg.maps_mode = "learn"
        self.assertEqual(self.post("getmap^888^windows"), "1^")
        self.assertEqual(self.post("getmap^abc^windows"), "-1")

    def test_solo_scores(self):
        s = lambda q, tok=None: self.post(q, tok)
        self.assertRegex(s("score^777^windows^1^0^5000^0^"), r"^1\^\d+\^0\^5000\^alphaone$")
        self.assertRegex(s("score^777^windows^1^0^4000^0^"), r"\^0\^5000\^alphaone$")
        self.assertRegex(s("score^777^windows^1^0^6000^0^"), r"\^0\^6000\^alphaone$")
        s("score^777^windows^2^1^300^1^", self.toks["bravoxx"])
        p = s("score^0^0^0^0^0^1^").split("^")
        self.assertEqual((len(p), p[2], p[5], p[6]), (8, "0", "1", "300"))
        self.assertRegex(s("score^0^0^0^0^0^-1^"), r"^1\^\d+$")
        # you can only post your own score
        self.assertEqual(s("score^777^windows^1^0^9000^0^", self.toks["bravoxx"]), "0^9")
        self.assertEqual(s("score^777^windows^1^0^-5^0^"), "0^2")
        self.assertEqual(s("score^777^windows^1^0^99999999^0^"), "0^2")

    def test_version_and_messages(self):
        c = lambda q: self.e.call(q)
        self.assertEqual(c("ver^2.1^windows^0^3^21-6^0^1^0^0^0"), "1^2.2^http://x/i^http://x/p^^^")
        self.e.db.x("INSERT INTO messages (ts, header, body) VALUES (?,?,?)", (T0, "Hello", "line1\nline2"))
        self.assertEqual(c("ver^2.2^windows^0^3^21-6^0^1^0^0^0"), "0^2.2^http://x/i^http://x/p^1^Hello^line1\\nline2")
        self.assertEqual(c("ver^2.2^windows^1^3^21-6^0^1^0^0^0"), "0^2.2^http://x/i^http://x/p^^^")
        self.assertEqual(self.post("msgs^0"), "1^1^Hello^line1\\nline2")

    def test_vercmp(self):
        self.assertEqual([vercmp("2.1", "2.2"), vercmp("2.10", "2.9"), vercmp("2.1", "2.1"), vercmp("2.1", "2.1.1")], [-1, 1, 0, -1])


class Passwords(unittest.TestCase):
    def test_hash_roundtrip_and_hardening(self):
        h = auth.hash_password("pässword")
        self.assertTrue(auth.verify_password("pässword", h))
        self.assertFalse(auth.verify_password("password", h))
        self.assertNotEqual(h, auth.hash_password("pässword"))                     # salted
        for bad in ("", "!", "bcrypt$x", "scrypt$1$2$3", "scrypt$99999999999$8$1$00$00", "scrypt$16384$8$1$zz$00"):
            self.assertFalse(auth.verify_password("x", bad), bad)


if __name__ == "__main__":
    unittest.main()


class Witnesses(unittest.TestCase):
    """The players of a game say what scores they saw; the server compares them with what the host posted."""

    RESULT = "result^12345^windows^300^3^3^1^100^10^2^50^5^3^20^2"      # alphaone 100, bravoxx 50, charliexx 20

    def setUp(self):
        self.e = Env()
        self.ids, self.toks = {}, {}
        for i, n in enumerate(("alphaone", "bravoxx", "charliexx", "deltaxxx")):
            self.ids[n], self.toks[n] = self.e.make(n, ip="2.2.2.%d" % i)
            if n != "alphaone":
                self.e.svc.note_join(self.ids["alphaone"], self.ids[n], self.e.now)

    ORDER = ("alphaone", "bravoxx", "charliexx", "deltaxxx")

    def result(self, now=None):
        return self.e.call(self.RESULT, ip="2.2.2.0", token=self.toks["alphaone"], now=now)

    def witness(self, who, scores, now=None, crc="12345", ip=None):
        q = "witness^%s^%d^%s" % (crc, len(scores), "^".join("%s^%s" % (k, v) for k, v in scores.items()))
        return self.e.call(q, ip=ip or "2.2.2.%d" % self.ORDER.index(who), token=self.toks[who], now=now)

    TRUE = {"alphaone": 100, "bravoxx": 50, "charliexx": 20}
    FALSE = {"alphaone": 100, "bravoxx": 10, "charliexx": 20}

    def match(self):
        return self.e.db.one("SELECT * FROM matches ORDER BY id DESC LIMIT 1")

    def verdicts(self):
        return sorted((self.e.db.scalar("SELECT name FROM players WHERE id = ?", (r["player"],)), r["ok"])
                      for r in self.e.db.q("SELECT * FROM verdicts"))

    def test_players_who_saw_the_same_scores_confirm_the_match_in_either_order(self):
        self.assertEqual(self.result(), "1")
        self.assertEqual(self.witness("bravoxx", self.TRUE), "1")
        self.assertEqual(self.verdicts(), [("bravoxx", 1)])
        self.assertEqual((self.match()["disputed"], self.match()["void"]), (0, 0))
        # a report that comes before the host's post is kept and judged when the result arrives
        e = Env()
        for i, n in enumerate(("alphaone", "bravoxx", "charliexx")):
            self.ids[n], self.toks[n] = e.make(n, ip="2.2.2.%d" % i)
        for n in ("bravoxx", "charliexx"):
            e.svc.note_join(self.ids["alphaone"], self.ids[n], e.now)
        self.e = e
        self.assertEqual(self.witness("charliexx", self.TRUE), "1")
        self.assertEqual(self.verdicts(), [])
        self.assertEqual(self.result(), "1")
        self.assertEqual(self.verdicts(), [("charliexx", 1)])

    def test_a_report_without_the_course_checksum_goes_by_host_and_time(self):
        self.result()
        self.assertEqual(self.witness("bravoxx", self.FALSE, crc="0"), "1")
        self.assertEqual(self.verdicts(), [("bravoxx", 0)])
        # a report that names another course is about another game
        e = self.e
        e.db.x("DELETE FROM verdicts")
        self.assertEqual(self.witness("charliexx", self.FALSE, crc="999"), "1")
        self.assertEqual(self.verdicts(), [])

    def test_one_player_who_disagrees_marks_the_match_but_does_not_take_it_back(self):
        self.result()
        self.witness("bravoxx", self.FALSE)
        m = self.match()
        self.assertEqual((m["disputed"], m["void"]), (1, 0))
        self.assertEqual(self.verdicts(), [("bravoxx", 0)])
        self.assertGreater(self.e.db.scalar("SELECT rating FROM players WHERE id = 1"), 1500)      # still rated, an administrator decides

    def test_enough_players_who_disagree_take_the_match_back(self):
        self.result()
        before = [self.e.db.scalar("SELECT rating FROM players WHERE id = %d" % i) for i in (1, 2, 3)]
        self.assertNotEqual(before, [1500.0] * 3)
        self.witness("bravoxx", self.FALSE)
        self.assertEqual(self.match()["void"], 0)
        self.witness("charliexx", {"alphaone": 100, "bravoxx": 50, "charliexx": 99})
        m = self.match()
        self.assertEqual((m["disputed"], m["void"]), (1, 1))
        self.assertEqual([round(self.e.db.scalar("SELECT rating FROM players WHERE id = %d" % i)) for i in (1, 2, 3)], [1500] * 3)

    def test_voices_that_are_one_person_do_not_take_a_match_back(self):
        """Two accounts on one address, or one at the host's own address, are not independent witnesses."""
        self.result()
        self.witness("bravoxx", self.FALSE, ip="9.9.9.9")
        self.witness("charliexx", {"alphaone": 100, "bravoxx": 50, "charliexx": 99}, ip="9.9.9.9")
        m = self.match()
        self.assertEqual((m["disputed"], m["void"]), (1, 0), "two accounts, one address: one voice")
        # a second voice from the host's own address does not help either
        e = self.e
        e.db.x("DELETE FROM verdicts")
        self.witness("deltaxxx", self.FALSE)    # (not in the match: no verdict at all)
        e.db.x("INSERT INTO verdicts (match_id, player, ok, ip) VALUES (?,?,0,?)", (m["id"], self.ids["bravoxx"], "9.9.9.9"))
        e.db.x("INSERT INTO verdicts (match_id, player, ok, ip) VALUES (?,?,0,?)", (m["id"], self.ids["charliexx"], "2.2.2.0"))
        e.svc._evaluate(m["id"], e.now)
        self.assertEqual(self.match()["void"], 0, "the host's own address is not a witness against it")
        e.db.x("UPDATE verdicts SET ip = '8.8.8.8' WHERE player = ?", (self.ids["charliexx"],))
        e.svc._evaluate(m["id"], e.now)
        self.assertEqual(self.match()["void"], 1, "two different addresses are two voices")

    def test_a_restored_match_gets_its_ratings_back_and_those_who_were_wrong_lose_weight(self):
        e = self.e
        self.result()
        rated = [e.db.scalar("SELECT rating FROM players WHERE id = %d" % i) for i in (1, 2, 3)]
        self.witness("bravoxx", self.FALSE)
        self.witness("charliexx", {"alphaone": 100, "bravoxx": 50, "charliexx": 99})
        self.assertEqual(self.match()["void"], 1)
        mid = self.match()["id"]
        done = e.svc.restore_match(mid, e.now)
        self.assertEqual(sorted(done), sorted([(self.ids["alphaone"], 100, 10), (self.ids["bravoxx"], 50, 5), (self.ids["charliexx"], 20, 2)]))
        self.assertEqual([e.db.scalar("SELECT rating FROM players WHERE id = %d" % i) for i in (1, 2, 3)], rated)
        m = self.match()
        self.assertEqual((m["void"], m["disputed"], m["snapshot"]), (0, 2, ""))
        self.assertEqual(e.db.scalar("SELECT COUNT(*) FROM match_players WHERE match_id = ?", (mid,)), 3)
        self.assertEqual(e.svc.restore_match(mid, e.now), None, "nothing to restore twice")
        self.assertEqual(sorted(r["player"] for r in e.db.q("SELECT player FROM witness_strikes")), sorted([self.ids["bravoxx"], self.ids["charliexx"]]))
        # an administrator's decision stays: more reports do not take it back again
        e.svc._evaluate(mid, e.now)
        self.assertEqual(self.match()["void"], 0)
        # a witness with enough strikes no longer counts: two more voices are not enough while they are struck
        e.db.x("INSERT INTO witness_strikes (player, match_id, ts) VALUES (?,?,?)", (self.ids["bravoxx"], 99, e.now))
        e.db.x("INSERT INTO witness_strikes (player, match_id, ts) VALUES (?,?,?)", (self.ids["charliexx"], 98, e.now))
        e.db.x("UPDATE matches SET disputed = 1 WHERE id = ?", (mid,))
        e.svc._evaluate(mid, e.now)
        self.assertEqual(self.match()["void"], 0, "two voices, both struck twice")
        e.svc._evaluate(mid, e.now + 40 * 86400)
        self.assertEqual(self.match()["void"], 1, "strikes expire")

    def test_a_match_voided_before_restoring_existed_cannot_be_restored(self):
        e = self.e
        self.result()
        mid = self.match()["id"]
        e.svc.void_match(mid)
        e.db.x("UPDATE matches SET snapshot = '' WHERE id = ?", (mid,))
        self.assertIsNone(e.svc.restore_match(mid, e.now))

    def test_those_who_agree_outweigh_those_who_do_not(self):
        e = self.e
        self.result()
        self.witness("bravoxx", self.TRUE)
        self.witness("charliexx", {"alphaone": 100, "bravoxx": 50, "charliexx": 20})
        self.assertEqual(self.verdicts(), [("bravoxx", 1), ("charliexx", 1)])
        # the third account was never in the match: it cannot speak for it, however it reports
        e.svc.note_join(self.ids["alphaone"], self.ids["deltaxxx"], e.now)
        self.witness("deltaxxx", self.FALSE)
        self.assertEqual(len(self.verdicts()), 2)
        self.assertEqual((self.match()["disputed"], self.match()["void"]), (0, 0))

    def test_a_player_counts_once_and_an_earlier_game_is_not_judged_by_a_later_report(self):
        self.result()
        self.witness("bravoxx", self.FALSE)
        self.witness("bravoxx", self.TRUE)              # a second report for the same match changes nothing
        self.assertEqual(self.verdicts(), [("bravoxx", 0)])
        # a report from before the match began (300 s long) is about another game
        e = Env()
        for i, n in enumerate(("alphaone", "bravoxx")):
            self.ids[n], self.toks[n] = e.make(n, ip="2.2.2.%d" % i)
        e.svc.note_join(self.ids["alphaone"], self.ids["bravoxx"], e.now)
        self.e = e
        self.witness("bravoxx", {"alphaone": 1, "bravoxx": 2}, now=e.now - 400)
        self.assertEqual(e.call("result^12345^windows^300^3^2^1^100^10^2^50^5", token=self.toks["alphaone"], now=e.now), "1")
        self.assertEqual(self.verdicts(), [])

    def test_refusals(self):
        e, t = self.e, self.toks
        # an account nobody brought into a game cannot report on one
        _, tok = e.make("echoxxxx", ip="2.2.2.9")
        self.assertEqual(e.call("witness^12345^1^echoxxxx^5", token=tok), "0^8")
        # nor can one whose record of joining is too old
        e.db.x("UPDATE joins SET ts = ? WHERE player = ?", (e.now - 90000, self.ids["charliexx"]))
        self.assertEqual(e.call("witness^12345^1^charliexx^5", token=t["charliexx"]), "0^8")
        self.assertEqual(e.call("witness^12345^2^bravoxx^50", token=t["bravoxx"]), "0^2")            # too few fields
        self.assertEqual(e.call("witness^abc^1^bravoxx^5", token=t["bravoxx"]), "0^2")
        self.assertEqual(e.call("witness^12345^1^bravoxx^x", token=t["bravoxx"]), "0^2")
        self.assertEqual(e.call("witness^12345^1^bravoxx^5"), "0^8")                                 # not logged in: the usual refusal
        for _ in range(6):
            e.call("witness^12345^1^bravoxx^5", token=t["bravoxx"])
        self.assertEqual(e.call("witness^12345^1^bravoxx^5", token=t["bravoxx"]), "0^3")             # rate limit


class HostLimits(unittest.TestCase):
    """What a host that lies to its own clients can get: a limited amount of rating a day, and a place on the list of hosts to look at."""

    def setUp(self):
        self.e = Env(rating_gain_cap_per_host_per_day=40.0)
        self.ids, self.toks = {}, {}
        for i, n in enumerate(("alphaone", "bravoxx")):
            self.ids[n], self.toks[n] = self.e.make(n, ip="2.2.2.%d" % i)
        self.e.svc.note_join(self.ids["alphaone"], self.ids["bravoxx"], self.e.now)

    def result(self, a=100, b=10, now=None):
        # distinct scores each time (a repeated post of the same result is one match)
        return self.e.call("result^12345^windows^300^3^2^1^%d^10^2^%d^5" % (a, b), ip="2.2.2.0", token=self.toks["alphaone"], now=now)

    def rating(self, n):
        return self.e.db.scalar("SELECT rating FROM players WHERE id = ?", (self.ids[n],))

    def test_a_host_cannot_hand_out_more_than_the_cap_in_a_day(self):
        e = self.e
        self.assertEqual(self.result(100, 10, now=e.now), "1")
        first = self.rating("alphaone")
        self.assertGreater(first, 1510)
        self.assertEqual(self.result(101, 10, now=e.now + 300), "1")
        second = self.rating("alphaone")
        self.assertGreater(second, first, "still inside the cap (about 16 + 15 of 40)")
        self.assertEqual(self.result(102, 10, now=e.now + 600), "1")
        self.assertEqual(self.rating("alphaone"), second, "this one would go over: recorded, rates nothing")
        self.assertEqual(self.rating("bravoxx"), e.db.scalar("SELECT rating FROM players WHERE id = ?", (self.ids["bravoxx"],)))
        m = e.db.one("SELECT * FROM matches ORDER BY id DESC LIMIT 1")
        self.assertEqual(m["unrated"], 1)
        self.assertEqual([r["rating_delta"] for r in e.db.q("SELECT rating_delta FROM match_players WHERE match_id = ?", (m["id"],))], [0.0, 0.0])
        self.assertEqual(e.db.scalar("SELECT COUNT(*) FROM match_players WHERE match_id = ?", (m["id"],)), 2, "the scores are still on record")
        # a day later it is open again (what was given then no longer counts)
        e.db.x("UPDATE match_players SET ts = ts - 90000")
        e.db.x("UPDATE matches SET ts = ts - 90000")
        self.assertEqual(self.result(103, 10, now=e.now + 900), "1")
        self.assertGreater(self.rating("alphaone"), second)

    def test_the_cap_can_be_switched_off(self):
        e = Env(rating_gain_cap_per_host_per_day=0)
        ids = {}
        for i, n in enumerate(("alphaone", "bravoxx")):
            ids[n], tok = e.make(n, ip="2.2.2.%d" % i)
            if n == "alphaone":
                host = tok
        e.svc.note_join(ids["alphaone"], ids["bravoxx"], e.now)
        for k in range(6):
            self.assertEqual(e.call("result^12345^windows^300^3^2^1^%d^10^2^5^5" % (100 + k), ip="2.2.2.0", token=host, now=e.now + k * 100), "1")
        self.assertEqual(e.db.scalar("SELECT SUM(unrated) FROM matches"), 0)

    def test_hosts_that_win_nearly_everything_or_hit_the_cap_or_are_disputed_are_listed(self):
        e = self.e
        self.assertEqual(e.svc.host_flags(e.now), [])
        for k in range(5):
            self.assertEqual(self.result(100 + k, 10, now=e.now + k * 100), "1")
        flags = e.svc.host_flags(e.now + 1000)
        self.assertEqual(len(flags), 1)
        host, name, n, wins, disputed, unrated, why = flags[0]
        self.assertEqual((host, name, n, wins), (self.ids["alphaone"], "alphaone", 5, 5))
        self.assertIn("won 5 of 5", why)
        self.assertIn("rating cap", why)
        # ... and not once the days have passed
        self.assertEqual(e.svc.host_flags(e.now + 30 * 86400), [])

    def test_databases_from_before_these_columns_open_and_keep_their_data(self):
        import os, sqlite3, tempfile
        from orbz_server.db import Database
        d = tempfile.mkdtemp()
        path = os.path.join(d, "old.db")
        c = sqlite3.connect(path)
        c.executescript("""
            CREATE TABLE matches (id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, crc TEXT NOT NULL, platform TEXT NOT NULL,
              duration INTEGER NOT NULL, rounds INTEGER NOT NULL, players INTEGER NOT NULL, sig TEXT NOT NULL, ip TEXT NOT NULL,
              reporter INTEGER NOT NULL DEFAULT 0, void INTEGER NOT NULL DEFAULT 0, disputed INTEGER NOT NULL DEFAULT 0);
            INSERT INTO matches (ts, crc, platform, duration, rounds, players, sig, ip) VALUES (1,'1','w',60,1,2,'s','1.1.1.1');
            CREATE TABLE witness (player INTEGER NOT NULL, host INTEGER NOT NULL, crc TEXT NOT NULL, ts INTEGER NOT NULL, scores TEXT NOT NULL, PRIMARY KEY (player, host, crc));
            CREATE TABLE verdicts (match_id INTEGER NOT NULL, player INTEGER NOT NULL, ok INTEGER NOT NULL, PRIMARY KEY (match_id, player));
        """)
        c.close()
        db = Database(path)
        row = db.one("SELECT * FROM matches")
        self.assertEqual((row["unrated"], row["snapshot"]), (0, ""))
        self.assertEqual(db.scalar("SELECT COUNT(*) FROM verdicts WHERE ip = ''"), 0)
        db.x("INSERT INTO witness (player, host, crc, ts, scores, ip) VALUES (1,2,'3',4,'{}','5')")
        db.close()
