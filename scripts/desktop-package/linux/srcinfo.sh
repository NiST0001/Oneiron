#!/usr/bin/env bash
# Run as an ordinary user with Arch makepkg, before uploading the preview.
set -eu
for recipe in "$1"/*-bin/PKGBUILD; do
  (cd "${recipe%/*}" && makepkg --printsrcinfo > .SRCINFO)
done
