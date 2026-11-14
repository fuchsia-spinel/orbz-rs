"""Running the server unattended: scheduled backups with retention, health checks, and alerts.

`backup-schedule` makes a backup every night (UTC hour), keeps the newest N daily files and M Sunday files, and raises an
alert when a backup fails. `monitor` checks the public site (certificate included), the server itself, free disk space and
the age of the newest backup, and alerts by webhook and/or email: once a problem has persisted for a few rounds, again
every few hours while it lasts, and once more when it is over. Both are plain stdlib code so they run from the same image.
"""
import datetime
import http.client
import json
import logging
import os
import re
import shutil
import socket
import ssl
import sys
import time
import urllib.parse
import urllib.request

log = logging.getLogger("orbz_server.ops")

BACKUP_RE = re.compile(r"^orbz-(daily|weekly)-(\d{8}-\d{6})\.sqlite$")


# ------------------------------------------------------------------------------------------------------------- alerts
class Alerter:
    """Sends a message to a webhook and/or an email address. Never raises: a broken alert path must not stop the job."""

    def __init__(self, webhook="", fmt="json", email="", mailer=None, site="orbz", opener=None):
        self.webhook, self.fmt, self.email, self.mailer, self.site = webhook, fmt, email, mailer, site
        self._open = opener or urllib.request.urlopen

    @property
    def configured(self):
        return bool(self.webhook or (self.email and self.mailer and self.mailer.configured))

    def send(self, subject, body=""):
        text = "[%s] %s%s" % (self.site, subject, ("\n" + body) if body else "")
        sent = False
        if self.webhook:
            try:
                if self.fmt == "plain":
                    data, ctype = text.encode("utf-8"), "text/plain; charset=utf-8"
                else:
                    data, ctype = json.dumps({"text": text, "content": text, "message": text}).encode("utf-8"), "application/json"
                req = urllib.request.Request(self.webhook, data=data, headers={"Content-Type": ctype, "User-Agent": "orbz-monitor"}, method="POST")
                with self._open(req, timeout=10) as r:
                    r.read(256)
                sent = True
            except Exception as exc:                       # noqa: BLE001 - see the docstring
                log.error("webhook alert failed: %s", type(exc).__name__)
        if self.email and self.mailer:
            try:
                sent = bool(self.mailer.send(self.email, "[%s] %s" % (self.site, subject), body or subject)) or sent
            except Exception as exc:                       # noqa: BLE001
                log.error("email alert failed: %s", type(exc).__name__)
        if not self.configured:
            log.warning("ALERT (no webhook or email configured): %s", text)
        return sent


def alerter_from_args(cfg, a):
    from .mail import SmtpMailer
    return Alerter(webhook=a.webhook, fmt=a.webhook_format, email=a.alert_email, mailer=SmtpMailer(cfg), site=cfg.web_site_name)


# ------------------------------------------------------------------------------------------------------------ backups
def backup_name(kind, now):
    return "orbz-%s-%s.sqlite" % (kind, time.strftime("%Y%m%d-%H%M%S", time.gmtime(now)))


def list_backups(folder):
    out = []
    try:
        names = os.listdir(folder)
    except OSError:
        return out
    for n in names:
        m = BACKUP_RE.match(n)
        if m:
            out.append((m.group(2), m.group(1), n))
    return sorted(out)                                     # oldest first (the stamp sorts as time)


def prune(folder, keep_daily, keep_weekly):
    """Deletes the oldest daily and weekly backups beyond the counts; returns the names removed."""
    removed = []
    for kind, keep in (("daily", keep_daily), ("weekly", keep_weekly)):
        mine = [n for _, k, n in list_backups(folder) if k == kind]
        for n in mine[:max(0, len(mine) - max(1, keep))]:
            try:
                os.remove(os.path.join(folder, n))
                removed.append(n)
            except OSError:
                pass
    return removed


def run_backup(cfg, folder, now, keep_daily=14, keep_weekly=8):
    """One backup: a daily file, plus a weekly copy on Sundays (UTC). Returns the names written."""
    from .cli import make_backup
    os.makedirs(folder, mode=0o700, exist_ok=True)
    daily = os.path.join(folder, backup_name("daily", now))
    make_backup(cfg.db_path, daily)
    written = [os.path.basename(daily)]
    if time.gmtime(now).tm_wday == 6:                      # Sunday
        weekly = os.path.join(folder, backup_name("weekly", now))
        shutil.copy2(daily, weekly)
        os.chmod(weekly, 0o600)
        written.append(os.path.basename(weekly))
    prune(folder, keep_daily, keep_weekly)
    return written


def next_run(now, hour):
    t = time.gmtime(now)
    today = datetime.datetime(t.tm_year, t.tm_mon, t.tm_mday, hour % 24, tzinfo=datetime.timezone.utc).timestamp()
    return today if today > now else today + 86400


def backup_schedule(cfg, folder, hour=3, keep_daily=14, keep_weekly=8, once=False, alerter=None, now=time.time, sleep=time.sleep, rounds=None):
    """The loop behind `backup-schedule`; `rounds` limits the number of backups (for tests)."""
    alerter = alerter or Alerter(site=cfg.web_site_name)
    done = 0
    while True:
        if not once:
            sleep(max(0.0, next_run(now(), hour) - now()))
        t = now()
        try:
            names = run_backup(cfg, folder, t, keep_daily, keep_weekly)
            log.info("backup written: %s", ", ".join(names))
            rc = 0
        except Exception as exc:                           # noqa: BLE001
            log.error("backup failed: %s", exc)
            alerter.send("backup FAILED", "The scheduled database backup failed: %s" % exc)
            rc = 1
        done += 1
        if once or (rounds is not None and done >= rounds):
            return rc


# ----------------------------------------------------------------------------------------------------------- monitor
def fetch_health(url, ca="", verify=True, timeout=8.0):
    """GET <url>/healthz. -> (ok, detail, cert_days_left or None)."""
    u = urllib.parse.urlsplit(url)
    if u.scheme != "https" or not u.hostname:
        return False, "not an https address", None
    ctx = ssl.create_default_context(cafile=ca or None)
    if not verify:
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
    try:
        conn = http.client.HTTPSConnection(u.hostname, u.port or 443, context=ctx, timeout=timeout)
        conn.connect()
        days = None
        cert = conn.sock.getpeercert() if verify else None      # before the reply: the server closes the connection after it
        if cert and "notAfter" in cert:
            days = (ssl.cert_time_to_seconds(cert["notAfter"]) - time.time()) / 86400.0
        conn.request("GET", "/healthz")
        r = conn.getresponse()
        body = r.read(64)
        conn.close()
        if r.status != 200 or body.strip() != b"ok":
            return False, "HTTP %d" % r.status, days
        return True, "ok", days
    except ssl.SSLCertVerificationError as exc:
        return False, "certificate problem: %s" % (exc.verify_message or "not trusted"), None
    except (OSError, http.client.HTTPException) as exc:
        return False, "%s" % (exc.__class__.__name__ if not str(exc) else str(exc)[:80]), None


def disk_free_percent(path):
    u = shutil.disk_usage(path)
    return 100.0 * u.free / u.total if u.total else 100.0


def backup_age_hours(folder, now):
    items = list_backups(folder)
    if not items:
        return None
    newest = max(os.path.getmtime(os.path.join(folder, n)) for _, _, n in items)
    return (now - newest) / 3600.0


def run_checks(opts, now, fetch=fetch_health, disk=disk_free_percent):
    """-> {check name: (ok, detail)} for what `opts` asks to be watched."""
    res = {}
    if opts["url"]:
        ok, detail, days = fetch(opts["url"], opts.get("ca", ""), True)
        res["site"] = (ok, "%s: %s" % (opts["url"], detail))
        if days is not None:
            res["certificate"] = (days >= opts["min_cert_days"], "%.0f days left (alert under %.0f)" % (days, opts["min_cert_days"]))
    if opts["local_url"]:
        ok, detail, _ = fetch(opts["local_url"], "", False)
        res["server"] = (ok, "%s: %s" % (opts["local_url"], detail))
    if opts["data"]:
        try:
            pct = disk(opts["data"])
            res["disk"] = (pct >= opts["min_disk_percent"], "%.0f%% free (alert under %.0f%%)" % (pct, opts["min_disk_percent"]))
        except OSError as exc:
            res["disk"] = (False, "cannot read disk usage: %s" % exc)
    if opts["backups"]:
        age = backup_age_hours(opts["backups"], now)
        if age is None:
            res["backup"] = (False, "no backup found in %s" % opts["backups"])
        else:
            res["backup"] = (age <= opts["max_backup_hours"], "newest is %.1f hours old (alert over %.0f)" % (age, opts["max_backup_hours"]))
    return res


class AlertState:
    """Remembers, per check, how many rounds in a row it has failed and whether (and when) an alert went out."""

    def __init__(self, path=""):
        self.path = path
        self.s = {}
        if path:
            try:
                with open(path, "r", encoding="utf-8") as f:
                    self.s = json.load(f)
            except (OSError, ValueError):
                self.s = {}

    def save(self):
        if not self.path:
            return
        try:
            tmp = self.path + ".tmp"
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(self.s, f)
            os.replace(tmp, self.path)
        except OSError as exc:
            log.warning("cannot save the alert state: %s", exc)

    def update(self, results, now, fail_after, repeat_secs):
        """-> list of (subject, body) messages to send for this round."""
        out = []
        for name, (ok, detail) in sorted(results.items()):
            st = self.s.setdefault(name, {"fails": 0, "alerted": 0})
            if ok:
                if st["alerted"]:
                    out.append(("RECOVERED: %s" % name, detail))
                st["fails"], st["alerted"] = 0, 0
                continue
            st["fails"] += 1
            if st["fails"] >= fail_after and (not st["alerted"] or now - st["alerted"] >= repeat_secs):
                again = st["alerted"] != 0
                st["alerted"] = now
                out.append(("%sPROBLEM: %s" % ("STILL A " if again else "", name), detail))
        return out


def ping(url, suffix="", opener=urllib.request.urlopen):
    if not url:
        return
    try:
        with opener(urllib.request.Request(url.rstrip("/") + suffix, headers={"User-Agent": "orbz-monitor"}), timeout=10) as r:
            r.read(64)
    except Exception as exc:                              # noqa: BLE001
        log.warning("heartbeat ping failed: %s", type(exc).__name__)


def monitor(cfg, a, now=time.time, sleep=time.sleep, fetch=fetch_health, disk=disk_free_percent, alerter=None, rounds=None):
    url = "" if a.url == "-" else (a.url or cfg.public_url)      # "-": do not check the public site (it cannot be reached from here)
    data = a.data or os.path.dirname(os.path.abspath(cfg.db_path))
    opts = {"url": url, "local_url": a.local_url, "ca": a.ca, "backups": a.backups, "data": data if os.path.isdir(data) else "",
            "min_cert_days": a.min_cert_days, "min_disk_percent": a.min_disk_percent, "max_backup_hours": a.max_backup_hours}
    if not (opts["url"] or opts["local_url"] or opts["backups"] or opts["data"]):
        print("nothing to watch: give --url, --local-url, --backups or --data", file=sys.stderr)
        return 2
    alerter = alerter or alerter_from_args(cfg, a)
    state = AlertState("" if a.once else (a.state or os.path.join(os.path.dirname(os.path.abspath(cfg.db_path)), "monitor-state.json")))
    n = 0
    while True:
        t = now()
        results = run_checks(opts, t, fetch, disk)
        for name, (ok, detail) in sorted(results.items()):
            log.log(logging.INFO if ok else logging.WARNING, "%-11s %s  %s", name, "ok  " if ok else "FAIL", detail)
        good = all(ok for ok, _ in results.values())
        if a.once:
            for name, (ok, detail) in sorted(results.items()):
                print("%s  %-11s %s" % ("ok  " if ok else "FAIL", name, detail))
            return 0 if good else 1
        for subject, body in state.update(results, t, a.fail_after, a.repeat_hours * 3600):
            alerter.send(subject, body)
        state.save()
        ping(a.heartbeat_url, "" if good else "/fail")
        n += 1
        if rounds is not None and n >= rounds:
            return 0 if good else 1
        sleep(a.interval)
