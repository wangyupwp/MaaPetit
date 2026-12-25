"""Bump the fork revision, or reset to r0 when adopting a newer upstream."""
import argparse
import json
from pathlib import Path
import re

from incremental import parse_semver_key

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", help="New upstream version, already in CHANGELOG.md")
    parser.add_argument("--note", required=True, help="First line of the fork release notes")
    args = parser.parse_args()
    config = ROOT / "build/fork-version.json"
    interface = ROOT / "interface.json"
    log = ROOT / "client/src/fork-changelog.md"
    data = json.loads(config.read_bytes())
    base = data["upstream"]
    old = f"{base}-r{data['revision']}" if data["revision"] else base
    revision = data["revision"] + 1
    if args.upstream:
        base = re.sub(r"-beta\.(\d+)", r"-beta\1", args.upstream.removeprefix("v"))
        n = r"(?:0|[1-9][0-9]*)"
        if not re.fullmatch(rf"{n}\.{n}\.{n}(?:-beta\.?{n}(?:-a{n})?|-rc\.{n})?", base):
            parser.error("Invalid upstream version")
        current, target = parse_semver_key(data["upstream"]), parse_semver_key(base)
        if target is None or current is None or target <= current:
            parser.error("Expected a newer upstream version")
        revision = 0
    official = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8-sig")
    headers = re.findall(r"^## \[v?([^\]]+)\]", official, re.M)
    if not any(parse_semver_key(h) in (parse_semver_key(base), parse_semver_key(re.sub(r"-a\d+$", "", base))) for h in headers):
        parser.error("Sync the upstream changelog first")
    if revision > 0xffffffff or not args.note.strip() or len(args.note.splitlines()) != 1:
        parser.error("Invalid revision or release note")
    version = f"{base}-r{revision}" if revision else base
    text = interface.read_bytes().decode()
    notes = log.read_bytes().decode()
    if json.loads(text)["version"] != old or f'"version": "{old}"' not in text or notes.split("## [", 1)[1].split("]")[0] != old:
        parser.error("Inconsistent fork version")
    newline = "\r\n" if "\r\n" in notes else "\n"
    section = f"## [{version}]\n\n### 更新内容\n\n- {args.note.strip()}\n\n".replace("\n", newline)
    log.write_bytes(notes.replace("## [", section + "## [", 1).encode())
    interface.write_bytes(text.replace(f'"version": "{old}"', f'"version": "{version}"', 1).encode())
    config.write_bytes((json.dumps({"upstream": base, "revision": revision}, indent=2) + "\n").encode())
    print(version)


if __name__ == "__main__":
    main()
