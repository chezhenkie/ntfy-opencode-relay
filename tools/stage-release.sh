#!/usr/bin/env bash
# Stages the per-target release archives: the four built binaries plus the
# pinned ntfy archive and its license under native/. Runs on Linux; the
# Windows binary comes from the windows-gnu cross build.
#
# Usage: tools/stage-release.sh <version> <ntfy-version>
set -euo pipefail

version=${1:?usage: stage-release.sh <version> <ntfy-version>}
ntfy=${2:?usage: stage-release.sh <version> <ntfy-version>}

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

base="https://github.com/binwiederhier/ntfy/releases/download/v$ntfy"
rm -rf build
mkdir -p build/native build/stage/windows/native build/stage/linux-gnu/native build/stage/linux-musl/native

node -e 'const p=require("./rust/crates/native/ntfy-pin.json"); for (const a of p.assets) console.log([a.file, a.sha256, a.os, a.arch].join(" "))' > build/assets.txt

while read -r file sha os arch; do
  curl -fsSL -o "build/native/$file" "$base/$file"
  echo "$sha  build/native/$file" | sha256sum -c -
done < build/assets.txt

# Every upstream archive carries the same license file; take it from Windows.
while read -r file sha os arch; do
  if [ "$os" = windows ]; then
    unzip -p "build/native/$file" "ntfy_${ntfy}_${os}_${arch}/LICENSE" > build/native/LICENSE-ntfy
  fi
done < build/assets.txt
test -s build/native/LICENSE-ntfy

cp rust/target/x86_64-pc-windows-gnu/release/ntfy-{relay,deploy,auth,admin}.exe build/stage/windows/
for flavour in gnu musl; do
  cp rust/target/x86_64-unknown-linux-"$flavour"/release/ntfy-{relay,deploy,auth,admin} "build/stage/linux-$flavour/"
done

# The bundled archive follows the pin, so a new platform row stages as soon as
# its stage directory exists.
while read -r file sha os arch; do
  case "$os/$arch" in
    windows/amd64) cp "build/native/$file" build/stage/windows/native/ ;;
    linux/amd64)
      cp "build/native/$file" build/stage/linux-gnu/native/
      cp "build/native/$file" build/stage/linux-musl/native/
      ;;
    *)
      echo "no release stage for $os/$arch" >&2
      exit 1
      ;;
  esac
done < build/assets.txt
cp build/native/LICENSE-ntfy build/stage/windows/native/
cp build/native/LICENSE-ntfy build/stage/linux-gnu/native/
cp build/native/LICENSE-ntfy build/stage/linux-musl/native/

(cd build/stage/windows && zip -q -r "$root/ntfy-relay-$version-x86_64-windows.zip" \
  ntfy-relay.exe ntfy-deploy.exe ntfy-auth.exe ntfy-admin.exe native)
tar -czf "ntfy-relay-$version-x86_64-linux-gnu.tar.gz" -C build/stage/linux-gnu \
  ntfy-relay ntfy-deploy ntfy-auth ntfy-admin native
tar -czf "ntfy-relay-$version-x86_64-linux-musl.tar.gz" -C build/stage/linux-musl \
  ntfy-relay ntfy-deploy ntfy-auth ntfy-admin native

ls -l "ntfy-relay-$version-x86_64-windows.zip" \
  "ntfy-relay-$version-x86_64-linux-gnu.tar.gz" \
  "ntfy-relay-$version-x86_64-linux-musl.tar.gz"
