#!/bin/sh
# First start: make the data folders, an internal certificate and a config file from the environment. Later starts reuse
# them, so editing /data/orbz-server.json (or replacing /data/tls/server.pem + server.key) is the way to change anything.
set -eu
DATA="${ORBZ_DATA:-/data}"
CFG="$DATA/orbz-server.json"
mkdir -p "$DATA/tls" "$DATA/web" "$DATA/backups" "$DATA/courses"

if [ "${1:-serve}" = "serve" ]; then
  if [ ! -s "$DATA/tls/server.pem" ] || [ ! -s "$DATA/tls/server.key" ]; then
    # internal certificate: the proxy checks it against ca.pem (same volume, read-only there) and the name below
    python -m orbz_server gen-cert --out "$DATA/tls" --host "${ORBZ_INTERNAL_HOST:-orbz}" --days 3650 >/dev/null
    rm -f "$DATA/tls/ca.key"
    chmod 0644 "$DATA/tls/ca.pem"
  fi
  if [ ! -s "$CFG" ]; then
    python - "$CFG" <<'PY'
import json, os, sys
d = os.environ.get("ORBZ_DATA", "/data")
cfg = {
    "bind_host": "0.0.0.0",
    "https_port": 8443,
    "tls_cert": d + "/tls/server.pem",
    "tls_key": d + "/tls/server.key",
    "db_path": d + "/orbz.sqlite",
    "udp_port": 28002,
    "web_dir": d + "/web",
    "web_site_name": os.environ.get("ORBZ_SITE_NAME", "Orbz")[:40] or "Orbz",
    "public_url": os.environ.get("ORBZ_PUBLIC_URL", ""),
    "web_download_url": os.environ.get("ORBZ_DOWNLOAD_URL", ""),
    "courses_mode": os.environ.get("ORBZ_COURSES_MODE", "strict"),
    "maps_mode": os.environ.get("ORBZ_MAPS_MODE", "learn"),
    # the reverse proxy (the only thing that can reach the HTTPS port) says who the player is
    "trust_proxy_header": os.environ.get("ORBZ_TRUST_PROXY_HEADER", "X-Forwarded-For"),
}
# mail: password resets, a notice when the admin password changes, and alerts by email
if os.environ.get("ORBZ_SMTP_HOST"):
    cfg["smtp_host"] = os.environ["ORBZ_SMTP_HOST"]
    cfg["smtp_port"] = int(os.environ.get("ORBZ_SMTP_PORT", "587"))
    cfg["smtp_starttls"] = os.environ.get("ORBZ_SMTP_STARTTLS", "1") not in ("0", "false", "no")
    cfg["smtp_user"] = os.environ.get("ORBZ_SMTP_USER", "")
    cfg["smtp_password"] = os.environ.get("ORBZ_SMTP_PASSWORD", "")
    cfg["mail_from"] = os.environ.get("ORBZ_MAIL_FROM", "")
with open(sys.argv[1], "w", encoding="utf-8") as f:
    json.dump(cfg, f, indent=2)
    f.write("\n")
PY
  fi
  exec python -m orbz_server --config "$CFG" serve
fi
exec python -m orbz_server --config "$CFG" "$@"
