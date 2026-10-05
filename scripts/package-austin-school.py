#!/usr/bin/env python3
"""Build one compact, reproducible Austin School Windows handoff."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path


HERE = Path(__file__).resolve().parents[1]
RUNTIME = HERE / "austin-school"
DEFAULT_MIGRATION = Path.home() / "Documents/Windows-Migration/2026-09-01-compact/WINDOWS-MIGRATION"
SKIP = {".git", "target", "dist", ".vercel", ".DS_Store", "__pycache__", "austin-school"}
MAX_ZIP_BYTES = 100_000_000


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def copy_filtered(source: Path, destination: Path, excluded: set[str] | None = None) -> None:
    excluded = SKIP if excluded is None else excluded
    if source.is_symlink():
        raise ValueError(f"refusing to package symlink: {source}")
    if source.is_dir():
        destination.mkdir(parents=True, exist_ok=True)
        for child in source.iterdir():
            if child.name in excluded or child.suffix.lower() in (".zip", ".log"):
                continue
            copy_filtered(child, destination / child.name, excluded)
    else:
        name = source.name.lower()
        if name == ".env" or (name.startswith(".env.") and name != ".env.example"):
            raise ValueError(f"refusing to package secret environment file: {source}")
        blob = source.read_bytes()
        code = source.suffix.lower() in {".py", ".rs", ".sh", ".ps1"}
        template = name == ".env.example"
        if not code and not template and (b"BEGIN PRIVATE KEY" in blob or re.search(rb"(?:access_token|refresh_token|api_key|password|secret)\s*[:=]\s*[^\s]{20,}", blob, re.I)):
            raise ValueError(f"possible live credential in package input: {source}")
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination)


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def build_seed(migration: Path, output: Path) -> dict:
    with tempfile.TemporaryDirectory(prefix="austin-school-seed-") as temp:
        temp_root = Path(temp) / "workspace"
        runtime = RUNTIME / "school.py"
        exported = Path(temp) / "seed.jsonl"
        subprocess.run([sys.executable, str(runtime), "--root", str(temp_root), "import", str(migration)], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        subprocess.run([sys.executable, str(runtime), "--root", str(temp_root), "ingest", str(RUNTIME / "recipes.jsonl")], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        subprocess.run([sys.executable, str(runtime), "--root", str(temp_root), "export", str(exported)], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        seed = output / "seed" / "austin-school-seed.aspack"
        seed.parent.mkdir(parents=True, exist_ok=True)
        payload = exported.read_bytes()
        with zipfile.ZipFile(seed, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            archive.writestr("manifest.json", json.dumps({"format": "austin.school.seed.v1", "schema": "austin.school.db.v1", "records": payload.count(b"\n"), "sha256": digest(payload)}, sort_keys=True, separators=(",", ":")))
            archive.writestr("seed.jsonl", payload)
        return {"path": str(seed), "sha256": digest(seed.read_bytes()), "bytes": seed.stat().st_size}


def zip_tree(root: Path, destination: Path) -> None:
    files = sorted(path for path in root.rglob("*") if path.is_file())
    with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for path in files:
            name = path.relative_to(root).as_posix()
            info = zipfile.ZipInfo(name, (2020, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            archive.writestr(info, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--migration-root", type=Path, default=DEFAULT_MIGRATION)
    parser.add_argument("--output-dir", type=Path, default=HERE / "dist")
    args = parser.parse_args()
    migration = args.migration_root.expanduser().resolve()
    if not (migration / "migration/manifest.jsonl").is_file():
        raise SystemExit(f"legacy migration root is missing migration/manifest.jsonl: {migration}")
    args.output_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="austin-school-bundle-") as temp:
        stage = Path(temp) / "AUSTIN-SCHOOL-WINDOWS-MIGRATION"
        stage.mkdir()
        (stage / "app").mkdir()
        for name in ("START-HERE.md", "WINDOWS-CODEX-BOOTSTRAP.md", "INSTALL-WINDOWS.ps1", "BUILD-WINDOWS.ps1"):
            shutil.copy2(RUNTIME / name, stage / name)
        write(stage / ".mcp.json", json.dumps({"mcpServers": {"austin-school": {"title": "Austin School", "description": "Local-first school state and evidence", "cwd": ".", "command": "app/school.cmd", "args": ["mcp"]}}}, indent=2) + "\n")
        copy_filtered(RUNTIME / "docs", stage / "docs")
        copy_filtered(RUNTIME / "skills", stage / "skills", SKIP - {"austin-school"})
        copy_filtered(RUNTIME / "tests", stage / "tests")
        for name in ("school.py", "school.cmd", "school.ps1", "README.md", "schema.sql", "recipes.jsonl"):
            shutil.copy2(RUNTIME / name, stage / "app" / name)
        copy_filtered(HERE, stage / "source" / "canvas-for-agents", SKIP | {"austin-school"})
        copy_filtered(migration, stage / "corpus" / "legacy")
        releases = sorted(HERE.glob("dist/*-plugin.zip"))
        if not releases:
            raise SystemExit("no standalone Canvas plugin release found under dist/")
        (stage / "plugin").mkdir()
        shutil.copy2(releases[-1], stage / "plugin" / "CANVAS-FOR-AGENTS-WINDOWS.zip")
        write(stage / "plugin" / "CANVAS-INSTALL-WINDOWS.md", "The standalone Canvas source/plugin ZIP is bundled here. Extract it and follow its INSTALL.md, then use BUILD-WINDOWS.ps1 for a local Windows build.\n")
        build_seed(migration, stage)
        write(stage / "migration" / "README.md", "Legacy v0 is under corpus/legacy. Use the manifest and seed first; Mac paths are provenance only.\n")
        write(stage / "recovery" / "README.md", "Keep the source ZIP and optional recovery archives until Windows validation passes. Run school backup before major imports.\n")
        # The checksum file intentionally excludes itself; the ZIP hash is emitted beside the ZIP.
        hashes = []
        for path in sorted(p for p in stage.rglob("*") if p.is_file()):
            hashes.append(f"{digest(path.read_bytes())}  {path.relative_to(stage).as_posix()}")
        write(stage / "SHA256SUMS.txt", "\n".join(hashes) + "\n")
        destination = args.output_dir / "AUSTIN-SCHOOL-WINDOWS-MIGRATION.zip"
        zip_tree(stage, destination)
    if destination.stat().st_size >= MAX_ZIP_BYTES:
        raise SystemExit(f"migration ZIP is {destination.stat().st_size} bytes; it must stay below {MAX_ZIP_BYTES}")
    with tempfile.TemporaryDirectory(prefix="austin-school-smoke-") as smoke:
        smoke_root = Path(smoke)
        with zipfile.ZipFile(destination) as archive:
            archive.extractall(smoke_root)
        staged = smoke_root / "app" / "school.py"
        workspace = smoke_root / "smoke-workspace"
        subprocess.run([sys.executable, str(staged), "--root", str(workspace), "ingest", str(smoke_root / "seed" / "austin-school-seed.aspack")], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        subprocess.run([sys.executable, str(staged), "--root", str(workspace), "--json", "doctor"], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        subprocess.run([sys.executable, str(staged), "--root", str(workspace), "--json", "recipes"], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        subprocess.run([sys.executable, "-m", "unittest", "discover", "-s", str(smoke_root / "tests")], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=smoke_root)
    checksum = digest(destination.read_bytes())
    (args.output_dir / "AUSTIN-SCHOOL-WINDOWS-MIGRATION.zip.sha256").write_text(f"{checksum}  {destination.name}\n", encoding="utf-8")
    print(json.dumps({"zip": str(destination), "bytes": destination.stat().st_size, "sha256": checksum, "under_100mb": destination.stat().st_size < 100_000_000}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
