"""Course high scores: any course (official or from a mod pack) has its own board, keyed by the digest of its files."""
import os
import subprocess
import sys
import tempfile
import unittest

from helpers import Env, T0
from orbz_server import coursehash as CH
from orbz_server.db import Database

H1 = "a" * 64
H2 = "b" * 64


class Scores(unittest.TestCase):
    def setUp(self):
        self.e = Env()
        self.pid, self.tok = self.e.make("alphaone")
        self.e.db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,1,?)", (H1, "Moon Base", 14, T0))

    def post(self, h, score, tok=None, pid=None, name="x"):
        return self.e.call("cscore^%s^%s^%s^%s" % (h, name, self.pid if pid is None else pid, score), token=tok or self.tok)

    def test_fetch_of_a_verified_empty_board(self):
        self.assertEqual(self.e.call("cscore^%s^x^%d" % (H1, self.pid), token=self.tok), "1^1^^0^^0")

    def test_post_and_top_ten(self):
        self.assertEqual(self.post(H1, 1200), "1^1^1200^1^1200^alphaone^^0")
        self.assertEqual(self.post(H1, 900), "1^1^1200^1^1200^alphaone^^0")          # lower than the best: ignored
        self.assertEqual(self.post(H1, 1500), "1^1^1500^1^1500^alphaone^^0")
        for i in range(12):
            pid, tok = self.e.make("player%02d" % i, ip="10.0.0.%d" % i)
            self.post(H1, 100 + i, tok, pid)
        r = self.e.call("cscore^%s^x^%d" % (H1, self.pid), token=self.tok).split("^")
        self.assertEqual(r[:4], ["1", "1", "1500", "10"])
        scores = [int(r[4 + 2 * i]) for i in range(10)]
        self.assertEqual(scores, sorted(scores, reverse=True))
        self.assertEqual(scores[0], 1500)

    def test_times_keep_the_fastest_and_have_their_own_board(self):
        def post(score, ms, tok=None, pid=None):
            return self.e.call("cscore^%s^x^%s^%s^%s" % (H1, self.pid if pid is None else pid, score, ms), token=tok or self.tok)
        self.assertEqual(post(500, 95000), "1^1^500^1^500^alphaone^95000^1^95000^alphaone")
        self.assertEqual(post(400, 120000), "1^1^500^1^500^alphaone^95000^1^95000^alphaone")       # slower: ignored
        self.assertEqual(post(300, 80500), "1^1^500^1^500^alphaone^80500^1^80500^alphaone")        # faster, though fewer points
        pid2, tok2 = self.e.make("bravoone", ip="2.2.2.2")
        r = post(900, 70000, tok2, pid2).split("^")
        self.assertEqual(r[:4], ["1", "1", "900", "2"])
        self.assertEqual(r[8:], ["70000", "2", "70000", "bravoone", "80500", "alphaone"])
        # a score without a time still works (an older client, or a round that was not finished)
        self.assertEqual(post(950, "", tok2, pid2).split("^")[2], "950")
        self.assertEqual(self.e.db.scalar("SELECT ms FROM course_times WHERE player_id = ?", (pid2,)), 70000)

    def test_a_time_that_cannot_be_real_is_refused(self):
        for ms in ("0", "999", "-5", "x", str(24 * 3600 * 1000 + 1)):
            self.assertEqual(self.e.call("cscore^%s^x^%d^100^%s" % (H1, self.pid, ms), token=self.tok), "0^2", ms)
        self.assertEqual(self.e.db.scalar("SELECT COUNT(*) FROM course_times"), 0)
        self.assertEqual(self.e.db.scalar("SELECT COUNT(*) FROM course_scores"), 0)

    def test_boards_are_per_course(self):
        self.e.db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES (?,?,?,1,?)", (H2, "Other", 15, T0))
        self.post(H1, 500)
        self.assertEqual(self.post(H2, 700), "1^1^700^1^700^alphaone^^0")
        self.assertEqual(self.e.call("cscore^%s^x^0" % H1, token=self.tok), "1^1^^1^500^alphaone^^0")

    def test_unknown_course_is_unverified_in_strict_mode(self):
        self.assertEqual(self.e.call("cscore^%s^x^0" % H2, token=self.tok), "1^0^^0^^0")
        self.assertEqual(self.post(H2, 700), "0^3")
        self.assertEqual(self.e.db.scalar("SELECT COUNT(*) FROM course_scores"), 0)

    def test_learn_mode_registers_on_first_score(self):
        e = Env(courses_mode="learn")
        pid, tok = e.make("alphaone")
        self.assertEqual(e.call("cscore^%s^My Mod^%d^300" % (H2, pid), token=tok), "1^1^300^1^300^alphaone^^0")
        self.assertEqual(e.db.scalar("SELECT name FROM courses WHERE hash = ?", (H2,)), "My Mod")

    def test_only_your_own_score_and_a_login(self):
        pid2, tok2 = self.e.make("bravoone", ip="2.2.2.2")
        self.assertEqual(self.post(H1, 100, tok=tok2, pid=self.pid), "0^9")             # someone else's id
        self.assertEqual(self.e.call("cscore^%s^x^%d^100" % (H1, self.pid)), "0^8")     # no token
        self.assertEqual(self.e.call("cscore^%s^x^0" % H1), "0^8")

    def test_bad_input(self):
        for bad in ("zz", "A" * 64, "a" * 63, "a" * 65, ""):
            self.assertEqual(self.e.call("cscore^%s^x^0" % bad, token=self.tok), "0^2")
        for s in ("0", "-5", "abc"):
            self.assertEqual(self.post(H1, s), "0^2")

    def test_score_ceiling_follows_the_course(self):
        # the course's own target count (set by `admin courses import`) decides what is possible, not a flat limit
        e, db = self.e, self.e.db
        db.x("UPDATE courses SET targets = 10 WHERE hash = ?", (H1,))
        small = self.course_ceiling(H1, "")
        self.assertEqual(self.post(H1, small), "1^1^%d^1^%d^alphaone^^0" % (small, small))
        self.assertEqual(self.post(H1, small + 1, ), "0^7")
        db.x("UPDATE courses SET targets = 200 WHERE hash = ?", (H1,))           # a 200-target course allows millions
        self.assertEqual(self.post(H1, 1585000)[:2], "1^")
        self.assertGreater(self.course_ceiling(H1, ""), 1585000)
        # a longer round has more bonus-target hits to count, and a time is checked too
        self.assertGreater(self.course_ceiling(H1, "600000"), self.course_ceiling(H1, "30000"))
        db.x("UPDATE courses SET targets = NULL WHERE hash = ?", (H1,))          # not imported: the assumed count applies
        self.assertEqual(self.post(H1, self.course_ceiling(H1, "") + 1), "0^7")

    def course_ceiling(self, h, ms):
        row = self.e.db.one("SELECT approved, targets FROM courses WHERE hash = ?", (h,))
        return self.e.svc.course_ceiling(row, ms)

    def test_ceiling_matches_the_games_own_scoring(self):
        # tools/e2e/maxscore.py: perfect streaks measured with the game's scoring code (Money Ball on every hit, 1580 m
        # shots, 2x start) must equal the closed form the server uses
        from orbz_server.config import Config
        from orbz_server.rank import score_ceiling
        cfg = Config(score_max_target_points=600, score_max_shot_distance=1580)
        for n, measured in ((10, 31750), (50, 208750), (100, 542500), (200, 1585000), (500, 7712500), (1000, 27925000), (2000, 105850000)):
            self.assertEqual(score_ceiling(n, cfg, 2.0), measured)

    def test_disabled_players_are_not_listed(self):
        pid2, tok2 = self.e.make("bravoone", ip="2.2.2.2")
        self.post(H1, 100)
        self.post(H1, 200, tok2, pid2)
        self.e.db.x("UPDATE players SET disabled = 1 WHERE id = ?", (pid2,))
        r = self.e.call("cscore^%s^x^0" % H1, token=self.tok).split("^")
        self.assertEqual(r[3], "1")


# a tiny game folder with a mission, its terrain and an interior
MIS = ('new SimGroup(MissionGroup) {\n new ScriptObject(MissionInfo) {\n  name = "Tiny";\n  sortIndex = "70";\n  image = "x.jpg";\n };\n'
       ' new TerrainBlock(Terrain) { terrainFile = "./tiny.ter"; };\n'
       ' new InteriorInstance() { interiorFile = "~/data/interiors/room.dif"; };\n};\n')


def make_game(root, terrain=b"TER", interior=b"DIF", with_interior=True):
    files = {"fps/data/missions/tiny.mis": MIS.encode(), "fps/data/missions/tiny.ter": terrain}
    if with_interior:
        files["fps/data/interiors/room.dif"] = interior
    for n, b in files.items():
        p = os.path.join(root, n)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(b)


class Hash(unittest.TestCase):
    def test_hash_follows_every_referenced_file(self):
        with tempfile.TemporaryDirectory() as a, tempfile.TemporaryDirectory() as b, tempfile.TemporaryDirectory() as c:
            make_game(a)
            make_game(b, terrain=b"TEX")
            make_game(c, with_interior=False)
            ha = CH.course_hash(CH.Tree([a]), "fps/data/missions/tiny.mis")
            hb = CH.course_hash(CH.Tree([b]), "fps/data/missions/tiny.mis")
            hc = CH.course_hash(CH.Tree([c]), "fps/data/missions/tiny.mis")
            self.assertEqual(len(ha[0]), 64)
            self.assertNotEqual(ha[0], hb[0])                       # a different terrain: a different course
            self.assertNotEqual(ha[0], hc[0])
            self.assertEqual(hc[2], ["fps/data/interiors/room.dif"])
            self.assertEqual(ha[0], CH.course_hash(CH.Tree([a]), "FPS/Data/Missions/Tiny.MIS")[0])

    def test_a_mod_layered_over_the_game_changes_the_hash_only_if_it_overrides_a_file(self):
        with tempfile.TemporaryDirectory() as base, tempfile.TemporaryDirectory() as mod:
            make_game(base)
            with open(os.path.join(mod, "unrelated.txt"), "w") as f:
                f.write("x")
            h0 = CH.course_hash(CH.Tree([base]), "fps/data/missions/tiny.mis")[0]
            self.assertEqual(CH.course_hash(CH.Tree([mod, base]), "fps/data/missions/tiny.mis")[0], h0)
            make_game(mod, interior=b"OTHER")
            self.assertNotEqual(CH.course_hash(CH.Tree([mod, base]), "fps/data/missions/tiny.mis")[0], h0)

    def test_course_info(self):
        with tempfile.TemporaryDirectory() as a:
            make_game(a)
            self.assertEqual(CH.course_info(CH.Tree([a]), "fps/data/missions/tiny.mis"), {"name": "Tiny", "sort": "70", "image": "x.jpg"})

    def test_names_lose_the_scripts_quoting(self):
        with tempfile.TemporaryDirectory() as a:
            make_game(a)
            mp = os.path.join(a, "fps", "data", "missions", "tiny.mis")
            text = open(mp, "rb").read().decode("latin-1").replace('"Tiny"', '"Frickin\\\' Freezin\\\' \\"Q\\""')
            open(mp, "wb").write(text.encode("latin-1"))
            self.assertEqual(CH.course_info(CH.Tree([a]), "fps/data/missions/tiny.mis")["name"], "Frickin' Freezin' \"Q\"")

    def test_names_saved_with_the_old_quoting_are_repaired_when_the_database_opens(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "x.sqlite")
            db = Database(path)
            db.x("INSERT INTO courses (hash, name, sort, approved, first_seen) VALUES ('a', ?, 1, 1, 0)", ("Frickin\\' Freezin\\'",))
            db.close()
            db = Database(path)
            self.assertEqual(db.scalar("SELECT name FROM courses"), "Frickin' Freezin'")
            db.close()


class Admin(unittest.TestCase):
    def run_cli(self, db, *args):
        cfg = os.path.join(os.path.dirname(db), "cfg.json")
        with open(cfg, "w") as f:
            f.write('{"db_path": "%s"}' % db.replace("\\", "/"))
        here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
        return subprocess.run([sys.executable, "-m", "orbz_server", "--config", cfg, "admin", "courses"] + list(args),
                              cwd=here, capture_output=True, text=True)

    def test_import_registers_complete_courses_and_skips_incomplete_ones(self):
        with tempfile.TemporaryDirectory() as d, tempfile.TemporaryDirectory() as game:
            make_game(game)
            broken = os.path.join(game, "fps/data/missions/broken.mis")
            with open(broken, "w") as f:
                f.write(MIS.replace("room.dif", "gone.dif"))
            db = os.path.join(d, "t.sqlite")
            r = self.run_cli(db, "import", game)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertIn("imported 1 courses (1 skipped)", r.stdout)
            self.assertIn("gone.dif", r.stderr)
            r = self.run_cli(db, "list")
            self.assertIn("Tiny", r.stdout)
            self.assertIn("approved", r.stdout)


if __name__ == "__main__":
    unittest.main()


class TargetCount(unittest.TestCase):
    def test_counts_only_the_targets_group(self):
        mis = ('new SimGroup(MissionGroup) {\n new SimGroup(targets) {\n  new StaticShape() { targetPoints = "100"; };\n'
               '  new StaticShape() { targetPoints = "300"; };\n };\n new SimGroup(bonusTargets) {\n'
               '  new StaticShape() { targetPoints = "500"; };\n };\n};\n')
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "fps/data/missions"))
            with open(os.path.join(d, "fps/data/missions/t.mis"), "w") as f:
                f.write(mis)
            self.assertEqual(CH.course_targets(CH.Tree([d]), "fps/data/missions/t.mis"), 2)
            self.assertIsNone(CH.course_targets(CH.Tree([d]), "fps/data/missions/none.mis"))
