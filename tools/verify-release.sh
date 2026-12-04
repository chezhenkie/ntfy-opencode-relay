#!/usr/bin/env bash
# Verifies the staged release archives: the four binaries and the bundled ntfy
# archive for the right platform under native/, and the checksum chain from the
# pin through the inner archive to the ntfy binary.
#
# Usage: tools/verify-release.sh <version>
set -euo pipefail

version=${1:?usage: verify-release.sh <version>}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

pin=rust/crates/native/ntfy-pin.json
read_pin() { node -p "require('./$pin').$1"; }
ntfy=$(read_pin version)
windows=$(read_pin "assets.find(a=>a.os==='windows').file")
linux=$(read_pin "assets.find(a=>a.os==='linux').file")
linux_sha=$(read_pin "assets.find(a=>a.os==='linux').sha256")
linux_binary_sha=$(read_pin "assets.find(a=>a.os==='linux').binarySha256")

win="ntfy-relay-$version-x86_64-windows.zip"
gnu="ntfy-relay-$version-x86_64-linux-gnu.tar.gz"
musl="ntfy-relay-$version-x86_64-linux-musl.tar.gz"

fail() {
  echo "FAIL $*" >&2
  exit 1
}
# A stored listing, so a match cannot close the producer's pipe and trip
# pipefail.
have() { grep -qx "$1" build/members.txt; }
list_zip() { unzip -Z1 "$1" > build/members.txt; }
list_tar() { tar -tzf "$1" > build/members.txt; }

for archive in "$win" "$gnu" "$musl"; do
  test -s "$archive" || fail "$archive is missing or empty"
done

list_zip "$win"
for member in ntfy-relay.exe ntfy-deploy.exe ntfy-auth.exe ntfy-admin.exe \
              native/LICENSE-ntfy "native/$windows"; do
  have "$member" || fail "$win: $member"
done
if have "native/$linux"; then
  fail "$win carries the Linux ntfy archive"
fi

for archive in "$gnu" "$musl"; do
  list_tar "$archive"
  for member in ntfy-relay ntfy-deploy ntfy-auth ntfy-admin \
                native/LICENSE-ntfy "native/$linux"; do
    have "$member" || fail "$archive: $member"
  done
  if have "native/$windows"; then
    fail "$archive carries the Windows ntfy archive"
  fi
done
rm build/members.txt

# The bundled archive and the binary inside it match the pin.
tar -xzf "$gnu" -O "native/$linux" > build/inner.tar.gz
echo "$linux_sha  build/inner.tar.gz" | sha256sum -c -
tar -xzf build/inner.tar.gz -O "ntfy_${ntfy}_linux_amd64/ntfy" > build/inner-ntfy
echo "$linux_binary_sha  build/inner-ntfy" | sha256sum -c -
rm build/inner.tar.gz build/inner-ntfy

echo "release archives verified for $version with ntfy $ntfy"
