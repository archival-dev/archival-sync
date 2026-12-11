// Lists copy keys that still hold a placeholder, by screen, with where each is used.
// Exits 1 when a key is used but not defined in copy/en.json.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const copy = new Map(Object.entries(JSON.parse(readFileSync("copy/en.json", "utf8"))));

const files = [
  ...["index.html"].filter(existsSync),
  ...readdirSync("src", { recursive: true }).filter((f) => /\.(ts|html)$/.test(f)).map((f) => join("src", f)),
];
const uses = new Map();
for (const file of files) {
  readFileSync(file, "utf8")
    .split("\n")
    .forEach((line, index) => {
      const found = [
        ...line.matchAll(/data-copy(?:-[a-z]+)?="([^"]+)"/g),
        ...line.matchAll(/\b(?:t|fail)\(\s*"([^"]+)"/g),
        ...line.matchAll(/key: "([^"]+)"/g),
      ];
      for (const key of found.map((m) => m.at(-1))) {
        uses.set(key, [...(uses.get(key) ?? []), `${file}:${index + 1}`]);
      }
    });
}

const todo = [...copy].filter(([, value]) => value.includes("⟦"));
let screen = "";
for (const [key, value] of todo) {
  const prefix = key.split(".")[0];
  if (prefix !== screen) {
    screen = prefix;
    console.log(`\n${screen}`);
  }
  const tokens = [...value.matchAll(/\{(\w+)\}/g)].map((m) => `{${m[1]}}`).join(" ");
  console.log(`  ${key}${tokens ? `  ${tokens}` : ""}  ${(uses.get(key) ?? ["unused"]).join(" ")}`);
}
console.log(`\n${todo.length} of ${copy.size} to write in copy/en.json`);

const missing = [...uses].filter(([key]) => !copy.has(key));
for (const [key, where] of missing) {
  console.error(`not in copy/en.json: ${key}  ${where.join(" ")}`);
}
process.exit(missing.length ? 1 : 0);
