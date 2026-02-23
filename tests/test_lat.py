from __future__ import annotations

import subprocess
import sys


def _read_stdin_if_connected() -> bytes | None:
    if sys.stdin is None or sys.stdin.isatty():
        return None
    return sys.stdin.buffer.read()


def _xxd_dump(data: bytes, width: int = 16) -> str:
    if not data:
        return ""

    def to_ascii(byte: int) -> str:
        return chr(byte) if 0x20 <= byte <= 0x7E else "."

    lines: list[str] = []
    for offset in range(0, len(data), width):
        chunk = data[offset : offset + width]
        groups: list[str] = []
        for i in range(0, width, 2):
            if i + 1 < len(chunk):
                groups.append(f"{chunk[i]:02x}{chunk[i + 1]:02x}")
            elif i < len(chunk):
                groups.append(f"{chunk[i]:02x}")
            else:
                groups.append("")

        hex_part = " ".join(group.ljust(4) for group in groups)
        ascii_part = "".join(to_ascii(b) for b in chunk)
        lines.append(f"{offset:08x}: {hex_part}  {ascii_part}")

    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    stdin_bytes = _read_stdin_if_connected()

    try:
        completed = subprocess.run(
            ["lat", *argv],
            input=stdin_bytes,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        stdout_bytes = completed.stdout
        stderr_bytes = completed.stderr
        exit_code = completed.returncode
    except FileNotFoundError as e:
        stdout_bytes = b""
        stderr_bytes = f"FileNotFoundError: {e}".encode("utf-8", "backslashreplace")
        exit_code = 127

    sys.stdout.write(_xxd_dump(stdout_bytes))

    if exit_code != 0:
        if stdout_bytes and not stdout_bytes.endswith(b"\n"):
            sys.stdout.write("\n")
        sys.stdout.write(f"----\nexitcode: {exit_code}")
        if stderr_bytes:
            sys.stdout.write("\n----\nstderr bytes:\n")
            sys.stdout.write(_xxd_dump(stderr_bytes))

    return exit_code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
