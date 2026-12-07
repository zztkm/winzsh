import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest

from bench import render
from bench_process import measure


class ReportTests(unittest.TestCase):
    def test_stable_order_and_raw_samples(self):
        samples = list(range(20, 0, -1))
        cases = {"second": [0.125], "first": samples}
        report = render({"schema_version": 1}, cases)
        self.assertEqual(report, render({"schema_version": 1}, dict(reversed(cases.items()))))
        decoded = json.loads(report)
        self.assertEqual(decoded["samples_ms"], cases)
        self.assertEqual(decoded["summary"]["first"], {"n": 20, "median_ms": 10.5, "p95_ms": 19})
        self.assertIn(f'"first": {json.dumps(samples)}', report)

    def test_script_latency_and_copy_rate_use_the_median(self):
        report = json.loads(render({}, {"script/builtin": [32], "copy/pipe": [125]}))
        self.assertEqual(report["summary"]["script/builtin"]["ms_per_command"], 1)
        self.assertEqual(report["summary"]["copy/pipe"]["mib_per_second"], 32)

    def test_missing_output_cannot_reuse_a_previous_result(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "result").write_bytes(b"old")
            with self.assertRaises(FileNotFoundError):
                measure(root, Path(sys.executable), ["-c", "pass"], 1, result=b"old")


if __name__ == "__main__":
    unittest.main()
