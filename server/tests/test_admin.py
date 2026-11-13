import io
import json
import os
import sqlite3
import tempfile
import unittest
from contextlib import redirect_stdout, redirect_stderr

from helpers import T0
from orbz_server import cli
from orbz_server.config import load
from orbz_server.db import Database

PHP_SCHEMA = """
CREATE TABLE players (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL COLLATE NOCASE UNIQUE, pass_hash TEXT NOT NULL,
  pending_hash TEXT NOT NULL DEFAULT "", email TEXT NOT NULL DEFAULT "", publisher TEXT NOT NULL DEFAULT "", created INTEGER NOT NULL,
  last_login INTEGER NOT NULL DEFAULT 0, last_ip TEXT NOT NULL DEFAULT "", disabled INTEGER NOT NULL DEFAULT 0,
  rating REAL NOT NULL DEFAULT 1500, reset_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE matches (id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, crc TEXT NOT NULL, platform TEXT NOT NULL,
  duration INTEGER NOT NULL, rounds INTEGER NOT NULL, players INTEGER NOT NULL, sig TEXT NOT NULL, ip TEXT NOT NULL);
CREATE TABLE match_players (match_id INTEGER NOT NULL, player_id INTEGER NOT NULL, ts INTEGER NOT NULL, score INTEGER NOT NULL,
  targets INTEGER NOT NULL, win INTEGER NOT NULL, rating_delta REAL NOT NULL DEFAULT 0);
CREATE TABLE solo_scores (player_id INTEGER NOT NULL, challenge INTEGER NOT NULL, score INTEGER NOT NULL, ts INTEGER NOT NULL,
  PRIMARY KEY (player_id, challenge));
CREATE TABLE maps (crc TEXT PRIMARY KEY, platform TEXT NOT NULL DEFAULT "", name TEXT NOT NULL DEFAULT "",
  approved INTEGER NOT NULL DEFAULT 0, first_seen INTEGER NOT NULL, seen INTEGER NOT NULL DEFAULT 0);
CREATE TABLE messages (id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, header TEXT NOT NULL, body TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1);
CREATE TABLE meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);
"""


class Backup(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()
        self.cfgfile = os.path.join(self.d, "c.json")
        json.dump({"db_path": "orbz.sqlite"}, open(self.cfgfile, "w"))
        self.db = Database(os.path.join(self.d, "orbz.sqlite"))
        self.db.x("INSERT INTO players (name, pass_hash, created) VALUES ('someone', 'h', 1)")

    def run_cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            rc = cli.main(["--config", self.cfgfile] + list(args))
        return rc, out.getvalue(), err.getvalue()

    def test_backup_is_a_complete_private_copy_made_while_the_database_is_open_and_written_to(self):
        dest = os.path.join(self.d, "copies", "b.sqlite")
        os.makedirs(os.path.dirname(dest))
        self.db.x("INSERT INTO players (name, pass_hash, created) VALUES ('other', 'h', 2)")     # WAL content not yet checkpointed
        rc, out, err = self.run_cli("backup", dest)
        self.assertEqual(rc, 0, err)
        c = sqlite3.connect(dest)
        self.assertEqual([r[0] for r in c.execute("SELECT name FROM players ORDER BY id")], ["someone", "other"])
        c.close()
        self.assertEqual(os.stat(dest).st_mode & 0o777, 0o600)
        self.assertFalse(os.path.exists(dest + ".part"))
        self.assertEqual(self.run_cli("backup", dest)[0], 0)                                     # overwrites the previous backup

    def test_backup_refuses_to_overwrite_the_database_or_a_missing_one(self):
        self.assertEqual(self.run_cli("backup", os.path.join(self.d, "orbz.sqlite"))[0], 1)
        os.remove(os.path.join(self.d, "orbz.sqlite"))
        self.db.close()
        for f in os.listdir(self.d):
            if f.startswith("orbz.sqlite"):
                os.remove(os.path.join(self.d, f))
        self.assertEqual(self.run_cli("backup", os.path.join(self.d, "x"))[0], 1)


class Admin(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()
        self.cfgfile = os.path.join(self.d, "c.json")
        json.dump({"db_path": "orbz.sqlite"}, open(self.cfgfile, "w"))
        self.dbpath = os.path.join(self.d, "orbz.sqlite")

    def run_cli(self, *args, stdin=None):
        out, err = io.StringIO(), io.StringIO()
        if stdin is not None:
            import sys
            old, sys.stdin = sys.stdin, io.StringIO(stdin)
        try:
            with redirect_stdout(out), redirect_stderr(err):
                rc = cli.main(["--config", self.cfgfile] + list(args))
        finally:
            if stdin is not None:
                sys.stdin = old
        return rc, out.getvalue(), err.getvalue()

    def test_config_rules(self):
        self.assertTrue(load(self.cfgfile).db_path.endswith("orbz.sqlite") and os.path.isabs(load(self.cfgfile).db_path))
        bad = os.path.join(self.d, "bad.json")
        json.dump({"nonsense": 1}, open(bad, "w"))
        with self.assertRaises(ValueError):
            load(bad)
        json.dump({"maps_mode": "weird"}, open(bad, "w"))
        with self.assertRaises(ValueError):
            load(bad)

    def test_import_and_admin(self):
        php = os.path.join(self.d, "php.sqlite")
        s = sqlite3.connect(php)
        s.executescript(PHP_SCHEMA)
        s.execute("INSERT INTO players (id,name,pass_hash,email,created,rating) VALUES (7,'oldplayer','$2y$10$abc','o@example.org',?,1612)", (T0,))
        s.execute("INSERT INTO players (id,name,pass_hash,email,created,rating) VALUES (8,'other123','$2y$10$abc','p@example.org',?,1388)", (T0,))
        s.execute("INSERT INTO matches (id,ts,crc,platform,duration,rounds,players,sig,ip) VALUES (1,?,'55','windows',300,3,2,'sig','1.1.1.1')", (T0,))
        s.execute("INSERT INTO match_players VALUES (1,7,?,100,5,1,16),(1,8,?,50,2,0,-16)", (T0, T0))
        s.execute("INSERT INTO solo_scores VALUES (7,0,5000,?)", (T0,))
        s.execute("INSERT INTO maps VALUES ('55','windows','Ring',1,?,3)", (T0,))
        s.commit()
        s.close()
        rc, out, err = self.run_cli("import-php", php)
        self.assertEqual(rc, 0, err)
        self.assertIn("2 players", out)
        db = Database(self.dbpath)
        self.assertEqual(db.scalar("SELECT rating FROM players WHERE id = 7"), 1612)
        self.assertEqual(db.scalar("SELECT COUNT(*) FROM match_players"), 2)
        self.assertEqual(db.scalar("SELECT pass_hash FROM players WHERE id = 7"), "!")     # cannot log in until reset
        db.close()
        self.assertEqual(self.run_cli("import-php", php)[0], 1)                             # refuses to import twice
        self.assertEqual(self.run_cli("import-php", php, "--force")[0], 0)

        rc, out, _ = self.run_cli("admin", "players", "setpass", "oldplayer", "--password-stdin", stdin="brandnew1\n")
        self.assertEqual(rc, 0)
        self.assertIn("oldplayer", self.run_cli("admin", "players", "list", "old")[1])
        self.assertEqual(self.run_cli("admin", "players", "disable", "7")[0], 0)
        self.assertIn("DISABLED", self.run_cli("admin", "players", "list")[1])
        self.assertEqual(self.run_cli("admin", "players", "enable", "7")[0], 0)
        self.assertEqual(self.run_cli("admin", "players", "setpass", "ghost", "--password-stdin", stdin="x\n")[0], 1)
        self.assertEqual(self.run_cli("admin", "players", "setpass", "7", "--password-stdin", stdin="a^bcdef\n")[0], 1)   # '^' refused

        # the new password really works through the service
        from helpers import Env
        env = Env()
        env.db.close()
        env.db = Database(self.dbpath)
        env.svc.db = env.sessions.db = env.th.db = env.db
        self.assertTrue(env.call("validate^oldplayer^brandnew1").startswith("1^7^"))
        env.db.close()

        self.assertEqual(self.run_cli("admin", "maps", "approve", "99", "--name", "New Map")[0], 0)
        self.assertIn("New Map", self.run_cli("admin", "maps", "list")[1])
        self.assertEqual(self.run_cli("admin", "messages", "add", "--header", "Hi", "--body", "there")[0], 0)
        self.assertIn("Hi", self.run_cli("admin", "messages", "list")[1])
        self.assertIn("players", self.run_cli("admin", "stats")[1])
        self.assertEqual(self.run_cli("admin", "players", "delete", "8")[0], 0)
        db = Database(self.dbpath)
        self.assertEqual(db.scalar("SELECT COUNT(*) FROM match_players WHERE player_id = 8"), 0)
        db.close()


if __name__ == "__main__":
    unittest.main()
