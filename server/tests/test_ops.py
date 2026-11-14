"""Backups with retention, the health checks, and when alerts go out."""
import argparse
import json
import os
import shutil
import sqlite3
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

from orbz_server import ops
from orbz_server.config import Config

# 2026-11-01 is a Sunday
SUN = time.mktime(time.strptime("2026-11-01 03:00:00", "%Y-%m-%d %H:%M:%S")) - time.timezone
MON = SUN + 86400


class Mail:
    configured = True

    def __init__(self):
        self.sent = []

    def send(self, to, subject, body):
        self.sent.append((to, subject, body))
        return True


class Hook(BaseHTTPRequestHandler):
    got = []

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        Hook.got.append((self.headers.get("Content-Type"), self.rfile.read(n)))
        self.send_response(204)
        self.end_headers()

    def log_message(self, *a):
        pass


class Base(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix="orbz-ops-")
        self.db = os.path.join(self.d, "orbz.sqlite")
        c = sqlite3.connect(self.db)
        c.execute("CREATE TABLE t (x INTEGER)")
        c.execute("INSERT INTO t VALUES (42)")
        c.commit()
        c.close()
        self.cfg = Config(db_path=self.db)
        self.bk = os.path.join(self.d, "backups")

    def tearDown(self):
        shutil.rmtree(self.d, ignore_errors=True)


class Backups(Base):
    def test_a_backup_is_a_working_copy_with_owner_only_permissions(self):
        names = ops.run_backup(self.cfg, self.bk, MON)
        self.assertEqual(len(names), 1)
        p = os.path.join(self.bk, names[0])
        self.assertEqual(sqlite3.connect(p).execute("SELECT x FROM t").fetchone()[0], 42)
        if os.name == "posix":
            self.assertEqual(os.stat(p).st_mode & 0o077, 0)
        self.assertFalse([n for n in os.listdir(self.bk) if n.endswith(".part")])

    def test_sunday_backups_also_leave_a_weekly_copy(self):
        self.assertEqual(len(ops.run_backup(self.cfg, self.bk, SUN)), 2)
        self.assertEqual(len(ops.run_backup(self.cfg, self.bk, MON)), 1)

    def test_retention_keeps_the_newest_of_each_kind(self):
        for i in range(10):
            ops.run_backup(self.cfg, self.bk, SUN + i * 86400, keep_daily=3, keep_weekly=1)
        items = ops.list_backups(self.bk)
        daily = [n for _, k, n in items if k == "daily"]
        weekly = [n for _, k, n in items if k == "weekly"]
        self.assertEqual(len(daily), 3)
        self.assertEqual(len(weekly), 1)
        self.assertIn(ops.backup_name("daily", SUN + 9 * 86400), daily)       # the newest survived, the oldest did not
        self.assertNotIn(ops.backup_name("daily", SUN), daily)

    def test_files_that_are_not_backups_are_never_touched(self):
        os.makedirs(self.bk)
        other = os.path.join(self.bk, "notes.txt")
        open(other, "w").write("x")
        for i in range(5):
            ops.run_backup(self.cfg, self.bk, MON + i * 86400, keep_daily=1, keep_weekly=1)
        self.assertTrue(os.path.exists(other))

    def test_next_run_is_the_next_time_the_hour_comes_round(self):
        t = ops.next_run(MON, 3)                  # MON is exactly 03:00 UTC: the next one is tomorrow
        self.assertAlmostEqual(t - MON, 86400, delta=1)
        self.assertAlmostEqual(ops.next_run(MON - 3600, 3) - (MON - 3600), 3600, delta=1)

    def test_a_failed_backup_raises_an_alert_and_does_not_stop_the_loop(self):
        mail = Mail()
        al = ops.Alerter(email="me@example.org", mailer=mail, site="Orbz")
        bad = Config(db_path=os.path.join(self.d, "missing.sqlite"))
        rc = ops.backup_schedule(bad, self.bk, once=True, alerter=al)
        self.assertEqual(rc, 1)
        self.assertEqual(len(mail.sent), 1)
        self.assertIn("backup FAILED", mail.sent[0][1])
        rc = ops.backup_schedule(self.cfg, self.bk, once=True, alerter=al)
        self.assertEqual(rc, 0)

    def test_the_loop_waits_for_the_hour_between_backups(self):
        clock = [MON - 7200]
        slept = []

        def sleep(s):
            slept.append(s)
            clock[0] += s

        ops.backup_schedule(self.cfg, self.bk, hour=3, now=lambda: clock[0], sleep=sleep, rounds=2)
        self.assertAlmostEqual(slept[0], 7200, delta=1)
        self.assertAlmostEqual(slept[1], 86400, delta=1)
        self.assertEqual(len([1 for _, k, _ in ops.list_backups(self.bk) if k == "daily"]), 2)


class AlertRules(unittest.TestCase):
    def test_alert_after_n_failures_repeat_while_it_lasts_and_say_when_it_is_over(self):
        st = ops.AlertState()
        bad, good = {"site": (False, "down")}, {"site": (True, "ok")}
        out = []
        for i in range(2):
            out += st.update(bad, 1000 + i * 60, 3, 3600)
        self.assertEqual(out, [])                                           # two failures: not yet
        out = st.update(bad, 1200, 3, 3600)
        self.assertEqual([s for s, _ in out], ["PROBLEM: site"])
        self.assertEqual(st.update(bad, 1260, 3, 3600), [])                 # no repeat inside the hour
        again = st.update(bad, 1200 + 3600, 3, 3600)
        self.assertEqual([s for s, _ in again], ["STILL A PROBLEM: site"])
        self.assertEqual([s for s, _ in st.update(good, 9000, 3, 3600)], ["RECOVERED: site"])
        self.assertEqual(st.update(good, 9060, 3, 3600), [])

    def test_a_blip_that_ends_before_the_threshold_says_nothing(self):
        st = ops.AlertState()
        for ok in (False, False, True, False, False, True):
            self.assertEqual(st.update({"x": (ok, "")}, 0, 3, 3600), [])

    def test_state_survives_a_restart(self):
        d = tempfile.mkdtemp()
        try:
            p = os.path.join(d, "s.json")
            a = ops.AlertState(p)
            for i in range(3):
                a.update({"site": (False, "down")}, 100 + i, 3, 3600)
            a.save()
            b = ops.AlertState(p)
            self.assertEqual(b.update({"site": (False, "down")}, 200, 3, 3600), [])      # already alerted before the restart
        finally:
            shutil.rmtree(d, ignore_errors=True)


class Webhook(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.srv = HTTPServer(("127.0.0.1", 0), Hook)
        cls.url = "http://127.0.0.1:%d/hook" % cls.srv.server_address[1]
        threading.Thread(target=cls.srv.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.srv.shutdown()
        cls.srv.server_close()

    def setUp(self):
        Hook.got.clear()

    def test_json_format_carries_the_text_under_the_keys_slack_and_discord_read(self):
        self.assertTrue(ops.Alerter(webhook=self.url, site="Orbz").send("PROBLEM: site", "down"))
        ctype, body = Hook.got[0]
        d = json.loads(body)
        self.assertEqual(ctype, "application/json")
        self.assertEqual(d["text"], d["content"])
        self.assertIn("[Orbz] PROBLEM: site\ndown", d["text"])

    def test_plain_format_sends_the_text_itself(self):
        ops.Alerter(webhook=self.url, fmt="plain").send("hello")
        self.assertEqual(Hook.got[0][1], b"[orbz] hello")

    def test_an_unreachable_webhook_never_raises(self):
        self.assertFalse(ops.Alerter(webhook="http://127.0.0.1:1/x").send("x"))


class Checks(Base):
    def opts(self, **kw):
        o = {"url": "", "local_url": "", "ca": "", "backups": "", "data": "", "min_cert_days": 14, "min_disk_percent": 10, "max_backup_hours": 36}
        o.update(kw)
        return o

    def test_backup_age_and_missing_backups(self):
        r = ops.run_checks(self.opts(backups=self.bk), MON)
        self.assertFalse(r["backup"][0])
        ops.run_backup(self.cfg, self.bk, MON)
        os.utime(os.path.join(self.bk, ops.list_backups(self.bk)[0][2]), (MON, MON))
        self.assertTrue(ops.run_checks(self.opts(backups=self.bk), MON + 3600)[ "backup"][0])
        self.assertFalse(ops.run_checks(self.opts(backups=self.bk), MON + 40 * 3600)["backup"][0])

    def test_certificate_and_site_results(self):
        fetch = lambda url, ca, verify: (True, "ok", 5.0)
        r = ops.run_checks(self.opts(url="https://x.example"), 0, fetch=fetch)
        self.assertTrue(r["site"][0])
        self.assertFalse(r["certificate"][0])                    # 5 days left, alert under 14
        r = ops.run_checks(self.opts(url="https://x.example"), 0, fetch=lambda *a: (False, "refused", None))
        self.assertFalse(r["site"][0])
        self.assertNotIn("certificate", r)

    def test_disk_space(self):
        r = ops.run_checks(self.opts(data=self.d), 0, disk=lambda p: 4.0)
        self.assertFalse(r["disk"][0])
        r = ops.run_checks(self.opts(data=self.d), 0, disk=lambda p: 60.0)
        self.assertTrue(r["disk"][0])

    def test_the_monitor_loop_alerts_once_and_pings_the_heartbeat(self):
        mail = Mail()
        al = ops.Alerter(email="me@example.org", mailer=mail)
        a = argparse.Namespace(url="https://x.example", local_url="", ca="", backups="", data="", interval=0, fail_after=2, repeat_hours=12,
                               min_cert_days=14, min_disk_percent=10, max_backup_hours=36, heartbeat_url="", state=os.path.join(self.d, "st.json"),
                               once=False, webhook="", webhook_format="json", alert_email="me@example.org")
        down = lambda url, ca, verify: (False, "refused", None)
        rc = ops.monitor(self.cfg, a, now=lambda: 1000.0, sleep=lambda s: None, fetch=down, alerter=al, rounds=4)
        self.assertEqual(rc, 1)
        self.assertEqual(len(mail.sent), 1)                       # four failed rounds, one alert
        self.assertIn("PROBLEM: site", mail.sent[0][1])

    def test_once_prints_and_returns_the_status(self):
        a = argparse.Namespace(url="", local_url="", ca="", backups=self.bk, data="", interval=0, fail_after=3, repeat_hours=12, min_cert_days=14,
                               min_disk_percent=10, max_backup_hours=36, heartbeat_url="", state="", once=True, webhook="", webhook_format="json",
                               alert_email="")
        self.assertEqual(ops.monitor(self.cfg, a), 1)
        ops.run_backup(self.cfg, self.bk, time.time())
        self.assertEqual(ops.monitor(self.cfg, a), 0)

    def test_a_dash_skips_the_public_site_even_when_the_config_names_one(self):
        self.cfg.public_url = "https://127.0.0.1:1"                # nothing listens there: the default would fail
        a = argparse.Namespace(url="", local_url="", ca="", backups=self.bk, data="", interval=0, fail_after=3, repeat_hours=12, min_cert_days=14,
                               min_disk_percent=10, max_backup_hours=36, heartbeat_url="", state="", once=True, webhook="", webhook_format="json",
                               alert_email="")
        ops.run_backup(self.cfg, self.bk, time.time())
        self.assertEqual(ops.monitor(self.cfg, a), 1)
        a.url = "-"
        self.assertEqual(ops.monitor(self.cfg, a), 0)


@unittest.skipUnless(shutil.which("openssl"), "openssl command line tool not available")
class RealTls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        from helpers import MailStub
        from orbz_server import tlsutil
        from orbz_server.app import App
        from orbz_server.db import Database
        from orbz_server.httpd import TlsServer
        from orbz_server.master import open_udp_socket
        cls.tmp = tempfile.mkdtemp(prefix="orbz-mon-")
        cls.certs = tlsutil.make_dev_cert(cls.tmp, "localhost", 400)
        cls.app = App(Config(io_timeout=1.0), mailer=MailStub(), udp_sock=open_udp_socket("127.0.0.1", 0), db=Database(":memory:"))
        cls.app.start()
        cls.srv = TlsServer(cls.app, tlsutil.make_context(cls.certs["cert"], cls.certs["key"]), "127.0.0.1", 0)
        cls.url = "https://localhost:%d" % cls.srv.server_address[1]
        threading.Thread(target=cls.srv.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.srv.shutdown()
        cls.srv.server_close()
        cls.app.stop()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_a_healthy_site_reports_ok_and_its_certificate_lifetime(self):
        ok, detail, days = ops.fetch_health(self.url, ca=self.certs["ca"])
        self.assertTrue(ok, detail)
        self.assertTrue(300 < days < 401, days)

    def test_an_untrusted_certificate_is_a_problem_but_the_local_check_does_not_mind(self):
        ok, detail, days = ops.fetch_health(self.url)
        self.assertFalse(ok)
        self.assertIn("certificate", detail)
        ok, detail, _ = ops.fetch_health(self.url, verify=False)
        self.assertTrue(ok, detail)

    def test_a_closed_port_and_a_plain_address_are_problems(self):
        self.assertFalse(ops.fetch_health("https://127.0.0.1:1")[0])
        self.assertFalse(ops.fetch_health("http://127.0.0.1:1")[0])


if __name__ == "__main__":
    unittest.main()
