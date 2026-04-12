from __future__ import annotations

import os
import sys
import time
from dataclasses import dataclass
from typing import TextIO


_COLORS = {
    "HARNESS": "\033[36m",
    "QEMU": "\033[35m",
    "BACKEND": "\033[34m",
    "ASSET": "\033[33m",
    "SUMMARY": "\033[32m",
    "ERROR": "\033[31m",
}
_RESET = "\033[0m"
_SPINNER = "|/-\\"


def _supports_color(stream: TextIO) -> bool:
    if os.environ.get("NO_COLOR"):
        return False
    return bool(getattr(stream, "isatty", lambda: False)())


def format_console_line(source: str, message: str, *, color: bool | None = None) -> str:
    if color is None:
        color = _supports_color(sys.stdout)
    marker = f"[{source}]"
    if color:
        prefix = f"{_COLORS.get(source, '')}{marker}{_RESET}"
    else:
        prefix = marker
    return f"{prefix} {message}"


def render_summary_line(
    *,
    distro: str,
    arch: str,
    accel: str,
    installer_automation: str,
    outcome: str,
) -> str:
    return (
        f"distro={distro} arch={arch} accel={accel} "
        f"installer={installer_automation} outcome={outcome}"
    )


@dataclass
class ConsoleReporter:
    stream: TextIO = sys.stdout

    def __post_init__(self) -> None:
        self.color = _supports_color(self.stream)
        self._transient_active = False

    def _clear_transient(self) -> None:
        if not self._transient_active:
            return
        self.stream.write("\r\033[2K")
        self.stream.flush()
        self._transient_active = False

    def emit(self, source: str, message: str) -> None:
        self._clear_transient()
        self.stream.write(format_console_line(source, message, color=self.color) + "\n")
        self.stream.flush()

    def phase(self, phase: str, message: str) -> None:
        self.emit("HARNESS", f"{phase}: {message}")

    def progress(self, source: str, label: str, index: int, total: int, detail: str) -> None:
        self.emit(source, f"{label} {index}/{total} {detail}")

    def pending(self, source: str, message: str, *, started_at: float) -> None:
        if not getattr(self.stream, "isatty", lambda: False)():
            self.emit(source, message)
            return

        elapsed = max(0, int(time.monotonic() - started_at))
        width = 12
        position = elapsed % width
        bar = "".join("=" if idx == position else "-" for idx in range(width))
        spinner = _SPINNER[elapsed % len(_SPINNER)]
        line = format_console_line(
            source,
            f"{message} {spinner} [{bar}] {elapsed:>3}s",
            color=self.color,
        )
        self.stream.write("\r\033[2K" + line)
        self.stream.flush()
        self._transient_active = True

    def summary(
        self,
        *,
        distro: str,
        arch: str,
        accel: str,
        installer_automation: str,
        outcome: str,
    ) -> None:
        self.emit(
            "SUMMARY",
            render_summary_line(
                distro=distro,
                arch=arch,
                accel=accel,
                installer_automation=installer_automation,
                outcome=outcome,
            ),
        )
