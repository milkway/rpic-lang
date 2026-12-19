#!/usr/bin/env python3
"""Point a Homebrew formula at a release: bump-formula.py FORMULA VERSION

Sets `version "…"`, moves every release URL to that version and replaces the
`sha256` that follows each `url` with the hash of the file the URL now names
(downloaded here, so a file that is not up fails the run). A URL may spell
the version out or use `#{version}`.
"""
import hashlib
import re
import sys
import urllib.request


def main() -> int:
    path, version = sys.argv[1], sys.argv[2].removeprefix("v")
    lines = open(path, encoding="utf-8").read().split("\n")
    if not any(re.match(r'\s*version "[^"]*"\s*$', line) for line in lines):
        sys.exit(f"{path}: no version line")
    pending = None  # the hash owed to the next sha256 line
    urls = 0
    for i, line in enumerate(lines):
        if re.match(r'\s*version "[^"]*"\s*$', line):
            lines[i] = re.sub(r'"[^"]*"', f'"{version}"', line)
            continue
        m = re.match(r'(\s*url ")([^"]+)(".*)$', line)
        if m:
            url = re.sub(r"/releases/download/v[0-9][^/]*/", f"/releases/download/v{version}/", m.group(2))
            lines[i] = m.group(1) + url + m.group(3)
            real = url.replace("#{version}", version)
            with urllib.request.urlopen(real) as response:
                pending = hashlib.sha256(response.read()).hexdigest()
            print(f"{pending}  {real}")
            urls += 1
            continue
        if re.match(r'\s*sha256 "[0-9a-f]{64}"', line):
            if pending is None:
                sys.exit(f"{path}:{i + 1}: a sha256 with no url before it")
            lines[i] = re.sub(r'"[0-9a-f]{64}"', f'"{pending}"', line)
            pending = None
    if pending is not None or urls == 0:
        sys.exit(f"{path}: a url with no sha256 after it, or no url at all")
    open(path, "w", encoding="utf-8").write("\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main())
