#!/usr/bin/env bash
# Renders the website's pictures (src/shots/mock/website.rs: every scene in
# every look) and writes them to assets/screenshots/ as lossless WebP. It
# needs a GPU (wgpu) and ImageMagick. Look at every picture before you push
# them: they show the Bookshop demo data, and they go to GitHub only once
# Igor has seen them. CARGO names the cargo to run (default: cargo).
# Pass a scene prefix to replace just those assets, e.g. pictures.sh neon-.
set -euo pipefail
cd "$(dirname "$0")/../.."
rm -rf target/shots/website
"${CARGO:-cargo}" test --locked --features shots --lib shots::mock::website::website -- --ignored --exact
for png in target/shots/website/*-"${1:-}"*.png; do
	name=$(basename "$png" .png)
	magick "$png" -strip -define webp:lossless=true -define webp:method=6 "assets/screenshots/$name.webp"
done
git status --short -- assets/screenshots
