"""SQLite storage. One connection guarded by a lock: the request volume of a game server is tiny and this
keeps every multi-statement operation atomic without having to think about it."""
import os
import sqlite3
import threading

SCHEMA = """
CREATE TABLE IF NOT EXISTS players (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE,
    pass_hash TEXT NOT NULL,
    pending_hash TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL DEFAULT '',
    publisher TEXT NOT NULL DEFAULT '',
    created INTEGER NOT NULL,
    last_login INTEGER NOT NULL DEFAULT 0,
    last_ip TEXT NOT NULL DEFAULT '',
    disabled INTEGER NOT NULL DEFAULT 0,
    rating REAL NOT NULL DEFAULT 1500,
    reset_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    player_id INTEGER NOT NULL,
    created INTEGER NOT NULL,
    last_seen INTEGER NOT NULL,
    ip TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS sessions_player ON sessions (player_id);
CREATE TABLE IF NOT EXISTS matches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL, crc TEXT NOT NULL, platform TEXT NOT NULL,
    duration INTEGER NOT NULL, rounds INTEGER NOT NULL, players INTEGER NOT NULL,
    sig TEXT NOT NULL, ip TEXT NOT NULL, reporter INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS matches_sig ON matches (sig, ts);
CREATE TABLE IF NOT EXISTS match_players (
    match_id INTEGER NOT NULL, player_id INTEGER NOT NULL, ts INTEGER NOT NULL,
    score INTEGER NOT NULL, targets INTEGER NOT NULL, win INTEGER NOT NULL,
    rating_delta REAL NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS mp_player_ts ON match_players (player_id, ts);
CREATE TABLE IF NOT EXISTS solo_scores (
    player_id INTEGER NOT NULL, challenge INTEGER NOT NULL, score INTEGER NOT NULL,
    ts INTEGER NOT NULL, PRIMARY KEY (player_id, challenge)
);
CREATE INDEX IF NOT EXISTS solo_top ON solo_scores (challenge, score);
CREATE TABLE IF NOT EXISTS maps (
    crc TEXT PRIMARY KEY, platform TEXT NOT NULL DEFAULT '', name TEXT NOT NULL DEFAULT '',
    approved INTEGER NOT NULL DEFAULT 0, first_seen INTEGER NOT NULL, seen INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS courses (
    hash TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', sort INTEGER NOT NULL DEFAULT 0,
    approved INTEGER NOT NULL DEFAULT 0, first_seen INTEGER NOT NULL,
    targets INTEGER                      -- non-bonus targets (set when imported from a game folder); NULL = not known
);
CREATE TABLE IF NOT EXISTS course_scores (
    player_id INTEGER NOT NULL, hash TEXT NOT NULL, score INTEGER NOT NULL, ts INTEGER NOT NULL,
    PRIMARY KEY (player_id, hash)
);
CREATE INDEX IF NOT EXISTS course_top ON course_scores (hash, score);
CREATE TABLE IF NOT EXISTS course_times (
    player_id INTEGER NOT NULL, hash TEXT NOT NULL, ms INTEGER NOT NULL, ts INTEGER NOT NULL,
    PRIMARY KEY (player_id, hash)
);
CREATE INDEX IF NOT EXISTS course_fast ON course_times (hash, ms);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL,
    header TEXT NOT NULL, body TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS admin_user (
    id INTEGER PRIMARY KEY CHECK (id = 1), name TEXT NOT NULL, email TEXT NOT NULL, pass_hash TEXT NOT NULL,
    created INTEGER NOT NULL, last_login INTEGER NOT NULL DEFAULT 0
);
DROP TABLE IF EXISTS admin_pending;   -- the e-mailed sign-in codes of an earlier version
CREATE TABLE IF NOT EXISTS admin_sessions (
    token_hash TEXT PRIMARY KEY, created INTEGER NOT NULL, last_seen INTEGER NOT NULL, ip TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS admin_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, ip TEXT NOT NULL, event TEXT NOT NULL, detail TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS throttle (kind TEXT NOT NULL, k TEXT NOT NULL, ts INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS throttle_idx ON throttle (kind, k, ts);
"""


class Database:
    def __init__(self, path):
        if path != ":memory:":
            d = os.path.dirname(os.path.abspath(path))
            os.makedirs(d, exist_ok=True)
        self.path = path
        self.lock = threading.RLock()
        self.conn = sqlite3.connect(path, check_same_thread=False, isolation_level=None, timeout=8.0)
        self.conn.row_factory = sqlite3.Row
        with self.lock:
            if path != ":memory:":
                self.conn.execute("PRAGMA journal_mode = WAL")
                try:
                    os.chmod(path, 0o600)          # hashes and e-mail addresses: owner only
                except OSError:
                    pass
            self.conn.execute("PRAGMA foreign_keys = ON")
            self.conn.executescript(SCHEMA)
            if "targets" not in [r["name"] for r in self.conn.execute("PRAGMA table_info(courses)").fetchall()]:
                self.conn.execute("ALTER TABLE courses ADD COLUMN targets INTEGER")
            # course names imported by an earlier version kept the script's quoting (Frickin\' Freezin\')
            from .coursehash import unescape
            for r in self.conn.execute("SELECT hash, name FROM courses WHERE instr(name, char(92)) > 0").fetchall():
                self.conn.execute("UPDATE courses SET name = ? WHERE hash = ?", (unescape(r["name"]), r["hash"]))

    def q(self, sql, args=()):
        with self.lock:
            return self.conn.execute(sql, args).fetchall()

    def one(self, sql, args=()):
        with self.lock:
            return self.conn.execute(sql, args).fetchone()

    def scalar(self, sql, args=(), default=None):
        r = self.one(sql, args)
        return default if r is None else r[0]

    def x(self, sql, args=()):
        with self.lock:
            cur = self.conn.execute(sql, args)
            return cur

    def transaction(self):
        return _Tx(self)

    def close(self):
        with self.lock:
            self.conn.close()


class _Tx:
    """`with db.transaction():` - BEGIN IMMEDIATE ... COMMIT, ROLLBACK on error (holds the db lock)."""

    def __init__(self, db):
        self.db = db

    def __enter__(self):
        self.db.lock.acquire()
        try:
            self.db.conn.execute("BEGIN IMMEDIATE")
        except Exception:
            self.db.lock.release()
            raise
        return self.db

    def __exit__(self, et, ev, tb):
        try:
            self.db.conn.execute("COMMIT" if et is None else "ROLLBACK")
        finally:
            self.db.lock.release()
        return False
