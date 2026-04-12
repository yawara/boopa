from __future__ import annotations

import os
import platform

from . import manifest
from .models import SmokeError, SupportStatus


def support_status(
    *,
    repo_root,
    distro: str,
    boot_mode: str,
    lane: str,
    network_mode: str,
    arch: str,
    qemu_accel: str | None = None,
) -> SupportStatus:
    data, source = manifest.load_manifest(repo_root)

    if distro not in data["supportedDistros"]:
        raise SmokeError(f"unsupported distro: {distro}")
    if boot_mode not in data["supportedBootModes"]:
        raise SmokeError(f"unsupported boot mode: {boot_mode}")
    if lane not in data["supportedLanes"]:
        raise SmokeError(f"unsupported smoke lane: {lane}")
    if network_mode not in data["supportedNetworkModes"]:
        raise SmokeError(f"unsupported SMOKE_NETWORK_MODE: {network_mode}")
    if arch not in data["supportedArchitectures"]:
        raise SmokeError(f"unsupported arch: {arch}")
    if arch == "aarch64" and boot_mode == "bios":
        raise SmokeError("aarch64 backend smoke does not support bios boot")
    if arch == "aarch64" and lane == "custom-image":
        raise SmokeError("aarch64 custom-image smoke is not supported")
    if not manifest.supports_target(
        data,
        distro=distro,
        boot_mode=boot_mode,
        lane=lane,
        arch=arch,
    ):
        raise SmokeError(
            f"unsupported smoke target: distro={distro} boot_mode={boot_mode} lane={lane} arch={arch}"
        )

    if lane == "custom-image":
        return SupportStatus(
            plan_supported=True,
            execution_ready=True,
            level="verified",
            notes=[
                "custom-image remains an Ubuntu UEFI x86_64-only lane",
                "boopa is not started for the custom-image lane",
                f"support policy source: {source}",
            ],
        )

    if _ubuntu_arm64_hvf_is_blocked_on_this_host(
        distro=distro,
        boot_mode=boot_mode,
        arch=arch,
        qemu_accel=qemu_accel,
    ):
        return SupportStatus(
            plan_supported=True,
            execution_ready=False,
            level="blocked",
            notes=[
                f"formal support matrix includes {distro} {boot_mode} {arch}",
                f"support policy source: {source}",
                "this Darwin arm64 host uses 16 KiB pages and HVF cannot boot Ubuntu's 64 KiB-granule arm64 live kernel",
                "use a host/accelerator that exposes 64 KiB granule support or run the target on Linux/KVM instead",
            ],
        )

    level = "verified"
    execution_ready = True
    notes = [
        f"formal support matrix includes {distro} {boot_mode} {arch}",
        f"support policy source: {source}",
        f"network lane {network_mode} is modeled explicitly",
    ]

    if boot_mode == "bios":
        level = "planned"
        execution_ready = False
        notes.append("BIOS planning is explicit, but live execution is not yet verified on this host")

    if distro == "arch" and boot_mode == "uefi":
        level = "planned"
        execution_ready = False
        notes.append(
            "Arch UEFI still needs a dedicated boot path; the current firmware-carrier flow reaches the UEFI shell but the official ipxe-arch.efi returns Unsupported when launched from local media"
        )

    if arch == "aarch64":
        notes.append("aarch64 prefers hardware acceleration; tcg fallback is allowed but may be much slower")

    if network_mode == "user":
        notes.append("user networking remains a debug/support path and is not boopa-origin DHCP acceptance")
    elif network_mode == "vmnet-host":
        if level == "verified":
            level = "experimental"
        notes.append("vmnet-host may fail on hosts without vmnet entitlements")
    elif network_mode == "vde":
        notes.append("vde is the preferred mac-host guest-path acceptance lane")

    return SupportStatus(
        plan_supported=True,
        execution_ready=execution_ready,
        level=level,
        notes=notes,
    )


def _ubuntu_arm64_hvf_is_blocked_on_this_host(
    *,
    distro: str,
    boot_mode: str,
    arch: str,
    qemu_accel: str | None,
) -> bool:
    if distro != "ubuntu" or boot_mode != "uefi" or arch != "aarch64" or qemu_accel != "hvf":
        return False
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        return False
    try:
        return os.sysconf("SC_PAGESIZE") == 16 * 1024
    except (ValueError, OSError, AttributeError):
        return False
