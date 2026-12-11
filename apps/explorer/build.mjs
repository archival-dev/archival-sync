// Builds the Explorer overlay handler the Windows installer carries and registers.
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") process.exit(0);

const here = dirname(fileURLToPath(import.meta.url));
const library = "archival_sync_explorer.dll";
execFileSync("cargo", ["build", "--release", "-p", "archival-sync-explorer"], { stdio: "inherit" });
mkdirSync(join(here, "build"), { recursive: true });
cpSync(join(here, "../../target/release", library), join(here, "build", library));
