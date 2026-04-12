from __future__ import annotations

from pathlib import Path
import unittest
from unittest.mock import patch

from scripts.smoke import support_matrix


class SupportMatrixTest(unittest.TestCase):
    def test_blocks_ubuntu_uefi_aarch64_on_darwin_arm64_hvf_16k_host(self) -> None:
        with patch("scripts.smoke.support_matrix.platform.system", return_value="Darwin"), patch(
            "scripts.smoke.support_matrix.platform.machine", return_value="arm64"
        ), patch("scripts.smoke.support_matrix.os.sysconf", return_value=16 * 1024):
            status = support_matrix.support_status(
                repo_root=Path("."),
                distro="ubuntu",
                boot_mode="uefi",
                lane="backend",
                network_mode="user",
                arch="aarch64",
                qemu_accel="hvf",
            )

        self.assertTrue(status.plan_supported)
        self.assertFalse(status.execution_ready)
        self.assertEqual(status.level, "blocked")
        self.assertIn("16 KiB pages", " ".join(status.notes))

    def test_non_hvf_arm64_target_remains_modeled(self) -> None:
        with patch("scripts.smoke.support_matrix.platform.system", return_value="Darwin"), patch(
            "scripts.smoke.support_matrix.platform.machine", return_value="arm64"
        ), patch("scripts.smoke.support_matrix.os.sysconf", return_value=16 * 1024):
            status = support_matrix.support_status(
                repo_root=Path("."),
                distro="fedora",
                boot_mode="uefi",
                lane="backend",
                network_mode="user",
                arch="aarch64",
                qemu_accel="hvf",
            )

        self.assertTrue(status.execution_ready)
        self.assertEqual(status.level, "verified")

    def test_ubuntu_arm64_tcg_is_not_blocked_by_hvf_specific_guard(self) -> None:
        with patch("scripts.smoke.support_matrix.platform.system", return_value="Darwin"), patch(
            "scripts.smoke.support_matrix.platform.machine", return_value="arm64"
        ), patch("scripts.smoke.support_matrix.os.sysconf", return_value=16 * 1024):
            status = support_matrix.support_status(
                repo_root=Path("."),
                distro="ubuntu",
                boot_mode="uefi",
                lane="backend",
                network_mode="user",
                arch="aarch64",
                qemu_accel="tcg",
            )

        self.assertTrue(status.execution_ready)
        self.assertEqual(status.level, "verified")

    def test_arch_uefi_is_modeled_but_not_execution_ready_yet(self) -> None:
        status = support_matrix.support_status(
            repo_root=Path("."),
            distro="arch",
            boot_mode="uefi",
            lane="backend",
            network_mode="user",
            arch="x86_64",
            qemu_accel="tcg",
        )

        self.assertTrue(status.plan_supported)
        self.assertFalse(status.execution_ready)
        self.assertEqual(status.level, "planned")
        self.assertIn("ipxe-arch.efi returns Unsupported", " ".join(status.notes))


if __name__ == "__main__":
    unittest.main()
