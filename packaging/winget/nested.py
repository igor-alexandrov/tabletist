"""Check that a zip holds the program its winget manifest names.

    python3 packaging/winget/nested.py <installer.yaml> <url> <zip>

A portable program is found in its zip by the RelativeFilePath of the
installer whose InstallerUrl is <url>. That installer must name one, and the
zip must have a file of exactly that name. Prints the name. Reads the
manifests this repository renders, not any YAML: one `- Architecture:` starts
each installer.
"""

import sys
import zipfile


def programs(manifest, url):
    """The RelativeFilePath values of the installer at `url`."""
    installers = []
    inside = False
    for line in manifest.splitlines():
        if line.startswith("Installers:"):
            inside = True
        elif inside and line.startswith("- "):
            installers.append([])
        elif inside and not line.startswith(" "):
            inside = False
        if inside and installers:
            key, colon, value = line.strip().removeprefix("- ").partition(": ")
            if colon:
                installers[-1].append((key, value.strip().strip("'\"")))
    ours = [fields for fields in installers if ("InstallerUrl", url) in fields]
    if len(ours) != 1:
        sys.exit(f"{len(ours)} installers have the InstallerUrl {url}")
    return [value for key, value in ours[0] if key == "RelativeFilePath"]


def main():
    manifest, url, archive = sys.argv[1:]
    with open(manifest, encoding="utf-8") as file:
        named = programs(file.read(), url)
    if len(named) != 1 or not named[0]:
        sys.exit(f"the installer of {url} names {named or 'no program'}, not one program")
    name = named[0].replace("\\", "/")
    with zipfile.ZipFile(archive) as opened:
        if name not in opened.namelist() or name.endswith("/"):
            sys.exit(f"no {name} in {url}")
    print(name)


main()
