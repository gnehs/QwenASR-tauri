// Writes src-tauri/resources/THIRD_PARTY_LICENSES.txt: the license texts of
// everything compiled or bundled into the app. Rust crates come from
// `cargo tree` (normal dependencies for the macOS arm64 target), npm packages
// from the modules Vite actually puts in the frontend bundle, and the native
// libraries and ported code from scripts/third-party-licenses/manual.json.
// `--check` fails when the committed file is out of date.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const dataDir = path.join(root, "scripts", "third-party-licenses");
const outFile = path.join(
  root,
  "src-tauri",
  "resources",
  "THIRD_PARTY_LICENSES.txt",
);
const LICENSE_FILE = /^(licen[cs]e|copying|notice|unlicense)([-._].*)?$/i;
// Under an OR expression we take the first of these the package offers.
const PREFERRED = [
  "MIT",
  "Apache-2.0",
  "BSD-3-Clause",
  "ISC",
  "Zlib",
  "MPL-2.0",
];

const FILE_LICENSE = [
  [/mit/i, "MIT"],
  [/apache/i, "Apache-2.0"],
  [/zlib/i, "Zlib"],
  [/bsd/i, "BSD-3-Clause"],
  [/isc/i, "ISC"],
  [/mpl/i, "MPL-2.0"],
  [/^unlicense|-unlicense/i, "Unlicense"],
];

function orChoices(expression) {
  const ids = (expression ?? "")
    .replace(/[()]/g, " ")
    .split(/\s+OR\s+|\s*\/\s*/)
    .map((part) => part.trim())
    .filter(Boolean);
  return ids.length > 1 && !ids.some((id) => / AND /.test(id)) ? ids : null;
}

function electLicense(ids) {
  return PREFERRED.find((id) => ids.includes(id)) ?? ids[0];
}

// A package's license files. Under an OR expression, files named after the
// other licenses are left out, so dual-licensed crates ship one text.
function licenseFiles(dir, expression) {
  let names = fs
    .readdirSync(dir)
    .filter((name) => LICENSE_FILE.test(name))
    .filter((name) => fs.statSync(path.join(dir, name)).isFile())
    .sort();
  const choices = orChoices(expression);
  if (choices) {
    const chosen = electLicense(choices);
    const licenseOf = (name) =>
      FILE_LICENSE.find(([pattern]) => pattern.test(name))?.[1];
    const kept = names.filter((name) => {
      const id = licenseOf(name);
      return id === undefined || id === chosen;
    });
    if (kept.some((name) => licenseOf(name) === chosen)) names = kept;
  }
  return names.map((name) => fs.readFileSync(path.join(dir, name), "utf8"));
}

function spdxText(id, holder) {
  const file = path.join(dataDir, "spdx", `${id}.txt`);
  if (!fs.existsSync(file)) {
    throw new Error(
      `No license file for ${holder} and no SPDX text for ${id}; add scripts/third-party-licenses/spdx/${id}.txt`,
    );
  }
  return fs
    .readFileSync(file, "utf8")
    .replace(/^Copyright \(c\) <year>.*$/m, `Copyright (c) ${holder}`);
}

// Texts for a package that ships no license file.
function fallbackTexts(expression, holder) {
  const choices = orChoices(expression);
  if (choices) return [spdxText(electLicense(choices), holder)];
  return (expression ?? "")
    .replace(/[()]/g, " ")
    .split(/\s+AND\s+/)
    .map((id) => spdxText(id.trim().split(/\s+WITH\s+/)[0], holder));
}

function rustPackages() {
  const manifest = path.join(root, "src-tauri", "Cargo.toml");
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      [
        "metadata",
        "--format-version=1",
        "--locked",
        "--filter-platform=aarch64-apple-darwin",
        `--manifest-path=${manifest}`,
      ],
      { encoding: "utf8", maxBuffer: 256 << 20 },
    ),
  );
  const tree = execFileSync(
    "cargo",
    [
      "tree",
      "--locked",
      "--edges=normal",
      "--target=aarch64-apple-darwin",
      "--prefix=none",
      "--format={p}",
      `--manifest-path=${manifest}`,
    ],
    { encoding: "utf8", maxBuffer: 64 << 20 },
  );
  const wanted = new Set(
    tree
      .split("\n")
      .map((line) => line.trim().split(" ").slice(0, 2).join(" "))
      .filter(Boolean),
  );
  const rootId = metadata.resolve.root;
  return metadata.packages
    .filter((p) => p.id !== rootId && wanted.has(`${p.name} v${p.version}`))
    .map((p) => {
      const dir = path.dirname(p.manifest_path);
      const holder = p.authors.length
        ? p.authors.map((a) => a.replace(/\s*<[^>]*>/, "")).join(", ")
        : `the ${p.name} authors`;
      const files = licenseFiles(dir, p.license);
      return {
        name: p.name,
        version: p.version,
        license: p.license ?? "see license text",
        url: p.repository ?? p.homepage ?? `https://crates.io/crates/${p.name}`,
        texts: files.length ? files : fallbackTexts(p.license, holder),
      };
    });
}

// npm packages with at least one module in the production frontend bundle.
async function npmPackages() {
  const { build } = await import("vite");
  const dirs = new Set();
  const collect = {
    name: "collect-bundled-packages",
    generateBundle(_, bundle) {
      for (const output of Object.values(bundle)) {
        for (const id of Object.keys(output.modules ?? {})) {
          // Plugin-wrapped modules carry a \0 prefix.
          const match = id
            .replace(/^\0/, "")
            .match(/^(.*\/node_modules\/(?:@[^/]+\/)?[^/]+)\//);
          if (match) dirs.add(match[1]);
        }
      }
    },
  };
  await build({
    root,
    logLevel: "silent",
    build: { write: false },
    plugins: [collect],
  });
  // Tailwind's preflight and utilities are compiled into the CSS rather than
  // imported as modules.
  const css = fs.readFileSync(path.join(root, "src", "index.css"), "utf8");
  for (const [, name] of css.matchAll(/@import\s+["']([^"'./][^"']*)["']/g)) {
    const pkg = name.startsWith("@")
      ? name.split("/").slice(0, 2).join("/")
      : name.split("/")[0];
    dirs.add(fs.realpathSync(path.join(root, "node_modules", pkg)));
  }
  return [...dirs].map((dir) => {
    const pkg = JSON.parse(
      fs.readFileSync(path.join(dir, "package.json"), "utf8"),
    );
    const author =
      typeof pkg.author === "string" ? pkg.author : pkg.author?.name;
    const repository =
      typeof pkg.repository === "string" ? pkg.repository : pkg.repository?.url;
    const files = licenseFiles(dir, pkg.license);
    return {
      name: pkg.name,
      version: pkg.version,
      license: pkg.license ?? "see license text",
      url:
        repository?.replace(/^git\+/, "").replace(/\.git$/, "") ??
        pkg.homepage ??
        `https://www.npmjs.com/package/${pkg.name}`,
      texts: files.length
        ? files
        : fallbackTexts(
            pkg.license,
            author?.replace(/\s*<[^>]*>/, "") ?? `the ${pkg.name} authors`,
          ),
    };
  });
}

function manualPackages() {
  const entries = JSON.parse(
    fs.readFileSync(path.join(dataDir, "manual.json"), "utf8"),
  );
  return entries.map((entry) => ({
    ...entry,
    texts: entry.files.map((file) =>
      fs.readFileSync(path.join(root, file), "utf8"),
    ),
  }));
}

function normalize(text) {
  return text
    .replace(/\r\n?/g, "\n")
    .replace(/[ \t]+$/gm, "")
    .trim();
}

// Packages sharing identical license texts are listed together above one
// copy of them.
function section(title, packages) {
  const groups = new Map();
  const byName = (a, b) =>
    a.name.localeCompare(b.name, "en") ||
    a.version.localeCompare(b.version, "en");
  for (const pkg of [...packages].sort(byName)) {
    const body = pkg.texts.map(normalize).join("\n\n---\n\n");
    const group = groups.get(body) ?? [];
    group.push(pkg);
    groups.set(body, group);
  }
  const rule = "=".repeat(78);
  const parts = [`${rule}\n${title} (${packages.length})\n${rule}`];
  for (const [body, group] of groups) {
    const names = group
      .map((p) => `  ${p.name} ${p.version} (${p.license})\n    ${p.url}`)
      .join("\n");
    parts.push(`${"-".repeat(78)}\n${names}\n\n${body}`);
  }
  return parts.join("\n\n");
}

const output =
  [
    "QwenASR Studio includes the following third-party software. Each entry",
    "lists the package, its version, its license, and where to find its source,",
    "followed by the license text it is distributed under.",
    "",
    section("Libraries, models and ported code", manualPackages()),
    section("Rust crates", rustPackages()),
    section("JavaScript packages", await npmPackages()),
  ].join("\n") + "\n";

if (process.argv.includes("--check")) {
  const current = fs.existsSync(outFile)
    ? fs.readFileSync(outFile, "utf8")
    : "";
  if (current !== output) {
    console.error(
      "src-tauri/resources/THIRD_PARTY_LICENSES.txt is out of date. Run `pnpm licenses:generate` and commit the result.",
    );
    process.exit(1);
  }
} else {
  fs.writeFileSync(outFile, output);
  console.log(
    `Wrote ${path.relative(root, outFile)} (${(output.length / 1024).toFixed(0)} KB)`,
  );
}
