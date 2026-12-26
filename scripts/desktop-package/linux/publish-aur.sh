#!/usr/bin/env bash
# Run only in the AUR publication job. Input contains the three reviewed files per package.
set -euo pipefail
: "${AUR_EMAIL:?Set the public AUR maintainer email}" "${AUR_KNOWN_HOSTS:?Set the verified AUR host key}"
: "${AUR_SSH_PRIVATE_KEY:?Set the AUR publishing key}"
work=$(mktemp -d)
printf '%s\n' "$AUR_KNOWN_HOSTS" > "$work/known_hosts"
export GIT_SSH_COMMAND="ssh -o BatchMode=yes -o UserKnownHostsFile=$work/known_hosts"
eval "$(ssh-agent -s)"
trap 'ssh-agent -k >/dev/null; rm -rf "$work"' EXIT
printf '%s\n' "$AUR_SSH_PRIVATE_KEY" | tr -d '\r' | ssh-add -
unset AUR_SSH_PRIVATE_KEY

for recipe in "$1"/*-bin; do
  name=${recipe##*/}
  repo="$work/$name"
  git clone "ssh://aur@aur.archlinux.org/$name.git" "$repo"
  install -m644 "$recipe"/{PKGBUILD,.SRCINFO,dev.oneiron.native.desktop} "$repo/"
  git -C "$repo" add PKGBUILD .SRCINFO dev.oneiron.native.desktop
  if git -C "$repo" diff --quiet --cached; then
    echo "$name is up to date"
    continue
  fi
  git -C "$repo" -c user.name="$AUR_USERNAME" -c user.email="$AUR_EMAIL" commit -m "Update $name to $TAG-$REVISION"
  git -C "$repo" push origin HEAD:refs/heads/master
done
