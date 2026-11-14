"""deploy/update.sh against a pretend `docker`: what it does when nothing is new, when the update is good, when it is bad."""
import os
import shutil
import stat
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "..", "deploy", "update.sh")

FAKE_DOCKER = r'''#!/bin/sh
echo "docker $*" >> "$FAKE/log"
case "$1" in
  compose)
    shift
    case "$1" in
      run)
        case "$*" in
          *backup-schedule*) [ -f "$FAKE/backup_fails" ] && exit 1; exit 0 ;;
          *alert*) echo "$*" >> "$FAKE/alerts"; exit 0 ;;
        esac ;;
      build) [ -f "$FAKE/new_image" ] && { echo newid > "$FAKE/img_orbz"; echo layers2 > "$FAKE/fp_orbz"; }
             [ -f "$FAKE/new_id_only" ] && echo rebuiltid > "$FAKE/img_orbz"; exit 0 ;;
      up) echo up >> "$FAKE/ups"; exit 0 ;;
      ps) echo cid; exit 0 ;;
      *) exit 0 ;;
    esac ;;
  image)
    case "$2" in
      inspect) case "$5" in
                 orbz-server:local) case "$4" in *Id*) cat "$FAKE/img_orbz" ;; *) cat "$FAKE/fp_orbz" ;; esac ;;
                 caddy:2) echo caddyid ;;
                 *) echo none; exit 1 ;; esac; exit 0 ;;
      prune) exit 0 ;;
    esac ;;
  tag) echo "$2" > "$FAKE/img_orbz"; touch "$FAKE/rolledback"; exit 0 ;;
  inspect)
    if [ -f "$FAKE/rolledback" ] || [ ! -f "$FAKE/unhealthy" ]; then echo healthy; else echo unhealthy; fi
    exit 0 ;;
esac
exit 0
'''


@unittest.skipUnless(os.name == "posix" and shutil.which("sh"), "needs a POSIX shell")
class Update(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix="orbz-upd-")
        self.fake = os.path.join(self.d, "fake")
        os.makedirs(os.path.join(self.fake, "bin"))
        os.makedirs(os.path.join(self.d, "repo", "deploy"))
        shutil.copy(SCRIPT, os.path.join(self.d, "repo", "deploy", "update.sh"))
        p = os.path.join(self.fake, "bin", "docker")
        open(p, "w").write(FAKE_DOCKER)
        os.chmod(p, os.stat(p).st_mode | stat.S_IEXEC)
        open(os.path.join(self.fake, "img_orbz"), "w").write("oldid\n")
        open(os.path.join(self.fake, "fp_orbz"), "w").write("layers1\n")
        self.env = dict(os.environ, FAKE=self.fake, PATH=os.path.join(self.fake, "bin") + os.pathsep + os.environ["PATH"],
                        UPDATE_WAIT_SECONDS="3", TMPDIR=self.d)

    def tearDown(self):
        shutil.rmtree(self.d, ignore_errors=True)

    def run_update(self, **flags):
        for name in flags:
            if flags[name]:
                open(os.path.join(self.fake, name), "w").close()
        r = subprocess.run(["sh", os.path.join(self.d, "repo", "deploy", "update.sh")], env=self.env, capture_output=True, text=True, timeout=60)
        log = open(os.path.join(self.fake, "log")).read() if os.path.exists(os.path.join(self.fake, "log")) else ""
        alerts = open(os.path.join(self.fake, "alerts")).read() if os.path.exists(os.path.join(self.fake, "alerts")) else ""
        return r, log, alerts

    def test_nothing_new_changes_nothing(self):
        r, log, alerts = self.run_update()
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("nothing new", r.stdout)
        self.assertNotIn("compose up", log)
        self.assertEqual(alerts, "")
        self.assertIn("backup-schedule --dir /backups --once", log)       # the backup is made first, always

    def test_a_rebuild_with_a_new_id_but_the_same_content_is_not_an_update(self):
        """CI found this: buildx stamps a new image id on every build even when every layer was cached."""
        r, log, alerts = self.run_update(new_id_only=True)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("nothing new", r.stdout)
        self.assertNotIn("compose up", log)
        self.assertEqual(alerts, "")

    def test_a_good_update_restarts_and_reports(self):
        r, log, alerts = self.run_update(new_image=True)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("compose up -d", log)
        self.assertLess(log.index("backup-schedule"), log.index("compose build"))
        self.assertIn("updated", alerts)
        self.assertNotIn("ROLLED", alerts)

    def test_a_bad_update_is_rolled_back_and_reported(self):
        r, log, alerts = self.run_update(new_image=True, unhealthy=True)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("docker tag oldid orbz-server:local", log)
        self.assertEqual(log.count("compose up -d"), 2)                    # the new one, then the old one again
        self.assertIn("ROLLED BACK", alerts)

    def test_a_failed_backup_stops_everything(self):
        r, log, alerts = self.run_update(new_image=True, backup_fails=True)
        self.assertEqual(r.returncode, 1)
        self.assertNotIn("compose build", log)
        self.assertNotIn("compose up", log)
        self.assertIn("update skipped", alerts)


if __name__ == "__main__":
    unittest.main()
