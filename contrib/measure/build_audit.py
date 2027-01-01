"""Export pinned sources, build each program and record its identity. Run from the repo root."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tomllib

ROOT = Path("target/phase481")
REFS = ("v0.11.2", "v2026.12.2", "v2026.12.3")


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", help="commit to compare against the three releases")
    args = parser.parse_args()
    ROOT.mkdir(parents=True, exist_ok=False)
    manifest = {}
    for ref in (*REFS, "HEAD"):
        revision = args.candidate if ref == "HEAD" else ref
        commit = output("git", "rev-parse", "--verify", revision + "^{commit}")
        source = ROOT / ref
        source.mkdir()
        with subprocess.Popen(["git", "archive", commit], stdout=subprocess.PIPE) as export:
            subprocess.run(["tar", "-x", "-C", source], stdin=export.stdout, check=True)
            if export.wait():
                raise RuntimeError(f"archive failed for {ref}")
        package = tomllib.loads((source / "Cargo.toml").read_text())
        target = ROOT / ("build-" + ref)
        binaries = {}
        for program in ("tabletist", "tabletist-cli"):
            if ref == "v0.11.2" and program == "tabletist-cli":
                continue
            command = ["cargo", "build", "--manifest-path", str(source / "Cargo.toml"),
                       "-j16", "--locked", "--release", "--target-dir", str(target),
                       "-p", program, "--bin", program]
            subprocess.run(command, check=True)
            exe = target / "release" / program
            binaries[program] = dict(path=str(exe), sha256=digest(exe), bytes=exe.stat().st_size,
                                     command=command, libraries=sorted(
                                         line.split()[0] for line in output("ldd", exe).splitlines()
                                         if "=>" in line))
        manifest[ref] = dict(commit=commit, version=package["workspace"]["package"]["version"],
                             lock_sha256=digest(source / "Cargo.lock"), binaries=binaries,
                             profile=package["profile"]["release"], rustc=output("rustc", "-vV"))
    (ROOT / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main()
