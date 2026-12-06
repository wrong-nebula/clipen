"""Zero-dependency Python helper for running Clipen in air-gapped sandboxes.

Works out of the box in ChatGPT Code Interpreter, AWS Lambda (Python / Layers),
Google Colab, Modal, E2B, and offline Linux/macOS containers where a static `clipen`
binary is bundled.

Example (after extracting `clipen-sandbox-linux-x86_64.zip`):
    import sys, zipfile
    zipfile.ZipFile("/mnt/data/clipen-sandbox-linux-x86_64.zip").extractall("/tmp/clipen_kit")
    sys.path.insert(0, "/tmp/clipen_kit")
    import clipen

    diff = clipen.eval_pipe(
        'artboard(w=200, h=120, units="mm", bg="#0d1322");'
        'card = rect(140, 80, at=(30, 20)) | fillet(all, 14, shape="inverted") | fill("#1d4ed8");',
        svg="/mnt/data/card.svg",
        ai="/mnt/data/card.ai",
        png="/mnt/data/card.png",
    )
    print(diff)
"""

from __future__ import annotations

import os
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

_CACHED_BIN: str | None = None


def _is_runnable(path: Path) -> bool:
    if not path.is_file():
        return False
    try:
        res = subprocess.run(
            [str(path), "--version"],
            capture_output=True,
            text=True,
            timeout=10,
            check=False,
        )
        return res.returncode == 0
    except OSError:
        return False


def _ensure_executable(candidate: Path) -> str | None:
    if not candidate.is_file():
        return None
    try:
        mode = candidate.stat().st_mode
        if not (mode & stat.S_IXUSR):
            os.chmod(candidate, mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    except OSError:
        pass
    if _is_runnable(candidate):
        return str(candidate)

    # Fallback for noexec mounts (e.g. /mnt/data): copy to writable temp dir.
    tmp_bin = Path(tempfile.gettempdir()) / "clipen"
    try:
        if tmp_bin.resolve() != candidate.resolve():
            shutil.copy2(candidate, tmp_bin)
        os.chmod(tmp_bin, 0o755)
        if _is_runnable(tmp_bin):
            return str(tmp_bin)
    except OSError:
        pass
    return None


def find_binary(bin_path: str | os.PathLike[str] | None = None) -> str:
    """Locate a runnable `clipen` binary, copying out of noexec mounts if needed."""
    global _CACHED_BIN
    if bin_path is not None:
        resolved = _ensure_executable(Path(bin_path))
        if resolved:
            return resolved
        raise FileNotFoundError(f"Clipen binary at '{bin_path}' could not be executed.")

    if _CACHED_BIN and Path(_CACHED_BIN).is_file():
        return _CACHED_BIN

    here = Path(__file__).resolve().parent
    candidates: list[Path] = []
    if env_bin := os.environ.get("CLIPEN_BIN"):
        candidates.append(Path(env_bin))
    candidates.extend(
        [
            here / "clipen",
            here.parent / "target" / "release" / "clipen",
            Path(tempfile.gettempdir()) / "clipen",
            Path("/opt/bin/clipen"),
            Path("/mnt/data/clipen"),
        ]
    )
    if which := shutil.which("clipen"):
        candidates.append(Path(which))

    for cand in candidates:
        resolved = _ensure_executable(cand)
        if resolved:
            _CACHED_BIN = resolved
            return resolved

    raise FileNotFoundError(
        "Could not find a runnable `clipen` binary. Place `clipen` next to clipen.py, "
        "set CLIPEN_BIN, or pass bin_path=..."
    )


def spec(*, gbnf: bool = False, bin_path: str | os.PathLike[str] | None = None) -> str:
    """Return the compact Clipen-Pipe language spec or formal GBNF grammar."""
    args = [find_binary(bin_path), "spec"]
    if gbnf:
        args.append("--gbnf")
    res = subprocess.run(args, capture_output=True, text=True, check=False)
    if res.returncode != 0:
        raise RuntimeError((res.stderr or res.stdout).strip())
    return res.stdout


def eval_pipe(
    code: str,
    *,
    strict: bool = False,
    svg: str | os.PathLike[str] | None = None,
    ai: str | os.PathLike[str] | None = None,
    ai8: str | os.PathLike[str] | None = None,
    pdf: str | os.PathLike[str] | None = None,
    dxf: str | os.PathLike[str] | None = None,
    forma: str | os.PathLike[str] | None = None,
    png: str | os.PathLike[str] | None = None,
    audit: str | os.PathLike[str] | None = None,
    size: str = "800x600",
    bin_path: str | os.PathLike[str] | None = None,
) -> str:
    """Evaluate a Clipen-Pipe script and optionally export vector/raster outputs."""
    args = [find_binary(bin_path), "eval", "--size", size]
    if strict:
        args.append("--strict")
    for flag, val in (
        ("--svg", svg),
        ("--ai", ai),
        ("--ai8", ai8),
        ("--pdf", pdf),
        ("--dxf", dxf),
        ("--forma", forma),
        ("--png", png),
        ("--audit", audit),
    ):
        if val is not None:
            args.extend([flag, str(val)])

    res = subprocess.run(args, input=code, capture_output=True, text=True, check=False)
    if res.returncode != 0:
        detail = (res.stderr or res.stdout).strip()
        raise RuntimeError(f"clipen eval failed (exit {res.returncode}): {detail}")
    return res.stdout


def export_bytes(
    code: str,
    fmt: str = "svg",
    *,
    strict: bool = False,
    size: str = "800x600",
    bin_path: str | os.PathLike[str] | None = None,
) -> bytes:
    """Evaluate Clipen-Pipe and return exported bytes for any supported format."""
    with tempfile.TemporaryDirectory(prefix="clipen_") as tmp:
        out_dir = Path(tmp)
        args = [
            find_binary(bin_path),
            "eval",
            "--size",
            size,
            "--out",
            fmt,
            "--out-dir",
            str(out_dir),
        ]
        if strict:
            args.append("--strict")
        res = subprocess.run(args, input=code, capture_output=True, text=True, check=False)
        if res.returncode != 0:
            raise RuntimeError((res.stderr or res.stdout).strip())
        files = list(out_dir.iterdir())
        if not files:
            raise RuntimeError(f"clipen did not emit output for format '{fmt}'")
        return files[0].read_bytes()


def import_file(
    src: str | os.PathLike[str],
    *,
    out_formats: str = "svg,png",
    out_dir: str | os.PathLike[str] = ".",
    bin_path: str | os.PathLike[str] | None = None,
) -> str:
    """Import an existing `.ai` or `.svg` file and convert to target formats."""
    args = [
        find_binary(bin_path),
        "import",
        str(src),
        "--out",
        out_formats,
        "--out-dir",
        str(out_dir),
    ]
    res = subprocess.run(args, capture_output=True, text=True, check=False)
    if res.returncode != 0:
        raise RuntimeError((res.stderr or res.stdout).strip())
    return res.stdout


if __name__ == "__main__":
    binary = find_binary()
    proc = subprocess.run([binary, *sys.argv[1:]], check=False)
    sys.exit(proc.returncode)
