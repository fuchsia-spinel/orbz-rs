"""Server registry: who is listening, what they told us, and who matches a query."""
import random
from . import packets as P


class RegistryError(Exception):
    pass


class Entry:
    __slots__ = ("addr", "owner", "info", "first_seen", "last_heartbeat", "last_info", "pending_key", "pending_sent", "tries",
                 "nonce", "extra", "rtt_ms", "ping_key", "ping_sent")

    def __init__(self, addr, now, owner=0):
        self.addr = addr                # (ip, port)
        self.owner = owner              # player id of the logged-in account that registered it
        self.info = None                # ServerInfo once a verified type-12 reply has arrived
        self.first_seen = now
        self.last_heartbeat = now
        self.last_info = 0.0
        self.pending_key = None
        self.pending_sent = 0.0
        self.tries = 0
        self.nonce = None               # NAT bind nonce of a host that registered by its mapping (nat.py)
        self.extra = {}                 # name / mission name / free text, from the ping and game-info answers
        self.rtt_ms = 0                 # master <-> host round trip of the details exchange
        self.ping_key = None
        self.ping_sent = 0.0


class Registry:
    def __init__(self, timeout=600.0, info_refresh=5.0, max_per_ip=8, max_per_owner=3, max_total=5000, game_types=None,
                 info_retry=3.0, info_tries=3, min_heartbeat_gap=2.0, rng=None):
        self.timeout = timeout                  # forget a server this long after its last heartbeat
        self.info_refresh = info_refresh        # re-ask for details at most this often
        self.max_per_ip = max_per_ip
        self.max_per_owner = max_per_owner
        self.max_total = max_total
        self.allowed_game_types = {g.lower() for g in game_types} if game_types else None
        self.info_retry = info_retry
        self.info_tries = info_tries
        self.min_heartbeat_gap = min_heartbeat_gap
        self.rng = rng or random.SystemRandom()
        self.entries = {}
        self.dropped = []               # addresses given up on (never answered); drained by the caller

    # ------------------------------------------------------------- servers -> master
    def heartbeat(self, addr, now, owner=0):
        """Returns a key to put in a type-10 info request, or None when no request is needed.
        Raises RegistryError when the registration is refused."""
        e = self.entries.get(addr)
        if e is None:
            if len(self.entries) >= self.max_total:
                raise RegistryError("registry full")
            if sum(1 for a in self.entries if a[0] == addr[0]) >= self.max_per_ip:
                raise RegistryError("too many servers on this address")
            if owner and sum(1 for x in self.entries.values() if x.owner == owner) >= self.max_per_owner:
                raise RegistryError("too many servers for this account")
            e = self.entries[addr] = Entry(addr, now, owner)
        else:
            if owner and e.owner and e.owner != owner:
                raise RegistryError("address is registered by another account")
            e.owner = owner or e.owner
            if now - e.last_heartbeat < self.min_heartbeat_gap:
                return None                      # flood protection
            e.last_heartbeat = now
        if e.info is not None and now - e.last_info < self.info_refresh:
            return None
        if e.pending_key is not None and now - e.pending_sent < self.info_retry:
            return None
        return self._new_request(e, now)

    def remove(self, addr, owner):
        e = self.entries.get(addr)
        if e is not None and (not owner or e.owner == owner):
            del self.entries[addr]
            return True
        return False

    def _new_request(self, e, now):
        e.pending_key = self.rng.getrandbits(32)
        e.pending_sent = now
        e.tries = 1
        return e.pending_key

    def info_response(self, addr, key, info, now):
        """Accept details only when the sender echoes the key we sent to that address (proves the
        heartbeat was not spoofed).  Returns True if the entry is now (or still) listed."""
        e = self.entries.get(addr)
        if e is None or e.pending_key is None or key != e.pending_key:
            return False
        e.pending_key = None
        if self.allowed_game_types is not None and info.game_type.lower() not in self.allowed_game_types:
            del self.entries[addr]
            return False
        e.info = info
        e.last_info = now
        return True

    def due_retries(self, now):
        """(addr, key) for unanswered info requests that should be sent again."""
        out = []
        for a, e in list(self.entries.items()):
            if e.pending_key is None or now - e.pending_sent < self.info_retry:
                continue
            if e.tries >= self.info_tries:
                if e.info is None:
                    del self.entries[a]          # never answered: not a reachable game server
                    self.dropped.append(a)
                else:
                    e.pending_key = None
                continue
            e.tries += 1
            e.pending_sent = now
            out.append((a, e.pending_key))
        return out

    def expire(self, now):
        dead = [a for a, e in self.entries.items() if now - e.last_heartbeat > self.timeout]
        for a in dead:
            del self.entries[a]
        return len(dead)

    # ------------------------------------------------------------- clients -> master
    def listed(self):
        return [e for e in self.entries.values() if e.info is not None]

    def game_types(self):
        gts, mts = [], []
        for e in self.listed():
            if e.info.game_type and e.info.game_type not in gts:
                gts.append(e.info.game_type)
            if e.info.mission_type and e.info.mission_type not in mts:
                mts.append(e.info.mission_type)
        return sorted(gts), sorted(mts)

    @staticmethod
    def matches(info, q):
        if q.game_type and q.game_type.lower() not in ("any", "") and info.game_type.lower() != q.game_type.lower():
            return False
        if q.mission_type and q.mission_type.lower() not in ("any", "") and info.mission_type.lower() != q.mission_type.lower():
            return False
        if info.players < q.min_players or info.players > q.max_players:
            return False
        if info.bots > q.max_bots:
            return False
        if q.region_mask and not (info.region_mask & q.region_mask):
            return False
        if q.min_cpu and info.cpu < q.min_cpu:
            return False
        if (q.filter_flags & P.FILTER_CURRENT_VERSION) and info.version != q.version:
            return False
        if (q.filter_flags & P.FLAG_DEDICATED) and not info.dedicated:
            return False
        if (q.filter_flags & P.FLAG_PASSWORDED) and info.passworded:
            return False
        if q.buddies and not (set(q.buddies) & set(info.guids)):
            return False
        return True

    def query_entries(self, q):
        """Like `query`, but the entries themselves (for the verbose list)."""
        hits = [e for e in self.listed() if self.matches(e.info, q)]
        return sorted(hits, key=lambda e: (tuple(int(x) for x in e.addr[0].split(".")), e.addr[1]))

    def by_nonce(self, owner, nonce):
        for e in self.entries.values():
            if e.nonce is not None and e.nonce == nonce and e.owner == owner:
                return e
        return None

    def extra_response(self, addr, key, which, data, now):
        """Accept the ping (14->16) or game-info (18->20) answer of a listed server; the key must be the one we sent."""
        e = self.entries.get(addr)
        if e is None or e.ping_key is None or key != e.ping_key:
            return False
        if which == "ping":
            ver, cur, old, name = data
            e.extra["version_string"] = ver
            e.extra["name"] = name
            e.extra["protocol"] = cur
            e.rtt_ms = max(0, min(9999, int((now - e.ping_sent) * 1000)))
        else:
            e.extra.update(data)
            # One game is one host key (the host's long-term key for encrypted game connections). A host that listed itself
            # before under another address (a restarted game gets a new router mapping; a crashed one never sent `unlist`)
            # must not stay listed beside the new entry until it times out: the newest verified entry wins.
            hk = data.get("host_key")
            if hk:
                for a, o in list(self.entries.items()):
                    if a != addr and o.owner == e.owner and o.extra.get("host_key") == hk:
                        del self.entries[a]
        return True

    def query(self, q):
        """Matching servers, in a stable order so a client can re-request single packets by index."""
        hits = [e.addr for e in self.listed() if self.matches(e.info, q)]
        return sorted(hits, key=lambda a: (tuple(int(x) for x in a[0].split(".")), a[1]))
