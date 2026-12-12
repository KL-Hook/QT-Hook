import { resolve } from "node:path";

// Bump the app version across every file that records it, keeping them in sync.
// Usage: bun run version:bump <x.y.z> [--dry-run]
const VERSION = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(0|[1-9]\d*))?$/;

const args = Bun.argv.slice(2);
const dryRun = args.includes("--dry-run");
const positional = args.filter((arg) => arg !== "--dry-run");
const version = positional[0];
const parts = version?.match(VERSION);
if (!parts || positional.length !== 1 || Number(parts[4] ?? 0) > 65535) {
  throw new Error("Usage: bun run version:bump <x.y.z[-N]> [--dry-run] (MSI: N = 0..65535)");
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
  if (previous === next) return { next: content, previous };
  const updated = content.replace(/("version"\s*:\s*")[^"]*"/, (_, prefix: string) => `${prefix}${next}"`);
  if (JSON.parse(updated).version !== next) throw new Error("could not locate top-level version");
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

// 先读取并验证所有改动，预检失败时不写文件。
const planned: { file: string; path: string; next: string; previous: string; changed: boolean }[] = [];
for (const edit of edits) {
  const file = resolve(edit.path);
  const content = await Bun.file(file).text();
  const { next, previous } = edit.apply(content, version);
  planned.push({ file, path: edit.path, next, previous, changed: next !== content });
}

if (new Set(planned.map((p) => p.previous)).size !== 1) {
  throw new Error(`Version mismatch: ${planned.map((p) => `${p.path}=${p.previous}`).join(", ")}`);
}
if (!planned.some((p) => p.changed)) {
  console.log(`All ${planned.length} files already at ${version}.`);
  process.exit(0);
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
