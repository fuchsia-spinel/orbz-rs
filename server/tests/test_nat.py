import socket
import struct
import threading
import time
import unittest

from helpers import MailStub
from orbz_server import nat as N
from orbz_server import packets as P
from orbz_server.app import PATH_MASTER, PATH_RANK
from test_master import make_app, info


class Peer:
    """A UDP socket that plays a host or a client: binds at the master, answers the master's queries, records NAT packets."""

    def __init__(self, master_udp, answer=True, mission="Tutorial", name="Test Host", host_key=None):
        self.host_key = host_key
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("127.0.0.1", 0))
        self.sock.settimeout(0.1)
        self.port = self.sock.getsockname()[1]
        self.master = master_udp
        self.nonce = int.from_bytes(__import__("os").urandom(8), "little") | 1
        self.answer, self.mission, self.name = answer, mission, name
        self.bound = None
        self.punches = []
        self.relayed = []
        self.hellos = []
        self._halt = threading.Event()
        self.t = threading.Thread(target=self._run, daemon=True)
        self.t.start()

    def bind(self):
        self.sock.sendto(P.header(N.NAT_BIND, 0, 7) + struct.pack("<Q", self.nonce), self.master)

    def hexnonce(self):
        return "%x" % self.nonce

    def _run(self):
        while not self._halt.is_set():
            try:
                data, src = self.sock.recvfrom(4096)
            except (socket.timeout, OSError):
                continue
            t, flags, key, r = P.parse_header(data)
            if t == N.NAT_BOUND:
                n = r.u64()
                ip = r.cstr()
                port = r.u16()
                if n == self.nonce:
                    self.bound = (ip, port)
            elif t == N.NAT_PUNCH:
                token = r.u64()
                ip = r.cstr()
                port = r.u16()
                self.punches.append((token, (ip, port), flags, src))
            elif t == N.NAT_RELAY:
                self.relayed.append((r.u64(), data[14:], src))
            elif t == P.INFO_REQUEST and self.answer:
                self.sock.sendto(info().pack(flags, key), src)
            elif t == P.PING_REQUEST and self.answer:
                out = P.header(P.PING_RESPONSE, flags, key) + P.cstr("Orbz 2.1") + struct.pack("<II", 210, 210) + P.cstr(self.name)
                self.sock.sendto(out, src)
            elif t == P.GAME_INFO_REQUEST and self.answer:
                out = P.header(P.GAME_INFO_RESPONSE, flags, key) + P.cstr("Orbz") + P.cstr("Lobby")
                m = self.mission.encode()
                out += struct.pack("<H", len(m)) + m + struct.pack("<BBBBH", 0, 3, 10, 0, 800)
                i = b"Windows"
                out += struct.pack("<H", len(i)) + i
                if self.host_key:
                    out += b"K" + self.host_key
                self.sock.sendto(out, src)

    def wait(self, pred, secs=3.0):
        end = time.time() + secs
        while time.time() < end:
            if pred():
                return True
            time.sleep(0.02)
        return False

    def close(self):
        self._halt.set()
        self.t.join(1)
        self.sock.close()


class NatBase(unittest.TestCase):
    def make(self, **kw):
        self.app = make_app(**kw)
        self.udp = ("127.0.0.1", self.app.verifier.port)
        self.peers = []
        self.host_tok = self.login("hostacct")
        self.client_tok = self.login("clientacct")

    def tearDown(self):
        for p in self.peers:
            p.close()
        self.app.stop()

    def login(self, name, ip="127.0.0.1"):
        st, p, _ = self.app.dispatch(PATH_RANK, "create^%s^secret1^%s@example.org^21-6" % (name, name), ip, "")
        self.assertEqual(p.split("^")[0], "1", p)
        return p.split("^")[3]

    def peer(self, **kw):
        p = Peer(self.udp, **kw)
        self.peers.append(p)
        return p

    def m(self, q, tok, ip="127.0.0.1"):
        return self.app.dispatch(PATH_MASTER, q, ip, tok)[1]

    def bound(self, p):
        p.bind()
        self.assertTrue(p.wait(lambda: p.bound is not None), "no NAT_BOUND")
        return p

    def hosted(self, **kw):
        h = self.bound(self.peer(**kw))
        self.assertEqual(self.m("heartbeat^28000^%s" % h.hexnonce(), self.host_tok), "1")
        end = time.time() + 3
        while time.time() < end and self.m("listed^28000^%s" % h.hexnonce(), self.host_tok) != "1^1":
            time.sleep(0.05)
        self.assertEqual(self.m("listed^28000^%s" % h.hexnonce(), self.host_tok), "1^1")
        return h


class Brokering(NatBase):
    def setUp(self):
        self.make()

    def test_natinfo(self):
        self.assertEqual(self.m("natinfo", self.host_tok), "1^%d^127.0.0.1" % self.app.verifier.port)

    def test_bind_reports_the_mapping_the_master_saw(self):
        h = self.bound(self.peer())
        self.assertEqual(h.bound, ("127.0.0.1", h.port))

    def test_a_host_is_listed_under_its_mapping_not_the_port_it_claims(self):
        h = self.hosted()
        self.assertEqual(list(self.app.registry.entries), [("127.0.0.1", h.port)])
        r = self.m("list^Orbz^Any", self.client_tok).split("^")
        self.assertEqual(r[:4], ["1", "1", "127.0.0.1", str(h.port)])

    def test_verbose_list_carries_what_a_browser_shows(self):
        h = self.hosted(mission="Tutorial", name="Test Host")
        self.assertTrue(h.wait(lambda: self.app.registry.listed()[0].extra.get("name")))
        r = self.m("listi^Orbz^Any", self.client_tok).split("^")
        self.assertEqual(r[:2], ["1", "1"])
        f = r[2:]
        self.assertEqual(f[:3], ["127.0.0.1", str(h.port), "1"])
        self.assertEqual(f[3], "Test Host")
        self.assertEqual(f[4], "Orbz 2.1")
        self.assertEqual(f[5:8], ["Orbz", "Lobby", "Tutorial"])
        self.assertEqual(f[8:13], ["0", "3", "10", "0", "800"])
        self.assertLess(int(f[13]), 2000)
        self.assertEqual(f[14], "Windows")
        self.assertEqual(f[15:], ["k", ""])              # trailer: this host announced no key

    def test_verbose_list_respects_the_filters(self):
        self.hosted()
        self.assertEqual(self.m("listi^Other^Any", self.client_tok), "1^0")

    def test_heartbeat_needs_a_bound_socket_from_the_same_address(self):
        h = self.peer()
        self.assertEqual(self.m("heartbeat^28000^%s" % h.hexnonce(), self.host_tok), "0^4")      # never bound
        self.bound(h)
        self.assertEqual(self.m("heartbeat^28000^%s" % h.hexnonce(), self.host_tok, ip="9.9.9.9"), "0^4")
        self.assertEqual(self.m("heartbeat^28000^zz", self.host_tok), "0^2")
        self.assertEqual(self.m("heartbeat^28000^%s" % ("f" * 17), self.host_tok), "0^2")

    def test_a_new_mapping_replaces_the_old_entry(self):
        h = self.hosted()
        old = list(self.app.registry.entries)
        # the router handed the same host a different mapping: same nonce from another socket
        h2 = self.peer()
        h2.nonce = h.nonce
        h2.bind()
        self.assertTrue(h2.wait(lambda: h2.bound is not None))
        self.assertEqual(self.m("heartbeat^28000^%s" % h.hexnonce(), self.host_tok), "1")
        self.assertEqual(list(self.app.registry.entries), [("127.0.0.1", h2.port)])
        self.assertNotEqual(old, list(self.app.registry.entries))

    def test_a_plain_listing_from_before_the_mapping_was_known_is_replaced_not_doubled(self):
        # the first beat (no nonce yet) lists the game at the address the master sees; the next one, with the nonce, lists the
        # mapped address. The game must be listed once.
        self.assertEqual(self.m("heartbeat^28000", self.host_tok), "1")
        self.assertEqual(list(self.app.registry.entries), [("127.0.0.1", 28000)])
        h = self.hosted()
        self.assertEqual(list(self.app.registry.entries), [("127.0.0.1", h.port)])

    def test_unlist_by_nonce_also_drops_a_plain_listing_of_the_same_game(self):
        self.assertEqual(self.m("heartbeat^28000", self.host_tok), "1")
        h = self.hosted()
        self.assertEqual(self.app.registry.entries.keys() == {("127.0.0.1", h.port)}, True)
        self.assertEqual(self.m("heartbeat^28000", self.host_tok), "1")           # a stray plain beat
        self.assertEqual(self.m("unlist^28000^%s" % h.hexnonce(), self.host_tok), "1")
        self.assertEqual(self.app.registry.entries, {})

    def test_a_restarted_host_replaces_its_old_listing(self):
        # the first run never sent `unlist` (closed in a hurry); the second run has a new socket, nonce and mapping
        key = bytes(range(1, 33))
        old = self.hosted(host_key=key)
        self.assertTrue(old.wait(lambda: self.app.registry.entries[("127.0.0.1", old.port)].extra.get("host_key")))
        new = self.hosted(host_key=key)
        self.assertTrue(new.wait(lambda: list(self.app.registry.entries) == [("127.0.0.1", new.port)]),
                        list(self.app.registry.entries))
        r = self.m("listi^Orbz^Any", self.client_tok).split("^")
        self.assertEqual(r[:2], ["1", "1"])
        self.assertEqual(r[2 + 15], "k")                  # after the 15 fields of the one entry: the key trailer
        self.assertEqual(r[2 + 16], key.hex())

    def test_other_accounts_and_other_keys_are_left_alone(self):
        a = self.hosted(host_key=bytes(range(1, 33)))
        self.assertTrue(a.wait(lambda: self.app.registry.entries[("127.0.0.1", a.port)].extra.get("host_key")))
        other = self.bound(self.peer(host_key=bytes(range(1, 33))))             # the same key, but another account
        self.assertEqual(self.m("heartbeat^28001^%s" % other.hexnonce(), self.client_tok), "1")
        self.assertTrue(other.wait(lambda: self.app.registry.entries.get(("127.0.0.1", other.port)) is not None and
                                   self.app.registry.entries[("127.0.0.1", other.port)].extra.get("host_key")))
        self.assertEqual(len(self.app.registry.entries), 2)

    def test_unlist_by_nonce(self):
        h = self.hosted()
        self.assertEqual(self.m("unlist^28000^%s" % h.hexnonce(), self.client_tok), "0^1")      # not his
        self.assertEqual(self.m("unlist^28000^%s" % h.hexnonce(), self.host_tok), "1")
        self.assertEqual(self.app.registry.entries, {})

    def test_punch_tells_the_host_where_the_client_is_and_the_client_where_the_host_is(self):
        h = self.hosted()
        c = self.bound(self.peer())
        r = self.m("punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce()), self.client_tok).split("^")
        self.assertEqual(r[0], "1", r)
        token = int(r[1], 16)
        self.assertEqual(r[2:5], ["127.0.0.1", str(h.port), "1"])
        self.assertEqual(r[5], "", "a host with no key announces none")
        self.assertTrue(h.wait(lambda: h.punches))
        t, client_ep, flags, src = h.punches[0]
        self.assertEqual((t, client_ep, flags), (token, ("127.0.0.1", c.port), 1))
        self.assertEqual(src, self.udp)                     # it arrives from the master's address: the hole the host keeps open

    def test_punch_hands_the_client_the_hosts_public_key(self):
        key = bytes(range(32))
        h = self.hosted(host_key=key)
        c = self.bound(self.peer())
        r = self.m("punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce()), self.client_tok).split("^")
        self.assertEqual(r[0], "1", r)
        self.assertEqual(r[5], key.hex())

    # ---- join tickets: the master vouches for who is joining
    def _ticket_check(self, key, token, ticket, now=None):
        import hashlib, hmac
        exp, pid, rank, nm, mac = ticket.split(".")
        want = hmac.new(key, ("orbz-ticket-v1|%016x|%s.%s.%s.%s" % (token, exp, pid, rank, nm)).encode(), hashlib.sha256).hexdigest()
        ok = hmac.compare_digest(want, mac) and int(exp) >= (now if now is not None else time.time())
        return ok, int(pid), int(rank), bytes.fromhex(nm).decode()

    def test_the_ticket_key_comes_with_the_masters_clock(self):
        """A host whose own clock is wrong checks a ticket's expiry against the master's time."""
        h = self.hosted()
        r = self.m("ticketkey^28000^%s" % h.hexnonce(), self.host_tok).split("^")
        self.assertEqual(len(r), 3, r)
        self.assertEqual(len(bytes.fromhex(r[1])), 32)
        self.assertLess(abs(int(r[2]) - int(time.time())), 5)

    def test_a_brokered_join_is_recorded_for_the_rank_service(self):
        """The master saw who it brought into whose game; a result may only name those players."""
        h = self.hosted()
        c = self.bound(self.peer())
        self.assertEqual(self.app.rank.db.scalar("SELECT COUNT(*) FROM joins"), 0)
        r = self.m("punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce()), self.client_tok).split("^")
        self.assertEqual(r[0], "1", r)
        ids = {n: self.app.rank.db.scalar("SELECT id FROM players WHERE name = ?", (n,)) for n in ("hostacct", "clientacct")}
        rows = [tuple(r) for r in self.app.rank.db.q("SELECT host, player FROM joins")]
        self.assertEqual(rows, [(ids["hostacct"], ids["clientacct"])])

    def test_punch_carries_a_ticket_only_the_listings_host_can_check(self):
        h = self.hosted()
        key = bytes.fromhex(self.m("ticketkey^28000^%s" % h.hexnonce(), self.host_tok).split("^")[1])
        self.assertEqual(len(key), 32)
        c = self.bound(self.peer())
        r = self.m("punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce()), self.client_tok).split("^")
        self.assertEqual(r[0], "1", r)
        token, ticket = int(r[1], 16), r[6]
        ok, pid, rank, name = self._ticket_check(key, token, ticket)
        self.assertTrue(ok)
        self.assertEqual(name, "clientacct")
        self.assertGreater(pid, 0)
        # another session token, another key, an altered field and an old ticket are all refused
        self.assertFalse(self._ticket_check(key, token + 1, ticket)[0])
        self.assertFalse(self._ticket_check(bytes(32), token, ticket)[0])
        parts = ticket.split(".")
        parts[1] = str(int(parts[1]) + 1)
        self.assertFalse(self._ticket_check(key, token, ".".join(parts))[0])
        self.assertFalse(self._ticket_check(key, token, ticket, now=time.time() + 10000)[0])

    def test_a_player_on_the_hosts_network_is_vouched_for_without_a_brokered_path(self):
        """Joining a listed game directly (same LAN): the master still records who joined and signs a ticket for the direct route."""
        h = self.hosted(host_key=bytes(range(32)))
        key = bytes.fromhex(self.m("ticketkey^28000^%s" % h.hexnonce(), self.host_tok).split("^")[1])
        r = self.m("vouch^127.0.0.1^%d" % h.port, self.client_tok).split("^")
        self.assertEqual(r[0], "1", r)
        self.assertEqual(r[2], bytes(range(32)).hex())
        ok, pid, rank, name = self._ticket_check(key, 0, r[1])
        self.assertTrue(ok)
        self.assertEqual(name, "clientacct")
        # a brokered path has a real token: this ticket is no good there, and nobody else's key checks it
        self.assertFalse(self._ticket_check(key, 12345, r[1])[0])
        self.assertFalse(self._ticket_check(bytes(32), 0, r[1])[0])
        ids = {n: self.app.rank.db.scalar("SELECT id FROM players WHERE name = ?", (n,)) for n in ("hostacct", "clientacct")}
        self.assertEqual([tuple(x) for x in self.app.rank.db.q("SELECT host, player FROM joins")], [(ids["hostacct"], ids["clientacct"])])
        # the same by the host's key, which a LAN search learns from the host itself
        r2 = self.m("vouch^%s" % bytes(range(32)).hex(), self.client_tok).split("^")
        self.assertEqual(r2[0], "1", r2)
        self.assertTrue(self._ticket_check(key, 0, r2[1])[0])
        self.assertEqual(self.m("vouch^%s" % bytes(range(1, 33)).hex(), self.client_tok), "0^1")    # no such game
        # refusals
        self.assertEqual(self.m("vouch^127.0.0.1^%d" % (h.port + 1), self.client_tok), "0^1")
        self.assertEqual(self.m("vouch^nonsense^%d" % h.port, self.client_tok), "0^2")
        self.assertEqual(self.m("vouch^127.0.0.1", self.client_tok), "0^2")
        self.assertEqual(self.m("vouch^127.0.0.1^%d" % h.port, "bad token"), "0^8")

    def test_ticket_key_is_the_listings_hosts_only(self):
        h = self.hosted()
        self.assertEqual(self.m("ticketkey^28000^%s" % h.hexnonce(), self.client_tok), "0^1")
        self.assertEqual(self.m("ticketkey^28000", self.client_tok), "0^1")
        self.assertEqual(self.m("ticketkey^28000^%s" % h.hexnonce(), "bad token"), "0^8")

    def test_the_ticket_secret_survives_a_restart_so_a_hosts_key_stays_valid(self):
        s1 = self.app.rank._meta_get("ticket_secret")
        self.assertEqual(len(s1), 64)
        self.assertEqual(self.app.master.ticket_secret.hex(), s1)

    def test_punch_refusals(self):
        h = self.hosted()
        c = self.peer()
        q = "punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce())
        self.assertEqual(self.m(q, self.client_tok), "0^4")                                  # client not bound
        self.bound(c)
        self.assertEqual(self.m("punch^127.0.0.1^%d^%s" % (h.port + 1, c.hexnonce()), self.client_tok), "0^1")   # not a game
        self.assertEqual(self.m(q, self.client_tok, ip="9.9.9.9"), "0^4")                    # somebody else's mapping
        self.assertEqual(self.m("punch^127.0.0.1^%d" % h.port, self.client_tok), "0^2")
        self.assertEqual(self.m("punch^nonsense^%d^%s" % (h.port, c.hexnonce()), self.client_tok), "0^2")
        self.assertEqual(self.m(q, ""), "0^8")                                               # login required
        self.assertEqual(h.punches, [])

    def test_punch_is_rate_limited(self):
        h = self.hosted()
        c = self.bound(self.peer())
        q = "punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce())
        out = [self.m(q, self.client_tok)[0] for _ in range(14)]
        self.assertEqual(out.count("1"), 12)
        self.assertEqual(self.m(q, self.client_tok), "0^9")

    def test_binds_are_not_taken_over_by_another_address(self):
        h = self.bound(self.peer())
        # a replay of the same nonce from a "different address" is simulated at the broker (all test sockets are 127.0.0.1)
        b = self.app.nat
        r = P.Reader(struct.pack("<Q", h.nonce))
        now = time.monotonic()
        self.assertIsNone(b.on_bind(1, r, ("6.6.6.6", 5555), now))
        self.assertEqual(b.binds[h.nonce][0], ("127.0.0.1", h.port))

    def test_bind_rate_limit_per_address(self):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(0.3)
        self.addCleanup(s.close)
        for i in range(60):
            s.sendto(P.header(N.NAT_BIND, 0, 1) + struct.pack("<Q", 1000 + i), self.udp)
        time.sleep(0.4)
        self.assertLessEqual(self.app.nat.stats["binds"], 20)
        self.assertGreater(self.app.nat.stats["bind_dropped"], 0)

    def test_truncated_nat_packets_are_ignored(self):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.addCleanup(s.close)
        s.sendto(P.header(N.NAT_BIND, 0, 1) + b"\x01\x02", self.udp)
        s.sendto(P.header(N.NAT_RELAY, 0, 1), self.udp)
        time.sleep(0.2)
        self.assertEqual(self.app.nat.binds, {})


class Relay(NatBase):
    def setUp(self):
        self.make()

    def session(self):
        h = self.hosted()
        c = self.bound(self.peer())
        r = self.m("punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce()), self.client_tok).split("^")
        self.assertEqual(r[0], "1", r)
        return h, c, int(r[1], 16)

    def relay(self, peer, token, payload):
        peer.sock.sendto(P.header(N.NAT_RELAY, 0, 0) + struct.pack("<Q", token) + payload, self.udp)

    def test_packets_go_to_the_other_side_only(self):
        h, c, token = self.session()
        self.relay(c, token, b"hello host")
        self.assertTrue(h.wait(lambda: h.relayed))
        self.assertEqual(h.relayed[0][:2], (token, b"hello host"))
        self.assertEqual(h.relayed[0][2], self.udp)
        self.relay(h, token, b"hello client")
        self.assertTrue(c.wait(lambda: c.relayed))
        self.assertEqual(c.relayed[0][:2], (token, b"hello client"))
        self.assertEqual(self.app.nat.stats["relayed_packets"], 2)

    def test_a_third_party_cannot_inject_or_listen(self):
        h, c, token = self.session()
        x = self.peer()
        self.relay(x, token, b"evil")
        self.relay(c, token ^ 1, b"wrong token")
        time.sleep(0.3)
        self.assertEqual((h.relayed, x.relayed, c.relayed), ([], [], []))
        self.assertEqual(self.app.nat.stats["relay_dropped"], 2)

    def test_the_rate_is_capped_per_session(self):
        self.app.cfg.nat_relay_kbps = 8                 # 1 KiB/s, bucket 2 KiB
        h, c, token = self.session()
        for _ in range(40):
            self.relay(c, token, b"x" * 1000)
        time.sleep(0.5)
        self.assertLess(len(h.relayed), 6)
        self.assertGreater(self.app.nat.stats["relay_dropped"], 30)

    def test_oversized_packets_are_dropped(self):
        h, c, token = self.session()
        self.relay(c, token, b"x" * 1500)
        time.sleep(0.2)
        self.assertEqual(h.relayed, [])

    def test_sessions_expire(self):
        h, c, token = self.session()
        b = self.app.nat
        s = b.sessions[token]
        b.housekeeping(s.created + b.cfg.nat_punch_window - 1)
        self.assertIn(token, b.sessions)
        b.housekeeping(s.created + b.cfg.nat_punch_window + 1)
        self.assertNotIn(token, b.sessions)
        self.relay(c, token, b"late")
        time.sleep(0.2)
        self.assertEqual(h.relayed, [])

    def test_an_active_relay_session_lives_until_idle(self):
        h, c, token = self.session()
        self.relay(c, token, b"a")
        self.assertTrue(h.wait(lambda: h.relayed))
        b = self.app.nat
        s = b.sessions[token]
        b.housekeeping(s.last_relay + b.cfg.nat_relay_idle - 1)
        self.assertIn(token, b.sessions)
        b.housekeeping(s.last_relay + b.cfg.nat_relay_idle + 1)
        self.assertNotIn(token, b.sessions)


class RelayOff(NatBase):
    def setUp(self):
        self.make(nat_relay=False)

    def test_no_relay_when_switched_off(self):
        h = self.hosted()
        c = self.bound(self.peer())
        r = self.m("punch^127.0.0.1^%d^%s" % (h.port, c.hexnonce()), self.client_tok).split("^")
        self.assertEqual(r[4], "0")
        self.assertTrue(h.wait(lambda: h.punches))
        self.assertEqual(h.punches[0][2], 0)
        c.sock.sendto(P.header(N.NAT_RELAY, 0, 0) + struct.pack("<Q", int(r[1], 16)) + b"x", self.udp)
        time.sleep(0.2)
        self.assertEqual(h.relayed, [])


if __name__ == "__main__":
    unittest.main()
