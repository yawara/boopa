from __future__ import annotations

import os
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from scripts.smoke import executor


def _plan(*, distro: str, boot_mode: str, arch: str, timeout_secs: int, cache_source_dir: Path):
    request = SimpleNamespace(
        distro=distro,
        boot_mode=boot_mode,
        arch=arch,
        timeout_secs=timeout_secs,
        cache_source_dir=cache_source_dir,
    )
    return SimpleNamespace(request=request)


class ExecutorTest(unittest.TestCase):
    def test_cache_refresh_timeout_extends_ubuntu_uefi_all_arches(self) -> None:
        plan = _plan(
            distro="ubuntu",
            boot_mode="uefi",
            arch="x86_64",
            timeout_secs=300,
            cache_source_dir=Path("."),
        )
        self.assertEqual(executor._cache_refresh_timeout(plan), 1800)

    def test_pending_label_reports_active_download_count_and_total_size(self) -> None:
        with tempfile.TemporaryDirectory() as temp_dir:
            cache_dir = Path(temp_dir)
            older = cache_dir / "live-server.iso.part0.download"
            newer = cache_dir / "live-server.iso.part1.download"
            older.write_bytes(b"a" * 5)
            newer.write_bytes(b"b" * 7)
            os.utime(older, (1, 1))
            os.utime(newer, (2, 2))

            label = executor._cache_refresh_pending_label(
                _plan(
                    distro="ubuntu",
                    boot_mode="uefi",
                    arch="x86_64",
                    timeout_secs=300,
                    cache_source_dir=cache_dir,
                )
            )

        self.assertIn("active=2", label)
        self.assertIn("current=live-server.iso.part1.download", label)
        self.assertIn("total=0MB", label)

    def test_sync_boot_root_skips_grub_aliases_when_no_grub_cfg_is_synced(self) -> None:
        with tempfile.TemporaryDirectory() as temp_dir:
            root = Path(temp_dir)
            plan = SimpleNamespace(
                boot_sync_paths=["arch/uefi/ipxe-arch.efi"],
                bootloader_seed_path=str(
                    root / "service-data" / "cache" / "arch" / "uefi" / "x86_64" / "ipxe-arch.efi"
                ),
                request=SimpleNamespace(
                    api_host="127.0.0.1",
                    api_port=18080,
                    uefi_boot_filename="BOOTX64.EFI",
                    boot_root=root / "boot-root",
                    run_dir=root / "run",
                    distro="arch",
                    effective_installer_automation="off",
                ),
            )
            plan.request.boot_root.mkdir(parents=True, exist_ok=True)
            plan.request.run_dir.mkdir(parents=True, exist_ok=True)

            reporter = SimpleNamespace(progress=lambda *args, **kwargs: None)

            def fake_fetch(url: str, destination: Path) -> bytes:
                destination.parent.mkdir(parents=True, exist_ok=True)
                destination.write_bytes(b"ipxe")
                return b"ipxe"

            with patch("scripts.smoke.executor._fetch_file", side_effect=fake_fetch):
                executor._sync_boot_root(plan, reporter)

            self.assertTrue((plan.request.boot_root / "EFI" / "BOOT" / "BOOTX64.EFI").exists())
            self.assertFalse((plan.request.run_dir / "grub.cfg").exists())


if __name__ == "__main__":
    unittest.main()
