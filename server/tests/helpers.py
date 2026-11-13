import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from orbz_server import auth                      # noqa: E402
from orbz_server.config import Config            # noqa: E402
from orbz_server.db import Database               # noqa: E402
from orbz_server.rank import Ctx, RankService     # noqa: E402

T0 = 1700000000


class MailStub:
    def __init__(self):
        self.sent = []

    def send(self, to, subject, body):
        self.sent.append((to, subject, body))
        return True


class Env:
    """A rank service on an in-memory database with a controllable clock."""

    def __init__(self, **cfg_kw):
        self.cfg = Config(**cfg_kw)
        self.db = Database(":memory:")
        self.sessions = auth.Sessions(self.db, self.cfg)
        self.th = auth.Throttle(self.db)
        self.mail = MailStub()
        self.svc = RankService(self.db, self.cfg, self.sessions, self.th, self.mail)
        self.now = T0

    def __del__(self):
        try:
            self.db.close()
        except Exception:
            pass

    def call(self, query, ip="1.1.1.1", token=None, now=None):
        now = self.now if now is None else now
        session = self.sessions.lookup(token, ip, now) if token else None
        return self.svc.handle(query, Ctx(ip, session, now))

    def make(self, name, pw="secret1", ip="1.1.1.1", email=None):
        """create an account, return (id, token)"""
        r = self.call("create^%s^%s^%s^21-6" % (name, pw, email or name + "@example.org"), ip)
        f = r.split("^")
        assert f[0] == "1", r
        return int(f[1]), f[3]
