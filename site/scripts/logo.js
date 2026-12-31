// The repository's logo files, drawn from the site's mark (#62: logo/ and
// the favicon rws serves kept the old red "RWS" square after the site moved
// to the rack mark). `node site/scripts/logo.js` writes them; `--check`
// (CI, the site job) fails when one differs from what the mark draws.
// The PNG exports in logo/ are rendered from these SVGs (see logo/README.md).
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { favicon, icon, mark } from "../src/brand/mark.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const INK = "#16120F";
const CREAM = "#F2EBE3";
const ORANGE = "#D2551E";
const header = (what) => `<!-- rws mark (${what}), generated from site/src/brand/mark.js by site/scripts/logo.js -->\n`;

export const files = {
  "logo/logo.svg": header("for light backgrounds") + mark({ rack: INK, dot: CREAM, slot: "#7A706A", accent: ORANGE, accentDot: INK }) + "\n",
  // The site's dark theme: --rws-mark-* in site/src/site.css.
  "logo/logo-dark.svg": header("for dark backgrounds") + mark({ rack: CREAM, dot: INK, slot: "#6B625C", accent: ORANGE, accentDot: INK }) + "\n",
  "logo/icon.svg": header("app icon tile") + icon("black", 512) + "\n",
  // Served at /favicon.svg by the built-in FaviconController.
  "crates/rws-server/src/app/controller/favicon/favicon.svg": favicon() + "\n",
};

const check = process.argv.includes("--check");
let stale = [];
for (const [path, content] of Object.entries(files)) {
  const full = join(root, path);
  if (check) {
    let current = "";
    try { current = readFileSync(full, "utf8"); } catch { /* missing counts as stale */ }
    if (current !== content) stale.push(path);
  } else {
    writeFileSync(full, content);
  }
}
if (stale.length) {
  console.error(`out of date with site/src/brand/mark.js: ${stale.join(", ")}\nrun: node site/scripts/logo.js`);
  process.exit(1);
}
console.log(check ? "logo files match the mark" : "logo files written");
