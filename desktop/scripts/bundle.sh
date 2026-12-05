#!/opt/homebrew/bin/bash
# Packs the release binary as "Justin's DR.app" with cargo-packager (config: [package.metadata.packager] in
# desktop/Cargo.toml), signed with Justin's Apple Development identity (Team J4W88KZ6NY, in ~/bolli-signing), and zips it to
# desktop/dist/Justins-DR-macos.zip.
#
#   desktop/scripts/bundle.sh
#
# Needs: the binary in desktop/target/release/justin-dr (scripts/remote-build.sh), the cargo-packager CLI
# (`cargo install cargo-packager --locked`; it compiles nothing here), and the identity (scripts/signing-setup.sh,
# once per Mac). The signature's designated requirement names that certificate, so it is the same for every
# build (an ad-hoc signature's changes every build). A downloaded copy still needs `xattr -dr com.apple.quarantine "Justin's DR.app"`
# (or right-click > Open) the first time: the certificate is self-signed and the app is not notarised.
# No dmg: cargo-packager's dmg step lays out its window with Finder (AppleScript), which opens windows.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
desktop_dir="$(cd "$script_dir/.." && pwd)"
binary="$desktop_dir/target/release/justin-dr"
app="$desktop_dir/dist/Justin's DR.app"
zip="$desktop_dir/dist/Justins-DR-macos.zip"
signing_dir="${JDR_SIGNING_DIR:-$HOME/bolli-signing}"
kc="$signing_dir/bolli-signing.keychain-db"

export PATH="$HOME/.cargo/bin:$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"

if [[ $# -gt 0 ]]; then
    echo "bundle: takes no arguments; it packs $binary" >&2
    exit 2
fi
if [[ ! -x "$binary" ]] || ! file "$binary" | grep -q 'Mach-O 64-bit executable arm64'; then
    echo "bundle: no macOS arm64 binary at $binary (build it first: scripts/remote-build.sh)" >&2
    exit 1
fi
if ! command -v cargo-packager >/dev/null; then
    echo "bundle: no cargo-packager (cargo install cargo-packager --locked)" >&2
    exit 1
fi
"$script_dir/signing-setup.sh" --check >/dev/null

# codesign finds the identity only in a keychain on the search list: ours is added while signing, then the list
# is put back as it was (also when packaging fails)
mapfile -t search < <(security list-keychains -d user | sed -e 's/^ *"//' -e 's/"$//')
restore() { security list-keychains -d user -s "${search[@]}"; }
trap restore EXIT
security unlock-keychain -p "$(cat "$signing_dir/keychain.pass")" "$kc"
security list-keychains -d user -s "${search[@]}" "$kc"

rm -rf "$app" "$zip"
(cd "$desktop_dir" && cargo packager --release --formats app)
restore
trap - EXIT

codesign --verify --deep --strict "$app"
# The licence notices must be in the bundle (cargo-packager `resources`)
test -s "$app/Contents/Resources/THIRD-PARTY-NOTICES.txt" || { echo "bundle: no THIRD-PARTY-NOTICES.txt in $app" >&2; exit 1; }
codesign -d -r- "$app" 2>&1 | grep designated
ditto -c -k --norsrc --keepParent "$app" "$zip"
echo "bundle: $zip ($(du -h "$zip" | cut -f1), version $(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString))"
