#!/bin/sh
# Builds dist/Kairos-Setup.exe on Linux (needs: rustup target x86_64-pc-windows-gnu, mingw-w64, nsis).
set -eu
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --target $target -p kairos-engine -p kairos-app
rm -rf dist && mkdir -p dist/app/assets
out=target/$target/release
cp $out/Kairos.exe $out/KairosStudio.exe dist/app/
loader=$(find target/$target/release -name WebView2Loader.dll -path '*x64*' | head -1)
[ -z "$loader" ] || cp "$loader" dist/app/
# Languages, icons and brand marks are inside the programs.
for d in sounds fonts uifonts stickers emoji trophy-theme filters models; do cp -r assets/$d dist/app/assets/; done
cp LICENSE dist/app/LICENSE.txt
cp THIRD-PARTY-NOTICES.md dist/app/
cp -r licenses dist/app/
(cd installer && makensis -V2 -DVERSION="$version" -DDIST=../dist/app -DOUT=../dist/Kairos-Setup.exe kairos.nsi)
ls -l dist/Kairos-Setup.exe
