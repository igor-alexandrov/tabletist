#!/bin/bash
# Open the pull request that adds one release to microsoft/winget-pkgs, with
# komac, from the token owner's fork of winget-pkgs. komac does not make the
# fork: fork microsoft/winget-pkgs once with the token's account
# (`gh repo fork microsoft/winget-pkgs --clone=false`), or this fails:
#
#   GITHUB_TOKEN=<classic token, public_repo> packaging/winget/komac.sh <version>
#
# komac copies the newest version's manifests in winget-pkgs and replaces
# the installers with this release's two, analysed from the downloads. So
# the package has to be there already: its first version is submitted by
# hand (render.sh). Until then, and for a version already there, this says
# so and does nothing. komac is a pinned release, checked against its
# SHA-256 before it runs. Linux x86_64 only, as the release runs it.
set -euo pipefail

version="$1"
: "${GITHUB_TOKEN:?GITHUB_TOKEN must be a classic token with public_repo}"
id=Tabletist.Tabletist
komac_version=2.17.2
komac_sha256=b03b020eec98acfb0b53e284a6e21815b884be33de6785b97e7a120f0e748966
release="https://github.com/igor-alexandrov/tabletist/releases/download/v${version}"

# The versions winget-pkgs has. A 404 means the package is not there yet.
if ! versions="$(GH_TOKEN="$GITHUB_TOKEN" gh api \
  repos/microsoft/winget-pkgs/contents/manifests/t/Tabletist/Tabletist --jq '.[].name' 2>&1)"; then
  if grep -q 'HTTP 404' <<<"$versions"; then
    echo "::notice::${id} is not in microsoft/winget-pkgs yet; submit its first version by hand (packaging/winget/render.sh)."
    exit 0
  fi
  echo "$versions" >&2
  exit 1
fi
if grep -qx "$version" <<<"$versions"; then
  echo "::notice::microsoft/winget-pkgs already has ${id} ${version}."
  exit 0
fi

# komac opens its branch in <token owner>/winget-pkgs and fails late
# without it, so say what is missing first.
owner="$(GH_TOKEN="$GITHUB_TOKEN" gh api user --jq .login)"
parent="$(GH_TOKEN="$GITHUB_TOKEN" gh api "repos/${owner}/winget-pkgs" --jq '.parent.full_name // ""' 2>/dev/null)" || parent=""
if [ "$parent" != microsoft/winget-pkgs ]; then
  echo "::error::${owner}/winget-pkgs is not a fork of microsoft/winget-pkgs; komac opens the pull request from it. Fork it once with that account (gh repo fork microsoft/winget-pkgs --clone=false) and re-run this job."
  exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl --fail --location --retry 3 --silent --show-error \
  "https://github.com/russellbanks/Komac/releases/download/v${komac_version}/komac-${komac_version}-x86_64-unknown-linux-gnu.tar.gz" \
  --output "$work/komac.tar.gz"
echo "$komac_sha256  $work/komac.tar.gz" | sha256sum --check --strict
tar -xzf "$work/komac.tar.gz" -C "$work" komac

# komac reads the token from GITHUB_TOKEN; it is never on a command line.
"$work/komac" update "$id" --version "$version" \
  --urls "$release/tabletist-v${version}-x86_64-pc-windows-msvc-setup.exe" \
  "$release/tabletist-v${version}-aarch64-pc-windows-msvc-setup.exe" \
  --release-notes-url "https://github.com/igor-alexandrov/tabletist/releases/tag/v${version}" \
  --submit
