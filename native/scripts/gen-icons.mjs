#!/usr/bin/env node
// Generates monochrome lucide SVGs and a Rust icon table for the native app.
//
// Reads each icon in ICONS from the lucide-react package and writes:
//   native/crates/kiri-app/assets/icons/<kebab-name>.svg
//   native/crates/kiri-app/src/ui/icon_names.rs
//
// Usage (from the repo root):
//   bun native/scripts/gen-icons.mjs [path/to/node_modules/lucide-react]
//   LUCIDE_DIR=path/to/node_modules/lucide-react node native/scripts/gen-icons.mjs
//
// The lucide-react directory defaults to <repo>/node_modules/lucide-react.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const lucideDir = path.resolve(
  process.argv[2] || process.env.LUCIDE_DIR || path.join(repoRoot, "node_modules", "lucide-react"),
);
const appDir = path.join(repoRoot, "native", "crates", "kiri-app");
const iconsOut = path.join(appDir, "assets", "icons");
const rustOut = path.join(appDir, "src", "ui", "icon_names.rs");

// Lucide names of the icons the UI draws. Add a name here and re-run the script.
const ICONS = [
  "activity",
  "app-window",
  "archive",
  "arrow-left",
  "arrow-left-right",
  "arrow-left-to-line",
  "arrow-right",
  "arrow-right-to-line",
  "arrow-up-down",
  "battery-exclamation-point",
  "battery-full",
  "bell-ring",
  "bluetooth",
  "calendar",
  "calendar-days",
  "check",
  "chevron-down",
  "chevron-left",
  "chevron-right",
  "chevron-up",
  "circle",
  "clock",
  "cloud",
  "cloud-drizzle",
  "cloud-fog",
  "cloud-lightning",
  "cloud-rain",
  "cloud-snow",
  "cloud-sun",
  "columns-2",
  "compass",
  "contrast",
  "copy",
  "cpu",
  "disc",
  "download",
  "droplet",
  "droplets",
  "eighth-note",
  "eighth-notes",
  "eye",
  "eye-off",
  "file",
  "file-archive",
  "file-code",
  "file-down",
  "file-image",
  "file-music",
  "file-spreadsheet",
  "file-text",
  "file-type",
  "file-video-camera",
  "folder",
  "folder-open",
  "folder-plus",
  "gamepad-2",
  "hard-drive",
  "headphones",
  "inbox",
  "info",
  "keyboard",
  "laptop",
  "layers",
  "layout-grid",
  "layout-list",
  "layout-panel-left",
  "loader-circle",
  "lock",
  "log-out",
  "map-pin",
  "maximize-2",
  "megaphone",
  "memory-stick",
  "minimize-2",
  "monitor",
  "monitor-cog",
  "monitor-smartphone",
  "moon",
  "mouse",
  "palette",
  "panel-top",
  "plug",
  "plus",
  "power",
  "presentation",
  "refresh-cw",
  "rotate-ccw",
  "search",
  "settings",
  "shield",
  "sliders-horizontal",
  "smartphone",
  "square",
  "square-terminal",
  "sun",
  "sun-dim",
  "sun-medium",
  "thermometer",
  "timer",
  "trash",
  "type",
  "upload",
  "volume",
  "volume-1",
  "volume-2",
  "volume-x",
  "watch",
  "wifi",
  "wifi-high",
  "wifi-low",
  "wifi-zero",
  "x",
  "zap",
];

function fail(msg) {
  console.error(`gen-icons: ${msg}`);
  process.exit(1);
}

const esmDir = path.join(lucideDir, "dist", "esm");
if (!fs.existsSync(esmDir)) fail(`cannot find ${esmDir}; pass the lucide-react dir as an argument or LUCIDE_DIR`);

// ---- parse an icon module's node array without evaluating code --------------
function parseIconNode(kebab) {
  const file = path.join(esmDir, "icons", `${kebab}.mjs`);
  const text = fs.readFileSync(file, "utf8");
  const start = text.indexOf("node:");
  if (start < 0) fail(`no node array in ${file}`);
  // Extract the bracket-balanced array literal, skipping string contents.
  let i = text.indexOf("[", start);
  const begin = i;
  let depth = 0;
  let quote = null;
  for (; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = null;
    } else if (c === '"' || c === "'") quote = c;
    else if (c === "[" || c === "{") depth++;
    else if (c === "]" || c === "}") {
      depth--;
      if (depth === 0) break;
    }
  }
  const literal = text.slice(begin, i + 1);
  // Quote bare object keys so the literal becomes JSON.
  const json = literal.replace(/([{,]\s*)([A-Za-z_$][\w$-]*)\s*:/g, '$1"$2":');
  try {
    return JSON.parse(json);
  } catch (e) {
    fail(`could not parse node array of ${kebab}: ${e.message}\n${literal}`);
  }
}

const escapeAttr = (v) =>
  String(v).replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function toSvg(node) {
  const children = node
    .map(([tag, attrs]) => {
      const a = Object.entries(attrs)
        .filter(([k]) => k !== "key")
        .map(([k, v]) => ` ${k}="${escapeAttr(v)}"`)
        .join("");
      return `  <${tag}${a} />`;
    })
    .join("\n");
  return (
    '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" ' +
    'stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">\n' +
    `${children}\n</svg>\n`
  );
}

const pascal = (kebab) =>
  kebab
    .split("-")
    .map((s) => s.charAt(0).toUpperCase() + s.slice(1))
    .join("");

// ---- write outputs -----------------------------------------------------------
fs.mkdirSync(iconsOut, { recursive: true });
fs.mkdirSync(path.dirname(rustOut), { recursive: true });
const names = [...ICONS].sort();
for (const kebab of names) fs.writeFileSync(path.join(iconsOut, `${kebab}.svg`), toSvg(parseIconNode(kebab)));

const variants = names.map((k) => [k, pascal(k)]);
const rust = `// @generated by native/scripts/gen-icons.mjs from lucide-react. Do not edit.
// Re-run \`bun native/scripts/gen-icons.mjs\` from the repo root to regenerate.

pub const ICONS: &[(&str, &[u8])] = &[
${names
  .map((k) => {
    const one = `    ("${k}", include_bytes!("../../assets/icons/${k}.svg")),`;
    return one.length <= 100
      ? one
      : `    (\n        "${k}",\n        include_bytes!("../../assets/icons/${k}.svg"),\n    ),`;
  })
  .join("\n")}
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconName {
${variants.map(([, v]) => `    ${v},`).join("\n")}
}

impl IconName {
    pub const ALL: &[IconName] = &[
${variants.map(([, v]) => `        IconName::${v},`).join("\n")}
    ];

    pub const fn file(self) -> &'static str {
        match self {
${variants.map(([k, v]) => `            IconName::${v} => "icons/${k}.svg",`).join("\n")}
        }
    }
}
`;
fs.writeFileSync(rustOut, rust);

console.log(`gen-icons: ${names.length} SVGs`);
