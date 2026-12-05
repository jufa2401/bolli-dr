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

# The notices must list every crate of the binary (a changed Cargo.lock makes them stale); cargo tree only, nothing is compiled
export PATH="/opt/homebrew/bin:$PATH"
command -v bun >/dev/null || { echo "bundle: no bun (needed to check the licence notices)" >&2; exit 1; }
(cd "$desktop_dir/../native" && bun scripts/licenses.ts desktop --check) ||
    { echo "bundle: THIRD-PARTY-NOTICES-desktop.txt is stale: (cd native && bun scripts/licenses.ts desktop --write)" >&2; exit 1; }

# GPL-3.0 section 6: the bundle says where its corresponding source is. The commit is the checkout's, or JDR_COMMIT's
# when the binary was built from another one (remote-build.sh names the commit in the Om page the same way)
commit="${JDR_COMMIT:-$(git -C "$desktop_dir" rev-parse HEAD 2>/dev/null || true)}"
dirty=""
if [[ -z "${JDR_COMMIT:-}" && -n "$commit" && -n "$(git -C "$desktop_dir" status --porcelain --untracked-files=no 2>/dev/null)" ]]; then
    dirty=" (the build had uncommitted changes)"
fi
src="https://github.com/jufa2401/bolli-dr"
[[ "${commit%-dirty}" =~ ^[0-9a-f]{12,40}$ ]] && src="$src/tree/${commit%-dirty}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$desktop_dir/Cargo.toml" | head -1)"
mkdir -p "$desktop_dir/target"
printf "Justin's DR %s is free software under the GNU General Public License, version 3 only (LICENSE).\nIts corresponding source code, build instructions in README.md: %s%s\nThird-party notices: THIRD-PARTY-NOTICES.txt\n" \
    "$version" "$src" "$dirty" >"$desktop_dir/target/SOURCE.txt"

rm -rf "$app" "$zip"
(cd "$desktop_dir" && cargo packager --release --formats app)
restore
trap - EXIT

codesign --verify --deep --strict "$app"
# The GPL-3.0 text, the licence notices and the source statement must be in the bundle (cargo-packager `resources`)
for f in LICENSE THIRD-PARTY-NOTICES.txt SOURCE.txt; do
    test -s "$app/Contents/Resources/$f" || { echo "bundle: no $f in $app/Contents/Resources" >&2; exit 1; }
done
grep -q "GNU GENERAL PUBLIC LICENSE" "$app/Contents/Resources/LICENSE" || { echo "bundle: $app's LICENSE is not the GPL" >&2; exit 1; }
codesign -d -r- "$app" 2>&1 | grep designated
ditto -c -k --norsrc --keepParent "$app" "$zip"
echo "bundle: $zip ($(du -h "$zip" | cut -f1), version $(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString))"
