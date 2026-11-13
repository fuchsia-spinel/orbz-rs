import socket
import threading
import time
import unittest

from helpers import Env, MailStub, T0
from orbz_server import packets as P
from orbz_server.app import App, PATH_MASTER, PATH_RANK
from orbz_server.config import Config
from orbz_server.db import Database
from orbz_server.master import open_udp_socket
from orbz_server.registry import Registry, RegistryError


def info(**kw):
    base = dict(game_type="Orbz", mission_type="Lobby", max_players=10, region_mask=2, status=0, bots=0, cpu=800, players=3)
    base.update(kw)
    return P.ServerInfo(**base)


class GameServer:
    """Behaves like the game's server side of the details exchange (type 10 request -> type 12 reply)."""

    def __init__(self, master_udp, response=None, answer=True, key_offset=0, reply_socket=None):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("127.0.0.1", 0))
        self.sock.settimeout(0.1)
        self.port = self.sock.getsockname()[1]
        self.master_udp = master_udp
        self.response = response or info()
        self.answer, self.key_offset, self.reply_socket = answer, key_offset, reply_socket
        self.requests = 0
        self._halt = threading.Event()
        self.t = threading.Thread(target=self._run, daemon=True)
        self.t.start()

    def _run(self):
        while not self._halt.is_set():
            try:
                data, src = self.sock.recvfrom(2048)
            except (socket.timeout, OSError):
                continue
            ptype, flags, key, _ = P.parse_header(data)
            if ptype == P.INFO_REQUEST:
                self.requests += 1
                if self.answer:
                    (self.reply_socket or self.sock).sendto(self.response.pack(flags, key + self.key_offset), src)

    def close(self):
        self._halt.set()
        self.t.join(1)
        self.sock.close()


def make_app(**kw):
    cfg = Config(max_servers_per_account=2, **kw)
    s = open_udp_socket("127.0.0.1", 0)
    app = App(cfg, mailer=MailStub(), udp_sock=s, db=Database(":memory:"))
    app.start()
    return app


class MasterOverHttps(unittest.TestCase):
    def setUp(self):
        self.app = make_app()
        self.udp = ("127.0.0.1", self.app.verifier.port)
        self.servers = []
        self.n = 0
        self.tok = self.login("hostaccount")

    def tearDown(self):
        for s in self.servers:
            s.close()
        self.app.stop()

    def login(self, name, ip="127.0.0.1"):
        st, p, _ = self.app.dispatch(PATH_RANK, "create^%s^secret1^%s@example.org^21-6" % (name, name), ip, "")
        self.assertEqual(p.split("^")[0], "1", p)
        return p.split("^")[3]

    def m(self, q, tok=None, ip="127.0.0.1"):
        return self.app.dispatch(PATH_MASTER, q, ip, self.tok if tok is None else tok)[1]

    def host(self, tok=None, **kw):
        gs = GameServer(self.udp, **kw)
        self.servers.append(gs)
        r = self.m("heartbeat^%d" % gs.port, tok)
        return gs, r

    def wait_listed(self, gs, tok=None, want=True, secs=3.0):
        end = time.time() + secs
        while time.time() < end:
            r = self.m("listed^%d" % gs.port, tok)
            if r == "1^%d" % (1 if want else 0):
                return True
            time.sleep(0.05)
        return False

    def listing(self, q="list^Orbz^Any", tok=None):
        f = self.m(q, tok).split("^")
        self.assertEqual(f[0], "1", f)
        n = int(f[1])
        return sorted((f[2 + 2 * i], int(f[3 + 2 * i])) for i in range(n))

    def test_everything_needs_a_login(self):
        for q in ("types", "list^Orbz", "heartbeat^28000", "unlist^28000", "listed^28000"):
            st, p, _ = self.app.dispatch(PATH_MASTER, q, "127.0.0.1", "")
            self.assertEqual((st, p), (401, "0^8"), q)
            st, p, _ = self.app.dispatch(PATH_MASTER, q, "127.0.0.1", "not-a-token")
            self.assertEqual((st, p), (401, "0^8"), q)

    def test_unknown_verb_and_path(self):
        self.assertEqual(self.m("bogus"), "0^-1")
        self.assertEqual(self.app.dispatch("/v2/nothing", "x", "127.0.0.1", self.tok)[0], 404)
        # rank verbs are not reachable through the master path and vice versa
        self.assertEqual(self.m("rank^1"), "0^-1")
        self.assertEqual(self.app.dispatch(PATH_RANK, "heartbeat^1", "127.0.0.1", self.tok)[1], "0^-1")

    def test_register_verify_list(self):
        gs, r = self.host()
        self.assertEqual(r, "1")
        self.assertTrue(self.wait_listed(gs))
        self.assertEqual(self.listing(), [("127.0.0.1", gs.port)])

    def test_unverified_heartbeat_is_never_listed(self):
        gs, r = self.host(answer=False)
        self.assertEqual(r, "1")
        time.sleep(0.4)
        self.assertEqual(self.m("listed^%d" % gs.port), "1^0")
        self.assertEqual(self.listing(), [])

    def test_wrong_key_not_listed(self):
        gs, _ = self.host(key_offset=1)
        time.sleep(0.4)
        self.assertEqual(self.listing(), [])

    def test_answer_from_other_address_not_listed(self):
        other = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        other.bind(("127.0.0.1", 0))
        self.addCleanup(other.close)
        gs, _ = self.host(reply_socket=other)
        time.sleep(0.4)
        self.assertEqual(self.listing(), [])

    def test_game_type_allowlist(self):
        gs, _ = self.host(response=info(game_type="Other"))
        time.sleep(0.4)
        self.assertEqual(self.listing("list^"), [])

    def test_account_server_limit_and_ownership(self):
        a, _ = self.host()
        b, _ = self.host()
        c, r = self.host()
        self.assertEqual(r, "0^3")                                    # max_servers_per_account = 2
        other = self.login("otheracct", ip="127.0.0.1")
        self.assertEqual(self.m("heartbeat^%d" % a.port, other), "0^3")   # that address belongs to the first account
        self.assertEqual(self.m("unlist^%d" % a.port, other), "0^1")      # ... and only its owner can remove it
        self.assertEqual(self.m("unlist^%d" % a.port), "1")
        self.assertEqual(self.m("listed^%d" % a.port), "0^1")

    def test_bad_heartbeat_arguments(self):
        for q in ("heartbeat", "heartbeat^0", "heartbeat^70000", "heartbeat^abc", "heartbeat^-5"):
            self.assertEqual(self.m(q), "0^2", q)
        self.assertEqual(self.app.dispatch(PATH_MASTER, "heartbeat^28000", "::1", self.tok)[1], "0^2")   # IPv4 list format

    def test_filters_over_https(self):
        a, _ = self.host(response=info(mission_type="Lobby", players=2))
        b, _ = self.host(response=info(mission_type="In Progress", players=6, status=P.FLAG_PASSWORDED))
        self.assertTrue(self.wait_listed(a) and self.wait_listed(b))
        pa, pb = ("127.0.0.1", a.port), ("127.0.0.1", b.port)
        self.assertEqual(self.listing("list^Orbz^Any"), sorted([pa, pb]))
        self.assertEqual(self.listing("list^Orbz^Lobby"), [pa])
        self.assertEqual(self.listing("list^Orbz^Any^5"), [pb])
        self.assertEqual(self.listing("list^Orbz^Any^0^255^0^0^%d" % P.FLAG_PASSWORDED), [pa])
        self.assertEqual(self.listing("list^Orbz^Any^0^255^4"), [])
        self.assertEqual(self.listing("list^Orbz^Any^0^255^3"), sorted([pa, pb]))
        self.assertEqual(self.m("list^Orbz^Any^x"), "0^2")
        self.assertEqual(self.m("list^Orbz^Any^0^999"), "0^2")
        self.assertEqual(self.m("types"), "1^1^Orbz^2^In Progress^Lobby")

    def test_list_rate_limit(self):
        for _ in range(30):
            self.m("types")
        self.assertEqual(self.m("types"), "0^9")

    def test_udp_takes_no_client_requests(self):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(0.5)
        self.addCleanup(s.close)
        for pkt in (P.header(P.GAME_TYPES_REQUEST, 0, 1), P.ListQuery().pack(0, 1), P.header(P.HEARTBEAT, 0, 1), b"\x00", b""):
            s.sendto(pkt, self.udp)
        with self.assertRaises(socket.timeout):
            s.recvfrom(2048)                                          # nothing is ever answered over UDP
        time.sleep(0.2)
        self.assertGreaterEqual(self.app.verifier.stats["dropped"], 3)
        self.assertEqual(self.app.registry.listed(), [])

    def test_unsolicited_details_reply_is_rejected(self):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.addCleanup(s.close)
        s.sendto(info().pack(0, 1234), self.udp)
        time.sleep(0.3)
        self.assertEqual(self.app.registry.listed(), [])
        self.assertEqual(self.app.verifier.stats["info_rejected"], 1)

    def test_loopback_as(self):
        app = make_app(loopback_as="192.168.7.7")
        try:
            tok = app.dispatch(PATH_RANK, "create^lanplayer^secret1^l@example.org^21-6", "127.0.0.1", "")[1].split("^")[3]
            gs = GameServer(("127.0.0.1", app.verifier.port))
            self.servers.append(gs)
            self.assertEqual(app.dispatch(PATH_MASTER, "heartbeat^%d" % gs.port, "127.0.0.1", tok)[1], "1")
            self.assertEqual(list(app.registry.entries), [("192.168.7.7", gs.port)])
        finally:
            app.stop()


class RegistryRules(unittest.TestCase):
    def test_expiry(self):
        r = Registry(timeout=100)
        a = ("1.2.3.4", 1)
        k = r.heartbeat(a, 0, 5)
        r.info_response(a, k, info(), 0)
        self.assertEqual(r.expire(50), 0)
        r.heartbeat(a, 90, 5)
        self.assertEqual(r.expire(150), 0)
        self.assertEqual(r.expire(250), 1)
        self.assertEqual(r.listed(), [])

    def test_limits(self):
        r = Registry(max_per_ip=2, max_per_owner=2)
        r.heartbeat(("1.2.3.4", 1), 0, 1)
        r.heartbeat(("1.2.3.4", 2), 0, 1)
        with self.assertRaises(RegistryError):
            r.heartbeat(("1.2.3.4", 3), 0, 2)          # per IP
        r.heartbeat(("5.6.7.8", 1), 0, 1) if False else None
        with self.assertRaises(RegistryError):
            r.heartbeat(("5.6.7.8", 1), 0, 1)          # per account (already has two)
        r.heartbeat(("5.6.7.8", 1), 0, 2)

    def test_retries_then_drop(self):
        r = Registry(info_retry=3, info_tries=3)
        a = ("1.2.3.4", 1)
        r.heartbeat(a, 0, 1)
        self.assertEqual([len(r.due_retries(t)) for t in (1, 4, 8, 12)], [0, 1, 1, 0])
        self.assertNotIn(a, r.entries)

    def test_details_refresh(self):
        r = Registry(info_refresh=60, min_heartbeat_gap=0)
        a = ("1.2.3.4", 1)
        r.info_response(a, r.heartbeat(a, 0, 1), info(), 0)
        self.assertIsNone(r.heartbeat(a, 30, 1))
        self.assertIsNotNone(r.heartbeat(a, 61, 1))


if __name__ == "__main__":
    unittest.main()
