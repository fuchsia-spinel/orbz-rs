"""Master server part: game-server registry reached over authenticated HTTPS.

Differences from the old UDP-only master:
* game servers announce themselves with an authenticated `heartbeat^<port>` request (so every listed server belongs
  to a logged-in account, and spoofing a heartbeat for somebody else's address is impossible);
* clients fetch the list with `list^...` over HTTPS (login required);
* the master still *verifies* each announced server over UDP, exactly like before: it sends a type-10 details request
  to ip:port and lists the server only when a type-12 reply with the echoed random key arrives from that address.
  That proves the game port is reachable and carries the details (game type, players, version...) for the filters.
  The UDP socket accepts nothing but those replies.
* the list is still addresses only; the game then pings the servers directly over UDP, as it always did.
"""
import re
import hashlib
import hmac
import logging
import secrets
import socket
import threading
import time

from . import nat as N
from . import packets as P
from .registry import Registry, RegistryError

log = logging.getLogger("orbz_server.master")


class UdpVerifier(threading.Thread):
    def __init__(self, registry, lock, sock, loopback_as="", clock=time.monotonic, nat=None):
        super().__init__(name="orbz-udp-verifier", daemon=True)
        self.reg, self.lock, self.sock, self.clock = registry, lock, sock, clock
        self.nat = nat
        self.loopback_as = loopback_as
        self._halt = threading.Event()
        self.stats = {"info_ok": 0, "info_rejected": 0, "dropped": 0}
        self._warned = {}
        sock.settimeout(0.5)

    @property
    def port(self):
        return self.sock.getsockname()[1]

    def canon(self, addr):
        if self.loopback_as and addr[0].startswith("127."):
            return (self.loopback_as, addr[1])
        return addr

    def request_info(self, addr, key):
        try:
            self.sock.sendto(P.header(P.INFO_REQUEST, 0, key), addr)
        except OSError as exc:
            log.warning("could not send details request to %s:%d: %s", addr[0], addr[1], exc)

    def send(self, data, addr):
        try:
            self.sock.sendto(data, addr)
        except OSError as exc:
            log.debug("could not send to %s:%d: %s", addr[0], addr[1], exc)

    def stop(self):
        self._halt.set()

    def run(self):
        last_house = 0.0
        while not self._halt.is_set():
            try:
                data, addr = self.sock.recvfrom(2048)
            except socket.timeout:
                data = None
            except OSError as exc:
                if self._halt.is_set():
                    break
                log.debug("udp error (ignored): %s", exc)
                data = None
            if data is not None:
                try:
                    self.handle(data, addr)
                except P.PacketError as exc:
                    self.stats["dropped"] += 1
                    log.debug("malformed datagram from %s: %s", addr, exc)
                except Exception:
                    log.exception("error handling datagram from %s", addr)
            now = self.clock()
            if now - last_house >= 1.0:
                last_house = now
                self.housekeeping(now)
        try:
            self.sock.close()
        except OSError:
            pass

    def handle(self, data, addr):
        if len(addr) != 2 or ":" in addr[0]:
            self.stats["dropped"] += 1
            return
        ptype, flags, key, r = P.parse_header(data)
        if self.nat is not None and ptype in (N.NAT_BIND, N.NAT_RELAY):
            addr = self.canon(addr)
            now = self.clock()
            with self.lock:
                if ptype == N.NAT_BIND:
                    reply = self.nat.on_bind(key, r, addr, now)
                    if reply:
                        self.send(reply, addr)
                else:
                    self.nat.on_relay(key, data, r, addr, now, self.send)
            return
        if ptype in (P.PING_RESPONSE, P.GAME_INFO_RESPONSE):
            addr = self.canon(addr)
            which = "ping" if ptype == P.PING_RESPONSE else "game"
            parsed = P.parse_ping_response(r) if which == "ping" else P.parse_game_info_response(r)
            with self.lock:
                self.reg.extra_response(addr, key, which, parsed, self.clock())
            return
        if ptype != P.INFO_RESPONSE:
            # everything else is client<->game-server traffic or noise; the master takes no requests over UDP
            self.stats["dropped"] += 1
            now = self.clock()
            if now - self._warned.get(addr[0], -999) > 60:
                self._warned[addr[0]] = now
                log.warning("ignored UDP packet type %d from %s:%d (the master only accepts details replies and NAT "
                            "bind/relay packets; clients must use HTTPS)", ptype, addr[0], addr[1])
            return
        info = P.parse_info_response(r)
        addr = self.canon(addr)
        with self.lock:
            ok = self.reg.info_response(addr, key, info, self.clock())
        if ok:
            # also ask for the name, mission and free text a browser shows (the same key proves the answer is ours)
            with self.lock:
                e = self.reg.entries.get(addr)
                if e is not None:
                    e.ping_key = key
                    e.ping_sent = self.clock()
            self.send(P.header(P.PING_REQUEST, 0, key), addr)
            self.send(P.header(P.GAME_INFO_REQUEST, 0, key), addr)
            self.stats["info_ok"] += 1
            log.info("listed %s:%d  %s/%s  %d/%d players", addr[0], addr[1], info.game_type, info.mission_type,
                     info.players, info.max_players)
        else:
            self.stats["info_rejected"] += 1
            log.warning("details from %s:%d rejected (no matching request, wrong key, or game type %r not allowed)",
                        addr[0], addr[1], info.game_type)

    def housekeeping(self, now=None):
        now = self.clock() if now is None else now
        with self.lock:
            retries = self.reg.due_retries(now)
            dropped, self.reg.dropped = list(self.reg.dropped), []
            gone = self.reg.expire(now)
        if self.nat is not None:
            with self.lock:
                self.nat.housekeeping(now)
        for addr, key in retries:
            self.request_info(addr, key)
        for a in dropped:
            log.warning("%s:%d announced itself but never answered the details request - is its game port reachable "
                        "from here over UDP?", a[0], a[1])
        if gone:
            log.info("expired %d server(s)", gone)


def open_udp_socket(host, port):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind((host, port))
    return s


def lan_address():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        s.connect(("192.0.2.1", 9))
        return s.getsockname()[0]
    except OSError:
        return None
    finally:
        s.close()


def clean_name(name):
    return "".join(c for c in str(name) if c.isprintable() and c not in "^~")[:32]


class MasterService:
    """Verbs on /v2/master (all need a login session)."""

    def __init__(self, cfg, registry, lock, verifier, throttle, clock=time.monotonic, nat=None, ticket_secret=None,
                 rank_of=None, wall=time.time, on_join=None):
        self.cfg, self.reg, self.lock, self.verifier, self.th, self.clock = cfg, registry, lock, verifier, throttle, clock
        self.nat = nat
        self.ticket_secret = ticket_secret or secrets.token_bytes(32)
        self.rank_of = rank_of or (lambda pid, now: 0)
        self.wall = wall
        self.on_join = on_join or (lambda host, player, now: None)    # the rank service keeps who joined whom
        self.last_verb = ""

    @staticmethod
    def _int(s, default, lo, hi):
        s = s.strip()
        if s == "":
            return default
        try:
            v = int(s)
        except ValueError:
            raise ValueError("number expected")
        if not lo <= v <= hi:
            raise ValueError("out of range")
        return v

    def handle(self, query, ctx):
        f = query.split("^")
        verb = f.pop(0).strip().lower()
        self.last_verb = verb
        if ctx.session is None:
            return "0^8"
        fn = {"types": self.v_types, "list": self.v_list, "heartbeat": self.v_heartbeat,
              "unlist": self.v_unlist, "listed": self.v_listed, "listi": self.v_listi,
              "natinfo": self.v_natinfo, "punch": self.v_punch, "vouch": self.v_vouch, "ticketkey": self.v_ticketkey}.get(verb)
        if fn is None:
            return "0^-1"
        try:
            return fn(f, ctx)
        except ValueError:
            return "0^2"

    def _canon(self, ip):
        if self.cfg.loopback_as and ip.startswith("127."):
            return self.cfg.loopback_as
        return ip

    def _rate(self, ctx, kind, limit):
        acct = "a%d" % ctx.session.player_id
        if self.th.limited(kind, acct, limit, 60, ctx.now):
            return False
        self.th.hit(kind, acct, ctx.now)
        return True

    def v_types(self, f, ctx):
        if not self._rate(ctx, "mlist", self.cfg.list_per_account_per_min):
            return "0^9"
        with self.lock:
            gts, mts = self.reg.game_types()
        return "^".join(["1", str(len(gts))] + gts + [str(len(mts))] + mts)

    def _list_query(self, f):
        g = lambda i: f[i] if i < len(f) else ""
        return P.ListQuery(
            game_type=g(0).strip()[:64], mission_type=g(1).strip()[:64],
            min_players=self._int(g(2), 0, 0, 255), max_players=self._int(g(3), 255, 0, 255),
            region_mask=self._int(g(4), 0, 0, 0xFFFFFFFF), version=self._int(g(5), 0, 0, 0xFFFFFFFF),
            filter_flags=self._int(g(6), 0, 0, 255), max_bots=self._int(g(7), 255, 0, 255),
            min_cpu=self._int(g(8), 0, 0, 0xFFFF),
            buddies=[self._int(b, 0, 0, 0xFFFFFFFF) for b in g(9).split(",") if b.strip()][:64])

    def v_list(self, f, ctx):
        """list^gameType^missionType^minPlayers^maxPlayers^regionMask^version^filterFlags^maxBots^minCpu^buddies(,)
        -> 1^count^(ip^port)*count"""
        q = self._list_query(f)
        if not self._rate(ctx, "mlist", self.cfg.list_per_account_per_min):
            return "0^9"
        with self.lock:
            hits = self.reg.query(q)[:self.cfg.max_list]
        out = ["1", str(len(hits))]
        for ip, port in hits:
            out += [ip, str(port)]
        return "^".join(out)

    @staticmethod
    def _nonce(f, i):
        """-> None (absent), or the u64 nonce; ValueError when malformed"""
        s = f[i].strip() if i < len(f) else ""
        if s == "":
            return None
        if len(s) > 16:
            raise ValueError("bad nonce")
        v = int(s, 16)
        if v <= 0:
            raise ValueError("bad nonce")
        return v

    def v_heartbeat(self, f, ctx):
        """heartbeat^port[^nonce] -> 1.  The server is listed once it answers the UDP details request.
        With a nonce (the host bound its game socket at the master over UDP, see nat.py) the host is listed under the
        address the master saw that socket at, which is what a client behind another router has to punch towards."""
        port = self._int(f[0] if f else "", 0, 1, 65535)
        nonce = self._nonce(f, 1)
        if port == 0 or ":" in ctx.ip:
            return "0^2"
        if not self._rate(ctx, "mbeat", 30):
            return "0^9"
        pid = ctx.session.player_id
        now = self.clock()
        with self.lock:
            if nonce is not None:
                if self.nat is None:
                    return "0^2"
                addr = self.nat.mapping(nonce, self._canon(ctx.ip), now)
                if addr is None:
                    return "0^4"                      # not bound (yet): the host retries after sending its bind
                # the router gave the socket a new mapping: forget the old entry of this host
                # ... and the entry an earlier plain heartbeat (before the mapping was known) made for the same game
                plain = (self._canon(ctx.ip), port)
                for a, e in list(self.reg.entries.items()):
                    if e.owner == pid and a != addr and (e.nonce == nonce or (a == plain and e.nonce is None)):
                        del self.reg.entries[a]
            else:
                addr = (self._canon(ctx.ip), port)
            try:
                key = self.reg.heartbeat(addr, now, pid)
            except RegistryError as exc:
                log.warning("heartbeat for %s:%d from account %d refused: %s", addr[0], addr[1], pid, exc)
                return "0^3"
            e = self.reg.entries.get(addr)
            if e is not None and nonce is not None:
                e.nonce = nonce
        if key is not None:
            log.info("heartbeat from %s:%d (account %d) - asking it for details", addr[0], addr[1], pid)
            self.verifier.request_info(addr, key)
        return "1"

    def _own_entry(self, f, ctx):
        port = self._int(f[0] if f else "", 0, 1, 65535)
        nonce = self._nonce(f, 1)
        if nonce is not None:
            return self.reg.by_nonce(ctx.session.player_id, nonce)
        e = self.reg.entries.get((self._canon(ctx.ip), port))
        return e if e is not None and e.owner == ctx.session.player_id else None

    def v_unlist(self, f, ctx):
        with self.lock:
            e = self._own_entry(f, ctx)
            if e is None:
                return "0^1"
            del self.reg.entries[e.addr]
            if e.nonce is not None:
                plain = self.reg.entries.get((self._canon(ctx.ip), self._int(f[0] if f else "", 0, 1, 65535)))
                if plain is not None and plain.owner == ctx.session.player_id and plain.nonce is None:
                    del self.reg.entries[plain.addr]
            return "1"

    def v_listed(self, f, ctx):
        """listed^port[^nonce] -> 1^0|1  (has the verification finished?)"""
        with self.lock:
            e = self._own_entry(f, ctx)
            if e is None:
                return "0^1"
            return "1^%d" % (1 if e.info is not None else 0)

    @staticmethod
    def _field(s):
        return "".join(" " if (c == "^" or ord(c) < 32) else c for c in str(s))[:200]

    def v_listi(self, f, ctx):
        """listi^<same arguments as list> -> 1^count^(ip^port^nat^name^version^gameType^missionType^missionName^status^
        players^maxPlayers^bots^cpu^rttMs^info)*count.  What a browser shows, as the master last verified it, for the
        games it cannot ping itself (behind a router, a direct UDP ping gets no answer)."""
        q = self._list_query(f)
        if not self._rate(ctx, "mlist", self.cfg.list_per_account_per_min):
            return "0^9"
        with self.lock:
            hits = self.reg.query_entries(q)[:self.cfg.max_list]
        out = ["1", str(len(hits))]
        for e in hits:
            x, i = e.extra, e.info
            out += [e.addr[0], str(e.addr[1]), "1" if e.nonce is not None else "0",
                    self._field(x.get("name", "")), self._field(x.get("version_string", "")),
                    self._field(i.game_type), self._field(i.mission_type), self._field(x.get("mission_name", "")),
                    str(i.status), str(i.players), str(i.max_players), str(i.bots), str(i.cpu), str(e.rtt_ms),
                    self._field(x.get("info", ""))]
        # after the entries (older clients stop reading there): "k" and then each game's host key (hex, or empty), so a
        # browser that also finds the game on the LAN, or under another address, can tell it is the same game
        if hits:
            out.append("k")
        out += [str(e.extra.get("host_key", "")) if re.fullmatch(r"[0-9a-f]{64}", str(e.extra.get("host_key", ""))) else "" for e in hits]
        return "^".join(out)

    def v_natinfo(self, f, ctx):
        """natinfo -> 1^udpPort^yourAddress : where to send NAT binds, and the public address the master sees."""
        if self.nat is None:
            return "0^1"
        return "1^%d^%s" % (self.cfg.udp_public_port or self.verifier.port, self._canon(ctx.ip))

    def v_punch(self, f, ctx):
        """punch^ip^port^clientNonce -> 1^token^hostIp^hostPort^relayOffered^hostKey
        (hostKey: the host's 64-hex-digit public key for the encrypted game connection, which it announced in its game-info
        answer; empty for a host that has none)
        The client has bound its UDP socket (nonce) and wants into the listed game at ip:port.  The host is told, over
        UDP, to punch towards the client's mapping; the client gets the token and the host's mapping."""
        if self.nat is None:
            return "0^1"
        if len(f) < 3:
            return "0^2"
        ip = f[0].strip()
        port = self._int(f[1], 0, 1, 65535)
        nonce = self._nonce(f, 2)
        if port == 0 or nonce is None or ip.count(".") != 3:
            return "0^2"
        if not self._rate(ctx, "punch", self.cfg.punch_per_account_per_min):
            return "0^9"
        now = self.clock()
        with self.lock:
            e = self.reg.entries.get((ip, port))
            if e is None or e.info is None:
                return "0^1"                           # not a listed game
            client = self.nat.mapping(nonce, self._canon(ctx.ip), now)
            if client is None:
                return "0^4"                           # bind first (and keep the socket the one that sent it)
            try:
                s = self.nat.new_session(e.addr, client, e.owner, ctx.session.player_id, now)
            except N.NatError as exc:
                return "0^%d" % exc.code
            self.verifier.send(self.nat.punch_packet(s), e.addr)
        log.info("punch: account %d -> %s:%d", ctx.session.player_id, e.addr[0], e.addr[1])
        self.on_join(e.owner, ctx.session.player_id, ctx.now)
        key = e.extra.get("host_key", "")
        ticket = self.make_ticket(self.ticket_key(e.owner, e.addr), s.token, ctx.session.player_id,
                                  self.rank_of(ctx.session.player_id, ctx.now), ctx.session.name)
        return "1^%016x^%s^%d^%d^%s^%s" % (s.token, e.addr[0], e.addr[1], 1 if self.cfg.nat_relay else 0, key, ticket)

    # ------------------------------------------------------------------ join tickets
    # A host has to know who a joining client is, and the client's own word is no proof.  The master knows (it
    # logged the player in), so it signs a ticket - session token, account id, rank, name, expiry - with a key it
    # gave only to the host of that listing (`ticketkey`).  The client hands the ticket to the host in its hello; the
    # host checks the signature.  Nobody else can make a ticket for that host, and a ticket is good for one session.
    def ticket_key(self, owner, addr):
        return hmac.new(self.ticket_secret, ("orbz-ticket-key|%d|%s|%d" % (owner, addr[0], addr[1])).encode(),
                        hashlib.sha256).digest()

    def make_ticket(self, key, token, pid, rank, name):
        """-> 'expiry.id.rank.nameHex.macHex' (no '^'), the MAC covering the NAT session token as well"""
        exp = int(self.wall()) + self.cfg.ticket_ttl
        nm = clean_name(name).encode("utf-8").hex()
        body = "%d.%d.%d.%s" % (exp, pid, rank, nm)
        mac = hmac.new(key, ("orbz-ticket-v1|%016x|%s" % (token, body)).encode(), hashlib.sha256).hexdigest()
        return body + "." + mac

    def v_vouch(self, f, ctx):
        """vouch^hostKeyHex  or  vouch^ip^port -> 1^ticket^hostKeyHex : for a player who reaches a listed game directly (it is on the same
        network, so no path is brokered). The game is named by the host's key (what a LAN search learns from the host itself) or by the
        address the master lists it under. The master records the join like a punch does and signs a ticket the host accepts on a direct
        connection (session token 0; a brokered path always has a real one, so the two are not interchangeable).
        Refusals as for punch: 1 not a listed game, 2 malformed, 9 too many."""
        first = f[0].strip().lower() if f else ""
        by_key = re.fullmatch(r"[0-9a-f]{64}", first) is not None
        if by_key:
            ip, port = "", 0
        else:
            ip = first
            port = self._int(f[1] if len(f) > 1 else "", 0, 1, 65535)
            if port == 0 or ip.count(".") != 3:
                return "0^2"
        if not self._rate(ctx, "punch", self.cfg.punch_per_account_per_min):
            return "0^9"
        with self.lock:
            if by_key:
                hits = [e for e in self.reg.entries.values() if e.info is not None and e.extra.get("host_key") == first]
                e = max(hits, key=lambda x: x.last_heartbeat) if hits else None
            else:
                e = self.reg.entries.get((ip, port))
            if e is None or e.info is None:
                return "0^1"
            owner, addr, key = e.owner, e.addr, e.extra.get("host_key", "")
        self.on_join(owner, ctx.session.player_id, ctx.now)
        ticket = self.make_ticket(self.ticket_key(owner, addr), 0, ctx.session.player_id,
                                  self.rank_of(ctx.session.player_id, ctx.now), ctx.session.name)
        log.info("vouch: account %d -> %s:%d", ctx.session.player_id, addr[0], addr[1])
        return "1^%s^%s" % (ticket, key)

    def v_ticketkey(self, f, ctx):
        """ticketkey^port[^nonce] -> 1^keyHex^masterUnixTime : the key the host verifies join tickets with (its own listing only),
        and the master's clock, which the tickets' expiry is in"""
        if not self._rate(ctx, "mkey", 30):
            return "0^9"
        with self.lock:
            e = self._own_entry(f, ctx)
            if e is None:
                return "0^1"
            # the master's own clock rides along: a host checks a ticket's expiry against it, so a host whose clock is
            # wrong still accepts the joins the master brokers
            return "1^%s^%d" % (self.ticket_key(e.owner, e.addr).hex(), int(self.wall()))
