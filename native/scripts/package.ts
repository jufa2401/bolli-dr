// Packs the native app into an IPK for Homebrew Channel / opkg: an ar archive of debian-binary, control.tar.gz and
// data.tar.gz (usr/palm/applications/<id>/...). Usage: bun scripts/package.ts [binary] -> dist/<id>_<version>_arm.ipk
import { mkdirSync, rmSync, cpSync, writeFileSync, readFileSync, statSync, chmodSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const repo = resolve(root, "..");
const pkg = readFileSync(join(root, "Cargo.toml"), "utf8");
const version = /^version = "([^"]+)"/m.exec(pkg)![1];
const id = "org.justin.dr.native";
const bin = resolve(process.argv[2] ?? join(root, "target/armv7-unknown-linux-gnueabi/release/justin-dr-tv"));
const stage = join(root, "target/ipk");
const app = join(stage, "data/usr/palm/applications", id);

rmSync(stage, { recursive: true, force: true });
mkdirSync(join(app, "bin"), { recursive: true });
mkdirSync(join(stage, "control"), { recursive: true });

cpSync(bin, join(app, "bin/justin-dr-tv"));
chmodSync(join(app, "bin/justin-dr-tv"), 0o755);
// The desktop app's icon (desktop/scripts/make-icon.swift, drawn at the TV's two sizes into native/icons)
for (const icon of ["icon-80.png", "icon-130.png"]) cpSync(join(root, "icons", icon), join(app, icon));
// The notices must list every crate in the binary: stale ones (a changed Cargo.lock) stop the package
const lic = Bun.spawnSync(["bun", "scripts/licenses.ts", "tv", "--check"], { cwd: root, stdout: "inherit", stderr: "inherit" });
if (lic.exitCode !== 0) throw new Error("THIRD-PARTY-NOTICES-tv.txt is stale or a licence is not GPL-3.0-compatible: bun scripts/licenses.ts tv --write");
// The GPL-3.0 text and the compiled-in libraries' licence notices (OpenH264, SDL3 and its parts, the C++ runtime, every
// crate), as their licences ask. The source: GPL-3.0 section 6 wants the binary to say where its corresponding source is
cpSync(join(repo, "LICENSE"), join(app, "LICENSE"));
cpSync(join(repo, "THIRD-PARTY-NOTICES-tv.txt"), join(app, "THIRD-PARTY-NOTICES.txt"));
const git = (...args: string[]): string => Bun.spawnSync(["git", ...args], { cwd: root, stdout: "pipe", stderr: "pipe" }).stdout.toString().trim();
const commit = process.env.JDR_COMMIT || git("rev-parse", "HEAD");
const dirty = commit.endsWith("-dirty") || (!process.env.JDR_COMMIT && git("status", "--porcelain", "--untracked-files=no") !== "");
const hash = commit.replace(/-dirty$/, "");
const source = `https://github.com/jufa2401/bolli-dr${/^[0-9a-f]{12,40}$/.test(hash) ? `/tree/${hash}` : ""}`;
writeFileSync(join(app, "SOURCE.txt"), `Justin's DR ${version} is free software under the GNU General Public License, version 3 only (LICENSE).\n` +
  `Its corresponding source code, build instructions in README.md: ${source}${dirty ? " (the build had uncommitted changes)" : ""}\n` +
  `Third-party notices: THIRD-PARTY-NOTICES.txt\n`);
writeFileSync(join(app, "appinfo.json"), JSON.stringify({
  id,
  version,
  vendor: "justin",
  type: "native",
  main: "bin/justin-dr-tv",
  title: "Justin's DR",
  appDescription: "Unofficial DR player: live channels and programmes. Based on Bolli DR by aktiwers.",
  icon: "icon-80.png",
  largeIcon: "icon-130.png",
  iconColor: "#0d0d12",
}, null, 4) + "\n");

// Which SDL the binary draws with (docs/sdl3.md): SDL3 linked in with the TV's SDL2 as fallback, or an SDL2-only rollback
const sdl3 = readFileSync(bin).includes(Buffer.from("libwayland-webos-client.so.1")); // a string only SDL3's code has
console.log(`backend: ${sdl3 ? "SDL3 (SDL2 fallback)" : "SDL2 only"}`);

const installedKb = Math.ceil(statSync(bin).size / 1024) + 64;
writeFileSync(join(stage, "control/control"), [
  `Package: ${id}`,
  `Version: ${version}`,
  "Section: misc",
  "Priority: optional",
  "Architecture: arm",
  `Installed-Size: ${installedKb}`,
  "Maintainer: jufa2401",
  `Homepage: https://github.com/jufa2401/bolli-dr`,
  `Source: ${source}`,
  "Description: Justin's DR, an unofficial DR player (based on Bolli DR by aktiwers)",
  "webOS-Package-Format-Version: 2",
  "webOS-Packager-Version: x.y.x",
  "",
].join("\n"));
writeFileSync(join(stage, "debian-binary"), "2.0\n");

function tar(dir: string, out: string): void {
  const r = Bun.spawnSync(["/usr/bin/tar", "--uid", "0", "--gid", "0", "--uname", "root", "--gname", "root", "--no-xattrs",
    "--no-mac-metadata", "--format", "ustar", "-czf", out, "-C", dir, "."], { env: { ...process.env, COPYFILE_DISABLE: "1" } });
  if (r.exitCode !== 0) throw new Error(`tar ${dir}: ${r.stderr.toString()}`);
}
tar(join(stage, "control"), join(stage, "control.tar.gz"));
tar(join(stage, "data"), join(stage, "data.tar.gz"));

/** A common-format ar archive (all member names are under 16 bytes) */
function ar(members: [string, Uint8Array][]): Uint8Array {
  const parts: Uint8Array[] = [new TextEncoder().encode("!<arch>\n")];
  const now = Math.floor(Date.now() / 1000);
  for (const [name, data] of members) {
    const header = name.padEnd(16) + String(now).padEnd(12) + "0".padEnd(6) + "0".padEnd(6) + "100644".padEnd(8) +
      String(data.length).padEnd(10) + "`\n";
    parts.push(new TextEncoder().encode(header), data);
    if (data.length % 2) parts.push(new TextEncoder().encode("\n"));
  }
  return Buffer.concat(parts);
}
mkdirSync(join(root, "dist"), { recursive: true });
const out = join(root, "dist", `${id}_${version}_arm.ipk`);
writeFileSync(out, ar([
  ["debian-binary", readFileSync(join(stage, "debian-binary"))],
  ["control.tar.gz", readFileSync(join(stage, "control.tar.gz"))],
  ["data.tar.gz", readFileSync(join(stage, "data.tar.gz"))],
]));
const sha = new Bun.CryptoHasher("sha256").update(readFileSync(out)).digest("hex");
console.log(`${out}\n${sha}`);
