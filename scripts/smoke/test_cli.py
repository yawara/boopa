from __future__ import annotations

import unittest

from scripts.smoke.cli import build_parser


class CliTest(unittest.TestCase):
    def test_run_parser_accepts_arch_distro(self) -> None:
        parser = build_parser()
        args = parser.parse_args(["run", "--distro", "arch", "--boot-mode", "uefi"])
        self.assertEqual(args.command, "run")
        self.assertEqual(args.distro, "arch")


if __name__ == "__main__":
    unittest.main()
