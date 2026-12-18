#!/usr/bin/env node
// Generates monochrome lucide SVGs and a Rust icon table for the native GPUI port.
//
// Scans src/ for named imports from "lucide-react", resolves each component name
// to its lucide icon module, and writes:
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
const srcDir = path.join(repoRoot, "src");
const appDir = path.join(repoRoot, "native", "crates", "kiri-app");
const iconsOut = path.join(appDir, "assets", "icons");
const rustOut = path.join(appDir, "src", "ui", "icon_names.rs");

// Icons the native UI always wants, even if the React app does not import them.
const ALWAYS = [
  "x",
  "check",
  "chevron-right",
  "chevron-down",
  "search",
  "settings",
  "power",
  "rotate-ccw",
  // The Run window (Win+R).
  "shield",
  "square-terminal",
];

// Icons the React app imports that the native UI never draws (it uses its own media glyphs).
const SKIP = new Set(["pause", "play", "sparkles"]);

// Type-only / non-icon exports of lucide-react.
const NON_ICONS = new Set([
  "LucideIcon",
  "LucideProps",
  "IconNode",
  "Icon",
  "createLucideIcon",
  "icons",
  "DynamicIcon",
  "LucideProvider",
  "useLucideContext",
]);

function fail(msg) {
  console.error(`gen-icons: ${msg}`);
  process.exit(1);
}

const esmDir = path.join(lucideDir, "dist", "esm");
const indexFile = path.join(esmDir, "lucide-react.mjs");
if (!fs.existsSync(indexFile)) fail(`cannot find ${indexFile}; pass the lucide-react dir as an argument or LUCIDE_DIR`);

// ---- exported name -> icon file (kebab) -------------------------------------
const exportMap = new Map();
const exportRe = /export\s*\{([^}]*)\}\s*from\s*['"]\.\/icons\/([\w-]+)\.mjs['"]/g;
for (const m of fs.readFileSync(indexFile, "utf8").matchAll(exportRe)) {
  for (const spec of m[1].split(",")) {
    const parts = spec.trim().split(/\s+as\s+/);
    if (parts.length === 2 && parts[0] === "default") exportMap.set(parts[1].trim(), m[2]);
  }
}
if (exportMap.size === 0) fail(`no icon exports found in ${indexFile}`);

// ---- scan src/ for lucide-react imports --------------------------------------
function* walk(dir) {
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) yield* walk(p);
    else if (/\.(tsx?|jsx?|mjs)$/.test(ent.name)) yield p;
  }
}

const importRe = /import\s+(type\s+)?\{([^}]*)\}\s*from\s*["']lucide-react["']/g;
const imported = new Set();
for (const file of walk(srcDir)) {
  const text = fs.readFileSync(file, "utf8");
  for (const m of text.matchAll(importRe)) {
    if (m[1]) continue; // `import type { ... }`
    for (let spec of m[2].split(",")) {
      spec = spec.replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, "").trim();
      if (!spec || spec.startsWith("type ")) continue;
      const name = spec.split(/\s+as\s+/)[0].trim();
      if (!NON_ICONS.has(name)) imported.add(name);
    }
  }
}

const files = new Map(); // kebab -> Set of imported names
const unresolved = [];
for (const name of [...imported].sort()) {
  const kebab = exportMap.get(name);
  if (!kebab) {
    unresolved.push(name);
    continue;
  }
  if (SKIP.has(kebab)) continue;
  if (!files.has(kebab)) files.set(kebab, new Set());
  files.get(kebab).add(name);
}
const fromImports = files.size;
for (const kebab of ALWAYS) if (!files.has(kebab)) files.set(kebab, new Set());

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
const names = [...files.keys()].sort();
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

console.log(`gen-icons: ${imported.size} imported names -> ${fromImports} icons (+${names.length - fromImports} always-on) = ${names.length} SVGs`);
for (const [k, set] of files) {
  const aliases = [...set].filter((n) => n !== pascal(k) && n !== `${pascal(k)}Icon`);
  if (aliases.length) console.log(`  alias: ${aliases.join(", ")} -> ${k}`);
}
if (unresolved.length) {
  console.error(`gen-icons: unresolved imports: ${unresolved.join(", ")}`);
  process.exitCode = 1;
}
