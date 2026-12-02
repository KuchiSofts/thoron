# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The native messaging check's own logic; the run itself needs Windows Sandbox and a build."""
import hashlib
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

from tools.qa import sandbox_native_messaging_check as nm

NO_CRYPTOGRAPHY = importlib.util.find_spec("cryptography") is None


def answers(**hosts):
    """What the test extension heard: host name -> the host that answered, or None for an error."""
    out = {}
    for name, host in hosts.items():
        out[name] = ({"reply": {"echo": {"ping": name}, "host": host}, "error": ""} if host else
                     {"reply": None, "error": "Specified native messaging host not found."})
    return {"done": True, "answers": out}


class JudgeTests(unittest.TestCase):
    def good(self):
        hosts = {name: step for name, (_, step) in nm.HOSTS.items()}
        hosts["dev.thoron.test.edge"] = None
        hosts[nm.BOTH] = "thoron"
        return answers(**hosts)

    def test_every_step_passes_when_thoron_reads_its_keys_in_order(self):
        self.assertEqual({k: v for k, v in nm.problems(self.good()).items() if v}, {})

    def test_a_missing_key_an_extra_key_and_the_wrong_order_fail(self):
        found = self.good()
        found["answers"]["dev.thoron.test.chromium"] = {"reply": None, "error": "not found"}
        found["answers"]["dev.thoron.test.edge"] = {"reply": {"echo": {"ping": "dev.thoron.test.edge"},
                                                              "host": "edge"}, "error": ""}
        found["answers"][nm.BOTH]["reply"]["host"] = "chrome"
        failed = {k for k, v in nm.problems(found).items() if v}
        self.assertEqual(failed, {"chromium", "edge", "order"})

    def test_an_answer_to_another_message_does_not_count(self):
        found = self.good()
        found["answers"]["dev.thoron.test.thoron"]["reply"]["echo"] = {"ping": "something else"}
        self.assertTrue(nm.problems(found)["thoron"])


@unittest.skipIf(NO_CRYPTOGRAPHY, "cryptography is not installed")
class ExtensionTests(unittest.TestCase):
    def test_the_id_is_the_one_chromium_derives_from_the_key(self):
        import base64
        with tempfile.TemporaryDirectory() as tmp:
            ext_id = nm.extension(Path(tmp) / "ext")
            manifest = json.loads((Path(tmp) / "ext/manifest.json").read_text(encoding="utf-8"))
            digest = hashlib.sha256(base64.b64decode(manifest["key"])).hexdigest()[:32]
            self.assertEqual(ext_id, "".join("abcdefghijklmnop"[int(c, 16)] for c in digest))
            self.assertEqual(len(ext_id), 32)
            self.assertEqual(manifest["permissions"], ["nativeMessaging"])

    def test_the_sandbox_script_refuses_outside_the_sandbox(self):
        self.assertTrue(nm.RUN.startswith("if ($env:USERNAME -ne 'WDAGUtilityAccount')"))
        self.assertIn('if os.environ.get("USERNAME", "").lower() != "wdagutilityaccount"', nm.INSIDE_SCRIPT)


if __name__ == "__main__":
    unittest.main()
