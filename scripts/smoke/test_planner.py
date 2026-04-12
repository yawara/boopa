from __future__ import annotations

import os
import unittest
from unittest.mock import patch

from scripts.smoke import planner


class PlannerTest(unittest.TestCase):
    def test_default_run_dir_includes_arch(self) -> None:
        with patch.dict(
            os.environ,
            {
                "SMOKE_ACCEL_PROBE_OVERRIDE": "tcg",
                "SMOKE_TIMESTAMP": "20260412T999999Z",
            },
            clear=False,
        ):
            request = planner.build_request(
                command="plan",
                distro="fedora",
                boot_mode="uefi",
                lane="backend",
                arch="x86_64",
                network_mode="user",
                installer_automation_override="off",
                dry_run=True,
            )

        self.assertTrue(str(request.run_dir).endswith("fedora-uefi-x86_64-20260412T999999Z"))

    def test_aarch64_can_fall_back_to_tcg_when_no_hardware_accel_is_available(self) -> None:
        with patch.dict(
            os.environ,
            {
                "SMOKE_ACCEL_PROBE_OVERRIDE": "tcg",
                "SMOKE_TIMESTAMP": "20260412T999999Z",
            },
            clear=False,
        ):
            request = planner.build_request(
                command="plan",
                distro="fedora",
                boot_mode="uefi",
                lane="backend",
                arch="aarch64",
                network_mode="user",
                installer_automation_override="off",
                dry_run=True,
            )

        self.assertEqual(request.qemu_accel, "tcg")


if __name__ == "__main__":
    unittest.main()
