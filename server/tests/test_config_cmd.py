"""`config show | get | set`: one setting at a time, checked before it is written."""
import contextlib
import io
import json
import os
import tempfile
import unittest

from orbz_server import cli


class ConfigCommand(unittest.TestCase):
    def run_cli(self, path, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = cli.main(["--config", path, "config", *args])
        return code, out.getvalue(), err.getvalue()

    def setUp(self):
        self.d = tempfile.TemporaryDirectory()
        self.addCleanup(self.d.cleanup)
        self.path = os.path.join(self.d.name, "c.json")
        with open(self.path, "w") as f:
            json.dump({"public_url": "https://orbz.example", "smtp_password": "hunter2"}, f)

    def data(self):
        with open(self.path) as f:
            return json.load(f)

    def test_set_get_and_types(self):
        self.assertEqual(self.run_cli(self.path, "set", "web_download_url", "https://example.org/a.zip")[0], 0)
        self.assertEqual(self.run_cli(self.path, "set", "admin_idle_minutes", "45")[0], 0)
        self.assertEqual(self.run_cli(self.path, "set", "nat_relay", "false")[0], 0)
        d = self.data()
        self.assertEqual((d["web_download_url"], d["admin_idle_minutes"], d["nat_relay"]), ("https://example.org/a.zip", 45, False))
        self.assertEqual(d["public_url"], "https://orbz.example")                   # the rest is untouched
        self.assertEqual(self.run_cli(self.path, "get", "admin_idle_minutes")[1].strip(), "45")

    def test_bad_values_and_keys_change_nothing(self):
        before = self.data()
        for args in (("set", "web_download_url", "http://insecure.example"), ("set", "admin_idle_minutes", "soon"),
                     ("set", "admin_idle_minutes", "0"), ("set", "nat_relay", "maybe"), ("set", "no_such_key", "1"), ("set", "public_url")):
            self.assertNotEqual(self.run_cli(self.path, *args)[0], 0, args)
        self.assertEqual(self.data(), before)

    def test_show_hides_passwords(self):
        code, out, _ = self.run_cli(self.path, "show")
        self.assertEqual(code, 0)
        self.assertIn("public_url", out)
        self.assertNotIn("hunter2", out)


if __name__ == "__main__":
    unittest.main()
