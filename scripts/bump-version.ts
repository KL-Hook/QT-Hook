import { resolve } from "node:path";

// Bump the app version across every file that records it, keeping them in sync.
// Usage: bun run version:bump <x.y.z> [--dry-run]
const SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;

const args = Bun.argv.slice(2);
const dryRun = args.includes("--dry-run");
const positional = args.filter((arg) => arg !== "--dry-run");
const version = positional[0];
if (!version || positional.length !== 1 || !SEMVER.test(version)) {
  throw new Error("Usage: bun run version:bump <x.y.z> [--dry-run]");
}

interface Result {
  next: string;
  previous: string;
}

// package.json / tauri.conf.json: replace the top-level "version" in place so the
// rest of the file (formatting, key order) stays untouched.
function jsonVersion(content: string, next: string): Result {
  const data = JSON.parse(content) as { version?: unknown };
  if (typeof data.version !== "string") throw new Error('missing top-level "version"');
  const previous = data.version;
  const updated = content.replace(`"version": "${previous}"`, `"version": "${next}"`);
  if (updated === content) throw new Error("could not locate version literal verbatim");
  return { next: updated, previous };
}

// Cargo.toml: only the [package] section's version, never dependency versions.
function cargoToml(content: string, next: string): Result {
  const lines = content.split("\n");
  let inPackage = false;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*\[/.test(line)) {
      inPackage = /^\s*\[package\]\s*$/.test(line);
    } else if (inPackage) {
      const match = line.match(/^version\s*=\s*"([^"]*)"/);
      if (match) {
        lines[i] = line.replace(/"[^"]*"/, `"${next}"`);
        return { next: lines.join("\n"), previous: match[1] };
      }
    }
  }
  throw new Error("Cargo.toml [package] version not found");
}

// Cargo.lock: the version inside the [[package]] block named "tauri-hook" only.
// Block regex tolerates both LF and CRLF line endings.
function cargoLock(content: string, next: string): Result {
  const match = content.match(/(name = "tauri-hook"\r?\nversion = ")([^"]*)(")/);
  if (!match) throw new Error('Cargo.lock package "tauri-hook" version not found');
  const updated = content.replace(match[0], `${match[1]}${next}${match[3]}`);
  return { next: updated, previous: match[2] };
}

const edits: { path: string; apply: (content: string, version: string) => Result }[] = [
  { path: "package.json", apply: jsonVersion },
  { path: "src-tauri/tauri.conf.json", apply: jsonVersion },
  { path: "src-tauri/Cargo.toml", apply: cargoToml },
  { path: "src-tauri/Cargo.lock", apply: cargoLock },
];

// Phase 1: read and compute every change. Any failure throws before a single
// file is written, so a mid-run error cannot leave the versions half-bumped.
const planned: { file: string; path: string; next: string; previous: string; changed: boolean }[] = [];
for (const edit of edits) {
  const file = resolve(edit.path);
  const content = await Bun.file(file).text();
  const { next, previous } = edit.apply(content, version);
  planned.push({ file, path: edit.path, next, previous, changed: next !== content });
}

// Phase 2: write only after every change has been computed successfully.
for (const p of planned) {
  if (!p.changed) {
    console.log(`${p.path}: already ${version}`);
    continue;
  }
  if (!dryRun) await Bun.write(p.file, p.next);
  console.log(`${dryRun ? "[dry-run] " : ""}${p.path}: ${p.previous} -> ${version}`);
}

console.log(
  dryRun
    ? "\nDry run only; no files were modified."
    : `\nBumped to ${version}. Review the diff, then commit and tag v${version} to release.`,
);
