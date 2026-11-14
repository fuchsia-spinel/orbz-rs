"""Passwords, login sessions and request throttling."""
import hashlib
import hmac
import os
import secrets
import threading

from .ipaddr import net_key

SCRYPT_N, SCRYPT_R, SCRYPT_P = 2 ** 14, 8, 1          # 16 MiB, ~50 ms
_hash_slots = threading.BoundedSemaphore(4)            # unauthenticated requests must not be able to pin every core


def hash_password(pw: str) -> str:
    salt = os.urandom(16)
    with _hash_slots:
        dk = hashlib.scrypt(pw.encode("utf-8"), salt=salt, n=SCRYPT_N, r=SCRYPT_R, p=SCRYPT_P, dklen=32, maxmem=64 * 1024 * 1024)
    return "scrypt$%d$%d$%d$%s$%s" % (SCRYPT_N, SCRYPT_R, SCRYPT_P, salt.hex(), dk.hex())


def verify_password(pw: str, stored: str) -> bool:
    try:
        scheme, n, r, p, salt, want = stored.split("$")
        if scheme != "scrypt":
            return False
        n, r, p = int(n), int(r), int(p)
        if n > 2 ** 20 or r > 32 or p > 16:             # never let a (corrupt) database row pick absurd costs
            return False
        with _hash_slots:
            dk = hashlib.scrypt(pw.encode("utf-8"), salt=bytes.fromhex(salt), n=n, r=r, p=p, dklen=len(want) // 2,
                                maxmem=256 * 1024 * 1024)
        return hmac.compare_digest(dk.hex(), want)
    except (ValueError, TypeError):
        return False


def _th(token: str) -> str:
    return hashlib.sha256(token.encode("ascii", "replace")).hexdigest()


class Session:
    __slots__ = ("player_id", "name", "token_hash", "ip")

    def __init__(self, player_id, name, token_hash, ip):
        self.player_id, self.name, self.token_hash, self.ip = player_id, name, token_hash, ip


class Sessions:
    def __init__(self, db, cfg):
        self.db, self.cfg = db, cfg

    def create(self, player_id, ip, now):
        token = secrets.token_urlsafe(32)               # 256 bits; only its SHA-256 is stored
        with self.db.transaction():
            self.db.x("INSERT INTO sessions (token_hash, player_id, created, last_seen, ip) VALUES (?,?,?,?,?)",
                      (_th(token), player_id, now, now, ip))
            # keep only the newest N sessions per player
            self.db.x("DELETE FROM sessions WHERE player_id = ? AND token_hash NOT IN "
                      "(SELECT token_hash FROM sessions WHERE player_id = ? ORDER BY created DESC, rowid DESC LIMIT ?)",
                      (player_id, player_id, self.cfg.max_sessions_per_player))
            self.db.x("DELETE FROM sessions WHERE last_seen < ? OR created < ?",
                      (now - self.cfg.session_ttl, now - self.cfg.session_max_age))
        return token

    def lookup(self, token, ip, now):
        if not token or len(token) > 128:
            return None
        h = _th(token)
        r = self.db.one("SELECT s.*, p.name, p.disabled FROM sessions s JOIN players p ON p.id = s.player_id "
                        "WHERE s.token_hash = ?", (h,))
        if r is None:
            return None
        dead = (r["disabled"] or now - r["last_seen"] > self.cfg.session_ttl or now - r["created"] > self.cfg.session_max_age
                or (self.cfg.bind_session_to_ip and r["ip"] != ip))
        if dead:
            self.db.x("DELETE FROM sessions WHERE token_hash = ?", (h,))
            return None
        if now - r["last_seen"] >= 60:
            self.db.x("UPDATE sessions SET last_seen = ? WHERE token_hash = ?", (now, h))
        return Session(r["player_id"], r["name"], h, ip)

    def revoke(self, token_hash):
        self.db.x("DELETE FROM sessions WHERE token_hash = ?", (token_hash,))

    def revoke_player(self, player_id, except_hash=None):
        if except_hash:
            self.db.x("DELETE FROM sessions WHERE player_id = ? AND token_hash != ?", (player_id, except_hash))
        else:
            self.db.x("DELETE FROM sessions WHERE player_id = ?", (player_id,))


class Throttle:
    def __init__(self, db):
        self.db = db

    def count(self, kind, key, window, now):
        key = net_key(key)                              # an IPv6 client is counted as its /64
        return self.db.scalar("SELECT COUNT(*) FROM throttle WHERE kind = ? AND k = ? AND ts >= ?", (kind, key, now - window), 0)

    def limited(self, kind, key, maximum, window, now):
        return self.count(kind, key, window, now) >= maximum

    def hit(self, kind, key, now):
        self.db.x("INSERT INTO throttle (kind, k, ts) VALUES (?,?,?)", (kind, net_key(key), now))

    def purge(self, now):
        self.db.x("DELETE FROM throttle WHERE ts < ?", (now - 86400,))
