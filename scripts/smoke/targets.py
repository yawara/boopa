from __future__ import annotations

from pathlib import Path

from . import manifest


DEFAULT_IDEAL_MARKERS = {
    ("ubuntu", "uefi"): "Reached target System Initialization|Ubuntu installer|Subiquity|Starting system log daemon",
    ("ubuntu", "bios"): "Booting Ubuntu|Loading kernel|Reached target System Initialization|Subiquity",
    ("fedora", "uefi"): "Reached target System Initialization|Starting Anaconda|anaconda:|Starting Kickstart|Installation complete",
    ("fedora", "bios"): "Starting Anaconda|anaconda:|Loading vmlinuz|PXELINUX|Installation complete",
    ("arch", "uefi"): "Linux version|:: running early hook|Starting systemd|Arch Linux install medium",
    ("arch", "bios"): "Linux version|PXELINUX|Arch Linux install medium",
}

DEFAULT_FALLBACK_MARKERS = (
    "Linux version|EFI stub:|Run /init as init process|Loading initial ramdisk|Freeing initrd memory"
)


def default_timeout(distro: str, boot_mode: str, arch: str) -> int:
    if distro == "arch":
        return 480 if boot_mode == "uefi" else 300
    if distro == "fedora":
        if boot_mode == "uefi":
            return 720 if arch == "aarch64" else 600
        return 300
    if boot_mode == "uefi" and arch == "aarch64":
        return 240
    return 180


def probe_paths(
    repo_root: Path,
    distro: str,
    boot_mode: str,
    arch: str,
    installer_automation: str,
) -> list[str]:
    data, _ = manifest.load_manifest(repo_root)
    return manifest.probe_paths(
        data,
        distro=distro,
        boot_mode=boot_mode,
        arch=arch,
        installer_automation=installer_automation,
    )


def boot_sync_paths(repo_root: Path, distro: str, boot_mode: str, arch: str) -> list[str]:
    data, _ = manifest.load_manifest(repo_root)
    return manifest.boot_sync_paths(data, distro=distro, boot_mode=boot_mode, arch=arch)


def bootloader_seed_name(repo_root: Path, distro: str, boot_mode: str, arch: str) -> str | None:
    data, _ = manifest.load_manifest(repo_root)
    return manifest.bootloader_seed_name(data, distro=distro, boot_mode=boot_mode, arch=arch)


def http_evidence_path(
    repo_root: Path,
    distro: str,
    boot_mode: str,
    arch: str,
    installer_automation: str,
) -> str | None:
    data, _ = manifest.load_manifest(repo_root)
    return manifest.http_evidence_path(
        data,
        distro=distro,
        boot_mode=boot_mode,
        arch=arch,
        installer_automation=installer_automation,
    )


def title(repo_root: Path, distro: str, boot_mode: str, lane: str, arch: str) -> str:
    data, _ = manifest.load_manifest(repo_root)
    return manifest.title(data, distro=distro, boot_mode=boot_mode, lane=lane, arch=arch)
