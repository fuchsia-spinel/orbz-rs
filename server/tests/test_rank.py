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

    def post(self, q, tok=None, now=None):
        return self.e.call(q, token=tok or self.host, now=now)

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
