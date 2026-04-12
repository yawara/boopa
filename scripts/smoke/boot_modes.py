from __future__ import annotations

from pathlib import Path


def startup_script(boot_mode: str, boot_filename: str | None) -> str | None:
    if boot_mode != "uefi":
        return None
    assert boot_filename is not None
    return f"fs0:\\EFI\\BOOT\\{boot_filename}\nfs1:\\EFI\\BOOT\\{boot_filename}\n"


def boot_media_args(
    boot_mode: str,
    lane: str,
    boot_root: Path,
    custom_iso: Path | None,
    *,
    arch: str,
    boot_drive_interface: str,
) -> list[str]:
    if lane == "custom-image":
        return [
            "-boot",
            "order=d,menu=off",
            "-drive",
            f"file={custom_iso},media=cdrom,if=ide,index=0",
        ]
    if boot_mode == "uefi":
        return [
            "-boot",
            "order=c,menu=off",
            "-drive",
            f"file=fat:rw:{boot_root},format=raw,if={boot_drive_interface},index=0",
        ]
    return [
        "-boot",
        "order=n,menu=off",
    ]


def requires_firmware(boot_mode: str) -> bool:
    return boot_mode == "uefi"
