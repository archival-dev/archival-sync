// Builds the Finder Sync extension the desktop app carries in Contents/PlugIns, and the
// entitlements the app is signed with.
//
// `APPLE_SIGNING_IDENTITY` signs the extension. The extension and the app meet in an app group
// named after the identity's team, or by `ARCHIVAL_SYNC_APP_GROUP`. Without an identity the
// extension is signed ad hoc, and macOS keeps the app out of the group, so nothing is badged.
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.platform !== "darwin") process.exit(0);

const here = dirname(fileURLToPath(import.meta.url));
const desktop = JSON.parse(readFileSync(join(here, "../desktop/src-tauri/tauri.conf.json"), "utf8"));
const copy = JSON.parse(readFileSync(join(here, "../ui/copy/en.json"), "utf8"));
const identity = process.env.APPLE_SIGNING_IDENTITY || "-";
const name = "ArchivalSyncFinder";
const run = (command, ...args) => execFileSync(command, args, { stdio: "inherit" });

// A group on macOS starts with the team that signs its members.
function team() {
  if (identity === "-") return "group";
  const certificate = execFileSync("security", ["find-certificate", "-c", identity, "-p"]);
  const subject = execFileSync("openssl", ["x509", "-noout", "-subject", "-nameopt", "RFC2253"], { input: certificate });
  const unit = /OU=([A-Z0-9]{10})/.exec(subject.toString());
  if (!unit) throw new Error(`no team in the certificate of ${identity}; set ARCHIVAL_SYNC_APP_GROUP`);
  return unit[1];
}
const group = process.env.ARCHIVAL_SYNC_APP_GROUP || `${team()}.${desktop.identifier}`;

const build = join(here, "build");
const contents = join(build, `${name}.appex`, "Contents");
rmSync(build, { recursive: true, force: true });
mkdirSync(join(contents, "MacOS"), { recursive: true });
mkdirSync(join(contents, "Resources"), { recursive: true });

const slices = ["arm64-apple-macos11", "x86_64-apple-macos10.15"].map((target) => {
  const slice = join(build, target);
  run(
    "xcrun", "swiftc", "-O", "-parse-as-library", "-application-extension", "-module-name", name,
    "-target", target, "-Xlinker", "-e", "-Xlinker", "_NSExtensionMain",
    join(here, "FinderSync.swift"), "-o", slice,
  );
  return slice;
});
run("xcrun", "lipo", "-create", ...slices, "-output", join(contents, "MacOS", name));

const fill = (file, values) =>
  readFileSync(join(here, file), "utf8").replace(/\$\{(\w+)\}/g, (_, key) => values[key]);
const info = {
  name,
  group,
  title: copy["app.title"],
  version: desktop.version,
  identifier: `${desktop.identifier}.finder`,
};
writeFileSync(join(contents, "Info.plist"), fill("Info.plist", info));
for (const badge of readdirSync(join(here, "badges")).filter((file) => file.endsWith(".png"))) {
  cpSync(join(here, "badges", badge), join(contents, "Resources", badge));
}
const labels = Object.entries(copy).filter(([key]) => key.startsWith("badge."));
writeFileSync(join(contents, "Resources", "copy.json"), JSON.stringify(Object.fromEntries(labels)));

const entitlements = join(build, "entitlements.plist");
writeFileSync(entitlements, fill("entitlements.plist", { group }));
writeFileSync(join(build, "app.entitlements.plist"), fill("app.entitlements.plist", { group }));
run(
  "codesign", "--force", "--sign", identity, "--entitlements", entitlements,
  ...(identity === "-" ? [] : ["--options", "runtime", "--timestamp"]),
  join(build, `${name}.appex`),
);
