from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any

from .models import SmokeError


_DEFAULT_MANIFEST: dict[str, Any] = {
    "supportedDistros": ["ubuntu", "fedora"],
    "supportedBootModes": ["uefi", "bios"],
    "supportedLanes": ["backend", "custom-image"],
    "supportedNetworkModes": ["user", "vmnet-host", "vde"],
    "supportedArchitectures": ["x86_64", "aarch64"],
    "archProfiles": {
        "x86_64": {
            "qemuBin": "qemu-system-x86_64",
            "qemuMachine": "q35",
            "networkDevice": "e1000",
            "uefiBootDriveInterface": "ide",
            "uefiBootFilename": "BOOTX64.EFI",
            "firmwareCodeCandidates": ["edk2-x86_64-code.fd", "OVMF_CODE.fd"],
            "firmwareVarsCandidates": ["edk2-i386-vars.fd", "OVMF_VARS.fd"],
            "preferredAccels": ["hvf", "kvm", "tcg"],
            "requiresHardwareAcceleration": False,
        },
        "aarch64": {
            "qemuBin": "qemu-system-aarch64",
            "qemuMachine": "virt",
            "networkDevice": "virtio-net-pci",
            "uefiBootDriveInterface": "virtio",
            "uefiBootFilename": "BOOTAA64.EFI",
            "firmwareCodeCandidates": ["edk2-aarch64-code.fd", "QEMU_EFI.fd"],
            "firmwareVarsCandidates": ["edk2-arm-vars.fd", "QEMU_VARS.fd"],
            "preferredAccels": ["hvf", "kvm", "tcg"],
            "requiresHardwareAcceleration": False,
        },
    },
    "targets": {
        "ubuntu:uefi:x86_64": {
            "title": "ubuntu uefi x86_64 smoke",
            "bootloaderSeedName": "grubx64.efi",
            "probePaths": [
                "ubuntu/uefi/grubx64.efi",
                "ubuntu/uefi/grub.cfg",
                "ubuntu/uefi/kernel",
                "ubuntu/uefi/initrd",
                "ubuntu/uefi/live-server.iso",
            ],
            "bootSyncPaths": ["ubuntu/uefi/grubx64.efi", "ubuntu/uefi/grub.cfg"],
            "httpEvidencePath": "ubuntu/uefi/live-server.iso",
        },
        "ubuntu:uefi:aarch64": {
            "title": "ubuntu uefi aarch64 smoke",
            "bootloaderSeedName": "grubaa64.efi",
            "probePaths": [
                "ubuntu/uefi/grubaa64.efi",
                "ubuntu/uefi/grub.cfg",
                "ubuntu/uefi/kernel",
                "ubuntu/uefi/initrd",
                "ubuntu/uefi/live-server.iso",
            ],
            "bootSyncPaths": ["ubuntu/uefi/grubaa64.efi", "ubuntu/uefi/grub.cfg"],
            "httpEvidencePath": "ubuntu/uefi/live-server.iso",
        },
        "fedora:uefi:x86_64": {
            "title": "fedora uefi x86_64 smoke",
            "bootloaderSeedName": "shimx64.efi",
            "probePaths": [
                "fedora/uefi/shimx64.efi",
                "fedora/uefi/grubx64.efi",
                "fedora/uefi/grub.cfg",
                "fedora/uefi/kernel",
                "fedora/uefi/initrd",
                "fedora/uefi/kickstart/ks.cfg",
            ],
            "bootSyncPaths": [
                "fedora/uefi/shimx64.efi",
                "fedora/uefi/grubx64.efi",
                "fedora/uefi/grub.cfg",
            ],
            "httpEvidencePath": "fedora/uefi/kickstart/ks.cfg",
        },
        "fedora:uefi:aarch64": {
            "title": "fedora uefi aarch64 smoke",
            "bootloaderSeedName": "shimaa64.efi",
            "probePaths": [
                "fedora/uefi/shimaa64.efi",
                "fedora/uefi/grubaa64.efi",
                "fedora/uefi/grub.cfg",
                "fedora/uefi/kernel",
                "fedora/uefi/initrd",
                "fedora/uefi/kickstart/ks.cfg",
            ],
            "bootSyncPaths": [
                "fedora/uefi/shimaa64.efi",
                "fedora/uefi/grubaa64.efi",
                "fedora/uefi/grub.cfg",
            ],
            "httpEvidencePath": "fedora/uefi/kickstart/ks.cfg",
        },
        "ubuntu:bios:x86_64": {
            "title": "ubuntu bios x86_64 smoke",
            "bootloaderSeedName": None,
            "probePaths": [
                "ubuntu/bios/lpxelinux.0",
                "ubuntu/bios/kernel",
                "ubuntu/bios/initrd",
            ],
            "bootSyncPaths": [],
            "httpEvidencePath": None,
        },
        "fedora:bios:x86_64": {
            "title": "fedora bios x86_64 smoke",
            "bootloaderSeedName": None,
            "probePaths": [
                "fedora/bios/pxelinux.0",
                "fedora/bios/kernel",
                "fedora/bios/initrd",
            ],
            "bootSyncPaths": [],
            "httpEvidencePath": None,
        },
    },
    "supportMatrix": [
        {"distro": "ubuntu", "bootMode": "uefi", "lane": "backend", "arch": "x86_64"},
        {"distro": "ubuntu", "bootMode": "uefi", "lane": "backend", "arch": "aarch64"},
        {"distro": "ubuntu", "bootMode": "bios", "lane": "backend", "arch": "x86_64"},
        {"distro": "fedora", "bootMode": "uefi", "lane": "backend", "arch": "x86_64"},
        {"distro": "fedora", "bootMode": "uefi", "lane": "backend", "arch": "aarch64"},
        {"distro": "fedora", "bootMode": "bios", "lane": "backend", "arch": "x86_64"},
        {"distro": "ubuntu", "bootMode": "uefi", "lane": "custom-image", "arch": "x86_64"},
    ],
}

_MANIFEST_ENV = "SMOKE_BOOT_MANIFEST"
_MANIFEST_CANDIDATES = (
    "recipes.json",
    "smoke-support-matrix.json",
    "boot-manifest.json",
    "uefi-assets.json",
)


def _key(distro: str, boot_mode: str, arch: str) -> str:
    return f"{distro}:{boot_mode}:{arch}"


def _candidate_paths(repo_root: Path) -> list[Path]:
    paths: list[Path] = []
    env_path = os.environ.get(_MANIFEST_ENV)
    if env_path:
        paths.append(Path(env_path))
    data_dir = repo_root / "crates" / "boot-recipe" / "data"
    for name in _MANIFEST_CANDIDATES:
        paths.append(data_dir / name)
    return paths


def load_manifest(repo_root: Path) -> tuple[dict[str, Any], str]:
    for path in _candidate_paths(repo_root):
        if path.is_file():
            payload = json.loads(path.read_text())
            if isinstance(payload, list):
                return _from_boot_recipe(payload), str(path)
            return payload, str(path)
    return _DEFAULT_MANIFEST, "fallback:scripts/smoke/manifest.py"


def _from_boot_recipe(recipes: list[dict[str, Any]]) -> dict[str, Any]:
    targets: dict[str, Any] = {}
    support_matrix: list[dict[str, Any]] = []
    supported_distros = []
    supported_boot_modes = []
    supported_architectures = []
    for recipe in recipes:
        distro = recipe["distro"]
        boot_mode = recipe["bootMode"]
        arch = recipe["arch"]
        if distro not in supported_distros:
            supported_distros.append(distro)
        if boot_mode not in supported_boot_modes:
            supported_boot_modes.append(boot_mode)
        if arch not in supported_architectures:
            supported_architectures.append(arch)
        key = _key(distro, boot_mode, arch)
        asset_paths = [asset["relativePath"] for asset in recipe["assets"]]
        bootloader_seed = None
        if boot_mode == "uefi":
            if distro == "ubuntu":
                bootloader_seed = next(
                    (Path(path).name for path in asset_paths if path.endswith(".efi")),
                    None,
                )
            elif distro == "fedora":
                bootloader_seed = next(
                    (Path(path).name for path in asset_paths if "bootaa64.efi" in path or "shimx64.efi" in path),
                    None,
                )
        http_evidence = None
        if distro == "ubuntu" and boot_mode == "uefi":
            http_evidence = "ubuntu/uefi/live-server.iso"
        elif distro == "fedora" and boot_mode == "uefi":
            http_evidence = "fedora/uefi/kickstart/ks.cfg"
        probe_paths = list(asset_paths)
        if http_evidence and http_evidence not in probe_paths:
            probe_paths.append(http_evidence)
        boot_sync_paths = []
        if boot_mode == "uefi":
            boot_sync_paths = [path for path in asset_paths if path.endswith(".efi")]
            if distro in {"ubuntu", "fedora"}:
                boot_sync_paths.append(f"{distro}/uefi/grub.cfg")
        targets[key] = {
            "title": f"{distro} {boot_mode} {arch} smoke",
            "bootloaderSeedName": bootloader_seed,
            "probePaths": probe_paths,
            "bootSyncPaths": boot_sync_paths,
            "httpEvidencePath": http_evidence,
        }
        support_matrix.append(
            {"distro": distro, "bootMode": boot_mode, "lane": "backend", "arch": arch}
        )

    support_matrix.append(
        {"distro": "ubuntu", "bootMode": "uefi", "lane": "custom-image", "arch": "x86_64"}
    )

    data = dict(_DEFAULT_MANIFEST)
    data["supportedDistros"] = supported_distros
    data["supportedBootModes"] = supported_boot_modes
    data["supportedArchitectures"] = supported_architectures
    data["targets"] = targets
    data["supportMatrix"] = support_matrix
    return data


def arch_profile(manifest: dict[str, Any], arch: str) -> dict[str, Any]:
    try:
        return manifest["archProfiles"][arch]
    except KeyError as error:
        raise SmokeError(f"unsupported arch: {arch}") from error


def target_profile(manifest: dict[str, Any], distro: str, boot_mode: str, arch: str) -> dict[str, Any]:
    key = _key(distro, boot_mode, arch)
    try:
        return manifest["targets"][key]
    except KeyError as error:
        raise SmokeError(
            f"no manifest target profile for distro={distro} boot_mode={boot_mode} arch={arch}"
        ) from error


def supports_target(
    manifest: dict[str, Any],
    *,
    distro: str,
    boot_mode: str,
    lane: str,
    arch: str,
) -> bool:
    return any(
        item["distro"] == distro
        and item["bootMode"] == boot_mode
        and item["lane"] == lane
        and item["arch"] == arch
        for item in manifest["supportMatrix"]
    )


def boot_sync_paths(
    manifest: dict[str, Any],
    *,
    distro: str,
    boot_mode: str,
    arch: str,
) -> list[str]:
    return list(target_profile(manifest, distro, boot_mode, arch)["bootSyncPaths"])


def probe_paths(
    manifest: dict[str, Any],
    *,
    distro: str,
    boot_mode: str,
    arch: str,
    installer_automation: str,
) -> list[str]:
    paths = list(target_profile(manifest, distro, boot_mode, arch)["probePaths"])
    if installer_automation == "off":
        if distro == "fedora":
            paths = [path for path in paths if path != "fedora/uefi/kickstart/ks.cfg"]
    return paths


def http_evidence_path(
    manifest: dict[str, Any],
    *,
    distro: str,
    boot_mode: str,
    arch: str,
    installer_automation: str,
) -> str | None:
    value = target_profile(manifest, distro, boot_mode, arch)["httpEvidencePath"]
    if installer_automation == "off" and distro == "fedora":
        return None
    return value


def bootloader_seed_name(
    manifest: dict[str, Any],
    *,
    distro: str,
    boot_mode: str,
    arch: str,
) -> str | None:
    return target_profile(manifest, distro, boot_mode, arch)["bootloaderSeedName"]


def title(manifest: dict[str, Any], *, distro: str, boot_mode: str, lane: str, arch: str) -> str:
    if lane == "custom-image":
        return f"ubuntu uefi custom-image {arch} smoke"
    return target_profile(manifest, distro, boot_mode, arch)["title"]
