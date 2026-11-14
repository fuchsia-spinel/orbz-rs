"""Configuration: JSON file (optional) + environment, with safe defaults.

Every key is optional except the TLS certificate/key, without which the server refuses to start.
"""
import ipaddress
import json
import os
import re
from dataclasses import dataclass, field, fields
from typing import List

_URL = re.compile(r"^https://[A-Za-z0-9.-]{1,253}(:[0-9]{1,5})?(/[A-Za-z0-9._~/%+=&?#-]*)?\Z")


@dataclass
class Config:
    # ---- network ---------------------------------------------------------
    # "auto": IPv6 and IPv4 on one socket where the machine supports it, else IPv4 only; or an address ("0.0.0.0" = IPv4 only, "::" = both)
    bind_host: str = "auto"
    https_port: int = 8443
    tls_cert: str = ""                 # PEM certificate chain (required)
    tls_key: str = ""                  # PEM private key (required)
    max_connections: int = 256
    io_timeout: float = 10.0           # per-socket read/handshake timeout, seconds
    max_body: int = 16384
    # Only set behind a TLS-terminating proxy you control; otherwise anyone can forge their address.
    trust_proxy_header: str = ""

    # ---- storage ---------------------------------------------------------
    db_path: str = "data/orbz.sqlite"

    # ---- sessions / login ------------------------------------------------
    session_ttl: int = 12 * 3600       # seconds a login token stays valid after it was last used
    session_max_age: int = 7 * 86400   # ... and never longer than this after login
    max_sessions_per_player: int = 5
    bind_session_to_ip: bool = False
    login_fails_max: int = 10
    login_fails_window: int = 900
    creates_per_ip_per_hour: int = 5
    reset_mail_interval: int = 600
    public_version_check: bool = True  # `ver` works before login (the update prompt needs it)

    # ---- ranking ---------------------------------------------------------
    stats_days: int = 30
    elo_start: int = 1500
    elo_k: int = 32
    min_match_seconds: int = 20
    max_match_seconds: int = 21600
    max_players_per_match: int = 32
    results_per_account_per_min: int = 20
    new_maps_per_account_per_hour: int = 30
    max_challenge: int = 200
    max_solo_score: int = 1000000
    maps_mode: str = "learn"           # learn | strict
    # course high scores (any course, official or modded, identified by the digest of its files, see coursehash.py):
    # strict = only courses an administrator imported (`admin courses import`), learn = the first score registers a course
    courses_mode: str = "strict"       # strict | learn
    latest_version: str = ""
    install_url: str = ""
    patch_url: str = ""

    # ---- master ----------------------------------------------------------
    udp_bind_host: str = "0.0.0.0"
    udp_port: int = 28002              # source of the details requests; game servers answer here
    game_types: List[str] = field(default_factory=lambda: ["Orbz"])
    master_timeout: float = 600.0
    max_servers_per_account: int = 3
    max_servers_per_ip: int = 8
    list_per_account_per_min: int = 30
    max_list: int = 500
    loopback_as: str = ""              # list 127.x.x.x game servers under this address ("auto" = LAN address)
    # NAT traversal (nat.py): hosts behind a router are reached by hole punching brokered here, with a relay fallback
    nat_relay: bool = True             # forward packets between two players whose routers cannot be punched
    nat_relay_kbps: int = 256          # per session, both directions together
    nat_relay_idle: float = 60.0       # a relay session with no packets for this long ends
    nat_punch_window: float = 120.0    # a brokered session that never relays is forgotten after this long
    nat_session_max_age: float = 21600.0
    nat_max_sessions: int = 2000
    nat_max_binds: int = 50000
    nat_bind_ttl: float = 300.0
    nat_binds_per_ip_per_sec: int = 20
    punch_per_account_per_min: int = 12
    ticket_ttl: int = 300              # seconds a join ticket (account id, rank, signed by the master) stays valid
    udp_public_port: int = 0           # the UDP port clients are told to use (0 = udp_port); set it behind a port mapping

    # ---- mail (forgot password) ------------------------------------------
    smtp_host: str = ""
    smtp_port: int = 587
    smtp_starttls: bool = True
    smtp_user: str = ""
    smtp_password: str = ""
    mail_from: str = ""

    # ---- web site (web.py): read-only, no JavaScript ---------------------
    web_enabled: bool = True
    web_dir: str = "data/web"          # artwork + catalog.json written by `web-assets` (optional; see webassets.py)
    web_site_name: str = "Orbz"
    public_url: str = ""               # https://host[:port] shown on the home page as the address to put in orbz.cfg
    web_download_url: str = ""         # a link to the port's download, shown on the home page when set
    web_page_size: int = 50
    web_cache_seconds: int = 10        # finished pages are reused for this long (0 = never)
    web_requests_per_minute: int = 300  # per address, pages only (pictures and the stylesheet are not counted); 0 = no limit

    # ---- admin page (adminweb.py): /admin on the same HTTPS port -----------------------------------------------------
    # The first visit creates the one administrator (name, password, e-mail). Every sign-in then needs a one-time code that is
    # e-mailed to that address, so smtp_host and mail_from must be set. Player accounts have no such second step.
    admin_enabled: bool = True
    admin_setup_code_required: bool = True   # first-time setup also needs the code printed in the server log (see docs); false =
                                             # whoever reaches /admin first creates the account, so only do that on a private network
    admin_otp_minutes: int = 10              # how long an e-mailed code is good for
    admin_idle_minutes: int = 30             # a signed-in admin is signed out after this long without a request ...
    admin_session_hours: int = 8             # ... or this long after signing in, whichever comes first
    admin_min_password: int = 12

    # ---- logging ---------------------------------------------------------
    log_requests: bool = True          # one line per request: ip, verb, result code. Never the query.

    def validate(self):
        if self.maps_mode not in ("learn", "strict"):
            raise ValueError("maps_mode must be 'learn' or 'strict'")
        if self.courses_mode not in ("learn", "strict"):
            raise ValueError("courses_mode must be 'learn' or 'strict'")
        if self.bind_host != "auto":
            try:
                ipaddress.ip_address(self.bind_host)
            except ValueError:
                raise ValueError("bind_host must be 'auto' or an IP address")
        if not (1 <= self.https_port <= 65535) or not (0 <= self.udp_port <= 65535):
            raise ValueError("bad port")
        if self.session_ttl < 60 or self.session_max_age < self.session_ttl:
            raise ValueError("session_ttl must be >= 60 and <= session_max_age")
        if not (1 <= self.admin_otp_minutes <= 60) or not (1 <= self.admin_idle_minutes <= 1440) or not (1 <= self.admin_session_hours <= 168):
            raise ValueError("bad admin_otp_minutes / admin_idle_minutes / admin_session_hours")
        if not (8 <= self.admin_min_password <= 64):
            raise ValueError("admin_min_password must be 8..64")
        if not (10 <= self.web_page_size <= 100):
            raise ValueError("web_page_size must be 10..100")
        if not (0 <= self.web_cache_seconds <= 3600) or self.web_requests_per_minute < 0:
            raise ValueError("bad web cache / rate setting")
        if not (1 <= len(self.web_site_name) <= 40) or re.search(r"[\x00-\x1f\x7f]", self.web_site_name):
            raise ValueError("web_site_name must be 1..40 printable characters")
        for key in ("public_url", "web_download_url"):
            v = getattr(self, key)
            if v and not _URL.match(v):
                raise ValueError("%s must be a plain https:// address" % key)
        return self


def load(path: str = "") -> Config:
    cfg = Config()
    path = path or os.environ.get("ORBZ_SERVER_CONFIG", "")
    if path:
        with open(path, "r", encoding="utf-8") as fh:
            raw = json.load(fh)
        if not isinstance(raw, dict):
            raise ValueError("config file must contain a JSON object")
        known = {f.name for f in fields(Config)}
        unknown = sorted(set(raw) - known)
        if unknown:
            raise ValueError("unknown config key(s): " + ", ".join(unknown))
        base = os.path.dirname(os.path.abspath(path))
        for k, v in raw.items():
            if k in ("tls_cert", "tls_key", "db_path", "web_dir") and isinstance(v, str) and v and not os.path.isabs(v):
                v = os.path.join(base, v)          # relative paths are relative to the config file
            setattr(cfg, k, v)
    for env, key in (("ORBZ_TLS_CERT", "tls_cert"), ("ORBZ_TLS_KEY", "tls_key"), ("ORBZ_DB", "db_path")):
        if os.environ.get(env):
            setattr(cfg, key, os.environ[env])
    return cfg.validate()
