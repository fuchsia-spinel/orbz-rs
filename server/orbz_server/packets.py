"""Wire formats of the Torque master-server protocol as used by orbz.exe.

Every datagram starts with a header:   U8 type, U8 flags, U32 key      (little endian;
key = (session << 16) | (key & 0xFFFF), always echoed back verbatim by the answering side).
Strings are "C strings": U8 length followed by that many bytes, no terminator.
"""
import struct

GAME_TYPES_REQUEST = 2
GAME_TYPES_RESPONSE = 4
LIST_REQUEST = 6
LIST_RESPONSE = 8
INFO_REQUEST = 10        # master -> game server ("GameMasterInfoRequest")
INFO_RESPONSE = 12       # game server -> master
PING_REQUEST = 14
PING_RESPONSE = 16
GAME_INFO_REQUEST = 18
GAME_INFO_RESPONSE = 20
HEARTBEAT = 22           # game server -> master

PROTOCOL_VERSION = 0xD2  # value returned by the engine's version function (0x5342f0)

# filter / status bits
FLAG_DEDICATED = 0x01
FLAG_PASSWORDED = 0x02   # in a server's status byte; as a query flag it means "hide passworded servers"
FILTER_CURRENT_VERSION = 0x80

FIRST_PACKET = 0xFF      # "send me everything" in a list request
SERVERS_PER_PACKET = 100


class PacketError(ValueError):
    pass


class Reader:
    def __init__(self, data, pos=0):
        self.data = data
        self.pos = pos

    def _take(self, n):
        if self.pos + n > len(self.data):
            raise PacketError("short packet")
        b = self.data[self.pos:self.pos + n]
        self.pos += n
        return b

    def u8(self):
        return self._take(1)[0]

    def u16(self):
        return struct.unpack("<H", self._take(2))[0]

    def u32(self):
        return struct.unpack("<I", self._take(4))[0]

    def u64(self):
        return struct.unpack("<Q", self._take(8))[0]

    def cstr(self):
        n = self.u8()
        return self._take(n).decode("latin-1")

    def lstr(self):
        n = self.u16()
        return self._take(n).decode("latin-1")


def cstr(s):
    b = s.encode("latin-1", "replace")[:255]
    return bytes([len(b)]) + b


def header(ptype, flags, key):
    return struct.pack("<BBI", ptype, flags & 0xFF, key & 0xFFFFFFFF)


def parse_header(data):
    """-> (type, flags, key, reader positioned after the header)"""
    if len(data) < 6:
        raise PacketError("short header")
    ptype, flags, key = struct.unpack_from("<BBI", data, 0)
    return ptype, flags, key, Reader(data, 6)


# ------------------------------------------------------------------ list request / response
class ListQuery:
    def __init__(self, packet_index=FIRST_PACKET, game_type="", mission_type="", min_players=0, max_players=255,
                 region_mask=0, version=0, filter_flags=0, max_bots=255, min_cpu=0, buddies=()):
        self.packet_index = packet_index
        self.game_type = game_type
        self.mission_type = mission_type
        self.min_players = min_players
        self.max_players = max_players
        self.region_mask = region_mask
        self.version = version
        self.filter_flags = filter_flags
        self.max_bots = max_bots
        self.min_cpu = min_cpu
        self.buddies = list(buddies)

    def pack(self, flags=0, key=0):
        out = header(LIST_REQUEST, flags, key) + bytes([self.packet_index]) + cstr(self.game_type) + cstr(self.mission_type)
        out += struct.pack("<BBIIBBHB", self.min_players, self.max_players, self.region_mask, self.version,
                           self.filter_flags, self.max_bots, self.min_cpu, len(self.buddies))
        out += b"".join(struct.pack("<I", b) for b in self.buddies)
        return out


def parse_list_request(r):
    q = ListQuery()
    q.packet_index = r.u8()
    q.game_type = r.cstr()
    q.mission_type = r.cstr()
    q.min_players = r.u8()
    q.max_players = r.u8()
    q.region_mask = r.u32()
    q.version = r.u32()
    q.filter_flags = r.u8()
    q.max_bots = r.u8()
    q.min_cpu = r.u16()
    n = r.u8()
    q.buddies = [r.u32() for _ in range(n)]
    return q


def build_list_response(flags, key, index, total, addrs):
    """addrs: [(ip_string, port)] for this packet."""
    out = header(LIST_RESPONSE, flags, key) + struct.pack("<BBH", index, total, len(addrs))
    for ip, port in addrs:
        out += bytes(int(x) for x in ip.split(".")) + struct.pack("<H", port)
    return out


def parse_list_response(data):
    ptype, flags, key, r = parse_header(data)
    if ptype != LIST_RESPONSE:
        raise PacketError("not a list response")
    index, total, count = r.u8(), r.u8(), r.u16()
    addrs = []
    for _ in range(count):
        ip = ".".join(str(r.u8()) for _ in range(4))
        addrs.append((ip, r.u16()))
    return flags, key, index, total, addrs


# ------------------------------------------------------------------ game types
def build_game_types_response(flags, key, game_types, mission_types):
    out = header(GAME_TYPES_RESPONSE, flags, key)
    gt = list(game_types)[:255]
    mt = list(mission_types)[:255]
    out += bytes([len(gt)]) + b"".join(cstr(s) for s in gt)
    out += bytes([len(mt)]) + b"".join(cstr(s) for s in mt)
    return out


def parse_game_types_response(data):
    ptype, flags, key, r = parse_header(data)
    if ptype != GAME_TYPES_RESPONSE:
        raise PacketError("not a game types response")
    gt = [r.cstr() for _ in range(r.u8())]
    mt = [r.cstr() for _ in range(r.u8())]
    return flags, key, gt, mt


# ------------------------------------------------------------------ server info (type 12)
class ServerInfo:
    def __init__(self, game_type="", mission_type="", max_players=0, region_mask=0, version=PROTOCOL_VERSION,
                 status=0, bots=0, cpu=0, players=0, guids=()):
        self.game_type = game_type
        self.mission_type = mission_type
        self.max_players = max_players
        self.region_mask = region_mask
        self.version = version
        self.status = status
        self.bots = bots
        self.cpu = cpu
        self.players = players
        self.guids = list(guids)

    @property
    def dedicated(self):
        return bool(self.status & FLAG_DEDICATED)

    @property
    def passworded(self):
        return bool(self.status & FLAG_PASSWORDED)

    def pack(self, flags=0, key=0):
        out = header(INFO_RESPONSE, flags, key) + cstr(self.game_type) + cstr(self.mission_type)
        out += struct.pack("<BIIBBIB", self.max_players, self.region_mask, self.version, self.status,
                           self.bots, self.cpu, self.players)
        guids = (self.guids + [0] * self.players)[:self.players]
        out += b"".join(struct.pack("<I", g) for g in guids)
        return out


def parse_ping_response(r):
    """-> (version string, protocol, oldest protocol, server name)"""
    ver = r.cstr()
    cur = r.u32()
    old = r.u32()
    name = r.cstr()
    return ver, cur, old, name


def parse_game_info_response(r):
    """-> dict(game_type, mission_type, mission_name, status, players, max_players, bots, cpu, info)"""
    d = {"game_type": r.cstr(), "mission_type": r.cstr()}
    d["mission_name"] = r.lstr()
    d["status"], d["players"], d["max_players"], d["bots"] = r.u8(), r.u8(), r.u8(), r.u8()
    d["cpu"] = r.u16()
    d["info"] = r.lstr()
    # a host that takes encrypted game connections appends its public key: b"K" + 32 bytes
    if len(r.data) - r.pos >= 33 and r.data[r.pos] == 0x4B:
        d["host_key"] = r.data[r.pos + 1:r.pos + 33].hex()
    return d


def parse_info_response(r):
    i = ServerInfo()
    i.game_type = r.cstr()
    i.mission_type = r.cstr()
    i.max_players = r.u8()
    i.region_mask = r.u32()
    i.version = r.u32()
    i.status = r.u8()
    i.bots = r.u8()
    i.cpu = r.u32()
    i.players = r.u8()
    i.guids = [r.u32() for _ in range(i.players)]
    return i
