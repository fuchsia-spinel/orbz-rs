"""NAT traversal broker: lets a game be hosted from behind a home router, with no port forwarding.

The master already knows every host (they sign in over HTTPS and send heartbeats).  This module adds what a NAT needs:

* **Learning the outside address.**  A host (or a joining client) sends `NAT_BIND` from the UDP socket it will use for
  the game to the master's UDP port, carrying a random 64-bit nonce.  The master answers `NAT_BOUND` with the address
  and port it saw, which is the NAT's mapping for that socket, and remembers nonce -> mapping.  The nonce is a secret
  between that player and the master; the HTTPS requests (which carry the login) later refer to the mapping by it, so
  nobody can claim somebody else's UDP address, and a mapping only counts for the account that connects from the same
  public IP address.
* **Brokering a join.**  The client asks over HTTPS (`punch^ip^port^nonce`).  The master picks a session token, tells the
  host *over UDP, through the hole the host keeps open to the master* (`NAT_PUNCH`: token + the client's mapping), and
  answers the client with the token and the host's mapping.  Both sides then send `NAT_HELLO` packets to each other's
  mapping at the same time; each side's outgoing packet makes its router accept the other's.  That is UDP hole punching.
* **Relay fallback.**  Some routers (symmetric NAT, strict firewalls) defeat punching.  Both sides can then send
  `NAT_RELAY` packets (token + payload) to the master, which forwards them to the other side.  The master accepts a
  relay packet only from the exact mapping that was bound for that session, caps size and rate per session, and the
  session ends after it has been idle for a minute.  Relay costs the master bandwidth, so it can be switched off
  (`nat_relay: false`) or limited (`nat_relay_kbps`).

The master only ever forwards packets between the two parties of a session it brokered itself (login required).
"""
import logging
import secrets
import struct
import time

from . import packets as P

log = logging.getLogger("orbz_server.nat")

NAT_BIND = 30
NAT_BOUND = 31
NAT_PUNCH = 32
NAT_HELLO = 33          # between the two players, never seen by the master
NAT_RELAY = 34

MAX_RELAY_PACKET = 1400


class NatError(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Session:
    __slots__ = ("token", "host", "client", "host_acct", "client_acct", "created", "last_relay", "bucket", "bucket_t",
                 "relayed", "relay_bytes", "relay_seen")

    def __init__(self, token, host, client, host_acct, client_acct, now):
        self.token = token
        self.host, self.client = host, client              # (ip, port) mappings
        self.host_acct, self.client_acct = host_acct, client_acct
        self.created = now
        self.last_relay = 0.0
        self.bucket = 0.0
        self.bucket_t = now
        self.relayed = 0
        self.relay_bytes = 0
        self.relay_seen = set()                            # which sides have sent a relay packet


class NatBroker:
    def __init__(self, cfg, clock=time.monotonic):
        self.cfg = cfg
        self.clock = clock
        self.binds = {}                 # nonce -> (addr, time)
        self.sessions = {}              # token -> Session
        self.rate = {}                  # ip -> (window start, count)
        self.stats = {"binds": 0, "punches": 0, "relayed_packets": 0, "relay_dropped": 0, "bind_dropped": 0}

    # ------------------------------------------------------------------ UDP side
    def _bind_allowed(self, ip, now):
        w = self.rate.get(ip)
        if w is None or now - w[0] >= 1.0:
            w = (now, 0)
        w = (w[0], w[1] + 1)
        self.rate[ip] = w
        if len(self.rate) > 20000:
            self.rate = {k: v for k, v in self.rate.items() if now - v[0] < 1.0}
        return w[1] <= self.cfg.nat_binds_per_ip_per_sec

    def on_bind(self, key, r, addr, now):
        """-> reply datagram or None"""
        nonce = r.u64()
        if not self._bind_allowed(addr[0], now):
            self.stats["bind_dropped"] += 1
            return None
        if nonce not in self.binds and len(self.binds) >= self.cfg.nat_max_binds:
            self._expire_binds(now)
            if len(self.binds) >= self.cfg.nat_max_binds:
                self.stats["bind_dropped"] += 1
                return None
        old = self.binds.get(nonce)
        if old is not None and old[0] != addr and now - old[1] < 30.0 and old[0][0] != addr[0]:
            # somebody else is replaying a nonce from another address while the owner is active: ignore
            self.stats["bind_dropped"] += 1
            return None
        self.binds[nonce] = (addr, now)
        self.stats["binds"] += 1
        return P.header(NAT_BOUND, 0, key) + struct.pack("<Q", nonce) + P.cstr(addr[0]) + struct.pack("<H", addr[1])

    def on_relay(self, key, data, r, addr, now, send):
        """A relay packet: header, u64 token, payload.  Forwards to the other side of the session."""
        if not self.cfg.nat_relay:
            return
        token = r.u64()
        s = self.sessions.get(token)
        if s is None:
            self.stats["relay_dropped"] += 1
            return
        if addr == s.host:
            other, side = s.client, "h"
        elif addr == s.client:
            other, side = s.host, "c"
        else:
            self.stats["relay_dropped"] += 1               # not one of the two bound mappings
            return
        if len(data) > MAX_RELAY_PACKET + 14:
            self.stats["relay_dropped"] += 1
            return
        # token bucket, per session, both directions together
        rate = max(1, self.cfg.nat_relay_kbps) * 128.0       # bytes per second
        s.bucket = min(rate * 2, s.bucket + (now - s.bucket_t) * rate)
        s.bucket_t = now
        if s.bucket < len(data):
            self.stats["relay_dropped"] += 1
            return
        s.bucket -= len(data)
        s.last_relay = now
        s.relay_seen.add(side)
        s.relayed += 1
        s.relay_bytes += len(data)
        self.stats["relayed_packets"] += 1
        send(data, other)

    def _expire_binds(self, now):
        ttl = self.cfg.nat_bind_ttl
        for k in [k for k, (_, t) in self.binds.items() if now - t > ttl]:
            del self.binds[k]

    def housekeeping(self, now):
        self._expire_binds(now)
        for t in [t for t, s in self.sessions.items() if self._session_dead(s, now)]:
            del self.sessions[t]

    def _session_dead(self, s, now):
        if now - s.created > self.cfg.nat_session_max_age:
            return True
        if s.last_relay:
            return now - s.last_relay > self.cfg.nat_relay_idle
        return now - s.created > self.cfg.nat_punch_window

    # ------------------------------------------------------------------ HTTPS side
    def mapping(self, nonce, ip, now):
        """The bound mapping of `nonce`, only if it belongs to the public address the HTTPS request came from."""
        b = self.binds.get(nonce)
        if b is None or now - b[1] > self.cfg.nat_bind_ttl:
            return None
        if b[0][0] != ip:
            return None
        return b[0]

    def new_session(self, host_addr, client_addr, host_acct, client_acct, now):
        if len(self.sessions) >= self.cfg.nat_max_sessions:
            self.housekeeping(now)
            if len(self.sessions) >= self.cfg.nat_max_sessions:
                raise NatError(9)
        token = secrets.randbits(64) or 1
        s = Session(token, host_addr, client_addr, host_acct, client_acct, now)
        s.bucket = max(1, self.cfg.nat_relay_kbps) * 128.0
        self.sessions[token] = s
        self.stats["punches"] += 1
        return s

    def punch_packet(self, session):
        """NAT_PUNCH for the host: token and where the client is.  Flag bit 0: the master offers a relay."""
        c = session.client
        return (P.header(NAT_PUNCH, 1 if self.cfg.nat_relay else 0, 0) + struct.pack("<Q", session.token)
                + P.cstr(c[0]) + struct.pack("<H", c[1]))
