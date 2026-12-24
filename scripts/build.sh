#!/bin/bash
# Checks everything, then makes dist/jp-sim-voice-fixer-v*-unsigned.ipa.
# Needs Xcode, Rust, uv and XcodeGen.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/build/rust" IPHONEOS_DEPLOYMENT_TARGET=27.1
# Keeps the home folder out of Rust's panic messages.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
packages=rust-core/carrier-packages.plist

[ "$packages" -nt scripts/fetch_packages.py ] || uv run scripts/fetch_packages.py
(
  cd rust-core
  cargo fmt --check
  cargo clippy --locked --all-targets -- -D warnings
  cargo test --locked
  cargo build --locked --release --target aarch64-apple-ios
)
swift format lint --strict --recursive ios-app
# Xcode keeps files in the app that are no longer part of the project.
rm -rf build/xcode/Build/Products build/ipa
xcodegen generate --quiet
xcodebuild -quiet -scheme IFMobileHelper -configuration Release -sdk iphoneos -derivedDataPath build/xcode

app=build/xcode/Build/Products/Release-iphoneos/IFMobileHelper.app
ipa=jp-sim-voice-fixer-v$(plutil -extract CFBundleShortVersionString raw "$app/Info.plist")-unsigned.ipa
mkdir -p build/ipa/Payload dist
cp -R "$app" build/ipa/Payload
xcrun strip -S build/ipa/Payload/IFMobileHelper.app/IFMobileHelper
rm -f "dist/$ipa" # zip would add to it
(cd build/ipa && zip -qrX "$OLDPWD/dist/$ipa" Payload)
(cd dist && shasum -a 256 "$ipa" | tee SHA256SUMS.txt)
