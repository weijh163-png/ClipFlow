"""Build the optional Windows archive from verified inputs on a release machine."""

import argparse
import ast
import hashlib
import json
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile

AGENTS = "3a9171182304e87042743dde245c64922e04ed96"
DATA = "0121f1ed0fa44025c13f96cb8b03062b31fc3938"


def verify(path, digest):
    with path.open("rb") as file:
        actual = hashlib.file_digest(file, "sha256").hexdigest()
    if actual != digest.lower():
        raise ValueError(f"SHA-256 mismatch: {path}")


def source_files(archive, revision):
    prefix = archive.namelist()[0].split("/")[0]
    if not prefix.endswith((revision, revision[:7])):
        raise ValueError(f"Unexpected upstream source root: {prefix}")
    return prefix + "/"


def extract_data_functions(markdown):
    blocks = re.findall(r"^```python\s*\n(.*?)^```\s*$", markdown, re.M | re.S)
    helpers = next(block for block in blocks if "def _v39_http(" in block)
    tencent = next(block for block in blocks if "def tencent_kline(" in block)
    prefix = next(block for block in blocks if "def get_prefix(" in block)
    normalization = next(block for block in blocks if "def norm_ticker(" in block).split("# 用法", 1)[0]
    quote = next(block for block in blocks if "def tencent_quote(" in block).split("# 用法", 1)[0]
    calendar = next(block for block in blocks if "def trading_calendar(" in block)
    return "\n\n".join((prefix, normalization, helpers, tencent, quote, calendar))


def run(*args):
    subprocess.run(args, check=True)


def resolve_lock(dependencies, lock, report):
    run(sys.executable, "-m", "pip", "--isolated", "install", "--dry-run", "--ignore-installed",
        "--index-url", "https://pypi.org/simple", "--only-binary=:all:",
        "--report", str(report), "-r", str(dependencies))
    plan = json.loads(report.read_text(encoding="utf-8"))
    entries = []
    for wheel in plan["install"]:
        metadata = wheel["metadata"]
        name = metadata["name"]
        version = metadata["version"]
        digest = wheel["download_info"]["archive_info"]["hashes"]["sha256"]
        entries.append(f"{name}=={version} --hash=sha256:{digest}")
    lock.write_text("\n".join(sorted(entries, key=str.lower)) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("python", "agents", "data"):
        parser.add_argument(f"--{name}", required=True, type=Path)
        parser.add_argument(f"--{name}-sha256", required=True)
    parser.add_argument("--lock", required=True, type=Path)
    parser.add_argument("--resolve-lock", action="store_true")
    parser.add_argument("--wheelhouse", type=Path, help="Directory containing the locked Windows wheel files")
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if sys.version_info[:2] != (3, 12) or platform.system() != "Windows" or platform.machine() != "AMD64":
        raise ValueError("Build with a Windows x64 Python 3.12 release environment")
    for name in ("python", "agents", "data"):
        verify(getattr(args, name), getattr(args, name + "_sha256"))
    with tempfile.TemporaryDirectory() as temporary, zipfile.ZipFile(args.agents) as agents, zipfile.ZipFile(args.data) as data:
        staging = Path(temporary)
        python = staging / "python"
        vendor = python / "vendor"
        licenses = staging / "licenses"
        vendor.mkdir(parents=True)
        licenses.mkdir()
        with zipfile.ZipFile(args.python) as runtime:
            runtime.extractall(python)
        pth = python / "python312._pth"
        if not pth.is_file() or not (python / "python.exe").is_file():
            raise ValueError("Use the official Windows x64 Python 3.12 embeddable distribution")
        with pth.open("a", encoding="utf-8") as file:
            file.write("\nvendor\nLib/site-packages\n")

        agent_root = source_files(agents, AGENTS)
        data_root = source_files(data, DATA)
        metadata = tomllib.loads(agents.read(agent_root + "pyproject.toml").decode("utf-8"))
        for member in agents.infolist():
            if not member.filename.startswith(agent_root + "tradingagents/") or member.is_dir():
                continue
            relative = Path(member.filename.removeprefix(agent_root))
            if relative.is_absolute() or ".." in relative.parts:
                raise ValueError("Invalid upstream file path")
            target = vendor / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(agents.read(member))
        (licenses / "TradingAgents-astock.txt").write_bytes(agents.read(agent_root + "LICENSE"))
        for notice in ("NOTICE", "NOTICE.txt"):
            if agent_root + notice in agents.namelist():
                (licenses / notice).write_bytes(agents.read(agent_root + notice))
        source = vendor / "a-stock-data"
        source.mkdir()
        (source / "LICENSE").write_bytes(data.read(data_root + "LICENSE"))
        markdown = data.read(data_root + "SKILL.md").decode("utf-8")
        (source / "SKILL.md").write_text(markdown, encoding="utf-8")
        snippet = extract_data_functions(markdown)
        ast.parse(snippet)
        (vendor / "stock_data_snippets.py").write_text(snippet, encoding="utf-8")
        cli = agents.read(agent_root + "cli/main.py").decode("utf-8")
        formatter = next(node for node in ast.parse(cli).body
                         if isinstance(node, ast.FunctionDef) and node.name == "save_report_to_disk")
        (vendor / "stock_native_report.py").write_text(
            "import datetime\nfrom pathlib import Path\n\n" + ast.get_source_segment(cli, formatter) + "\n", encoding="utf-8")

        dependencies = staging / "requirements.in"
        # The adapter does not import the CLI, web report viewer or backtester.
        excluded = {"streamlit", "fpdf2", "backtrader", "questionary", "typer", "rich"}
        dependencies.write_text("\n".join([
            dep for dep in metadata["project"]["dependencies"]
            if re.split(r"[<>=!~\[; ]", dep, maxsplit=1)[0] not in excluded
        ] + ["setuptools<82"]) + "\n", encoding="utf-8")
        if args.resolve_lock:
            report = staging / "pip-report.json"
            resolve_lock(dependencies, args.lock, report)
            report.unlink()
        package_source = (["--no-index", "--find-links", str(args.wheelhouse)] if args.wheelhouse
                          else ["--index-url", "https://pypi.org/simple"])
        run(sys.executable, "-m", "pip", "--isolated", "install",
            *package_source, "--require-hashes", "--only-binary=:all:",
            "--target", str(python / "Lib/site-packages"), "--no-compile", "-r", str(args.lock))
        shutil.copyfile(args.lock, staging / "requirements.lock")
        dependencies.unlink()
        (staging / "manifest.json").write_text(json.dumps({
            "schema": 1, "agents": AGENTS, "data": DATA,
            "sources": {name: getattr(args, name + "_sha256") for name in ("python", "agents", "data")},
        }), encoding="utf-8")
        with zipfile.ZipFile(args.output, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
            files = sorted(path for path in staging.rglob("*") if path.is_file())
            expanded = sum(path.stat().st_size for path in files)
            if expanded > 1024 ** 3:
                raise ValueError("Component exceeds the desktop installer's 1 GiB limit")
            for path in files:
                archive.write(path, path.relative_to(staging).as_posix())
        print(f"ZIP {args.output.stat().st_size:,} bytes, installed {expanded:,} bytes")
        with args.output.open("rb") as file:
            print("SHA-256", hashlib.file_digest(file, "sha256").hexdigest())


if __name__ == "__main__":
    main()
