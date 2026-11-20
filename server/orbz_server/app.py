"""Wires the pieces together and routes a request to the right service."""
import logging
import random
import secrets
import threading
import time

from . import auth, master as M, nat as N
from .db import Database
from .mail import SmtpMailer
from .rank import Ctx, RankService
from .registry import Registry

log = logging.getLogger("orbz_server")

PATH_RANK = "/v2/rank"
PATH_MASTER = "/v2/master"


KNOWN_VERBS = {
    PATH_RANK: frozenset(n[2:] for n in dir(RankService) if n.startswith("v_")),
    PATH_MASTER: frozenset(["types", "list", "listi", "heartbeat", "unlist", "listed", "natinfo", "punch", "ticketkey"]),
}


class App:
    def __init__(self, cfg, mailer=None, now=time.time, udp_sock=None, db=None):
        self.cfg = cfg
        self.now = now
        self.db = db or Database(cfg.db_path)
        self.sessions = auth.Sessions(self.db, cfg)
        self.throttle = auth.Throttle(self.db)
        self.rank = RankService(self.db, cfg, self.sessions, self.throttle, mailer or SmtpMailer(cfg))
        self.lock = threading.RLock()
        self.registry = Registry(timeout=cfg.master_timeout, max_per_ip=cfg.max_servers_per_ip,
                                 max_per_owner=cfg.max_servers_per_account, game_types=cfg.game_types or None)
        loop_as = cfg.loopback_as
        if loop_as == "auto":
            loop_as = M.lan_address() or ""
        cfg.loopback_as = loop_as
        sock = udp_sock or M.open_udp_socket(cfg.udp_bind_host, cfg.udp_port)
        self.nat = N.NatBroker(cfg)
        self.verifier = M.UdpVerifier(self.registry, self.lock, sock, loopback_as=loop_as, nat=self.nat)
        secret = self.rank._meta_get("ticket_secret", "")
        if len(secret) != 64:
            secret = secrets.token_hex(32)
            self.rank._meta_set("ticket_secret", secret)
        self.master = M.MasterService(cfg, self.registry, self.lock, self.verifier, self.throttle, nat=self.nat,
                                      ticket_secret=bytes.fromhex(secret), rank_of=self.rank.rank_of,
                                      on_join=self.rank.note_join)

        from .web import Web                              # the public pages (read-only, no JavaScript)
        self.web = Web(self, now=now) if cfg.web_enabled else None
        from .adminweb import AdminWeb                     # /admin (needs the site's page layout, so it needs the web site on)
        self.admin = AdminWeb(self) if cfg.web_enabled and cfg.admin_enabled else None

    def start(self):
        self.verifier.start()

    def stop(self):
        self.verifier.stop()
        self.verifier.join(2)

    def dispatch(self, path, query, ip, token):
        """-> (http_status, payload, verb). `ip` is the TLS peer address."""
        now = int(self.now())
        session = self.sessions.lookup(token, ip, now) if token else None
        ctx = Ctx(ip, session, now)
        if random.randrange(100) == 0:
            self.throttle.purge(now)
        svc = {PATH_RANK: self.rank, PATH_MASTER: self.master}.get(path)
        if svc is None:
            return 404, "0^-1", "?"
        payload = svc.handle(query, ctx)
        status = 401 if payload == "0^8" else 200
        verb = query.split("^", 1)[0].strip().lower()
        known = verb in KNOWN_VERBS[path]               # only fixed names are ever logged, never client-supplied text
        return status, payload, verb if known else "?"
