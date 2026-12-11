import process from "node:process";
import { mkdir, mkdtemp, readdir, rename, rm } from "node:fs/promises";
import { join } from "node:path";
import { Buffer } from "node:buffer";

const output = "dist";
if (process.env.TAURI_SKIP_FRONTEND_BUILD === "1" && await Bun.file(join(output, "index.html")).exists()) {
  console.log("Using prebuilt frontend assets from dist.");
  process.exit(0);
}
const staging = await mkdtemp(".tauri-frontend-");
const candidate = join(staging, "dist");
const backup = join(staging, "previous");

async function sameTree(left: string, right: string): Promise<boolean> {
  const [a, b] = await Promise.all([
    readdir(left, { withFileTypes: true, recursive: true }),
    readdir(right, { withFileTypes: true, recursive: true }).catch((error) => {
      if (error.code === "ENOENT") return undefined;
      throw error;
    }),
  ]);
  if (!b || a.length !== b.length) return false;

  const entries = new Map(b.map((entry) => [join(entry.parentPath.slice(right.length), entry.name), entry]));
  for (const entry of a) {
    const path = join(entry.parentPath.slice(left.length), entry.name);
    const previous = entries.get(path);
    if (!previous) return false;
    if (entry.isDirectory() && previous.isDirectory()) continue;
    if (!entry.isFile() || !previous.isFile()) return false;
    const [next, current] = await Promise.all([
      Bun.file(join(left, path)).arrayBuffer(),
      Bun.file(join(right, path)).arrayBuffer(),
    ]);
    if (!Buffer.from(next).equals(Buffer.from(current))) return false;
  }
  return true;
}

try {
  await mkdir(candidate);
  const exit = Bun.spawnSync(["bun", "run", "build", "--outDir", candidate], {
    stdout: "inherit",
    stderr: "inherit",
  });
  if (exit.exitCode !== 0) throw new Error("Frontend build failed");

  if (await sameTree(candidate, output)) {
    console.log("Frontend assets unchanged; keeping dist for Cargo cache reuse.");
  } else {
    const hadPrevious = await rename(output, backup).then(() => true, (error) => {
      if (error.code === "ENOENT") return false;
      throw error;
    });
    try {
      await rename(candidate, output);
    } catch (error) {
      if (hadPrevious) await rename(backup, output);
      throw error;
    }
  }
} finally {
  await rm(candidate, { recursive: true, force: true });
  // A failed rollback leaves the old assets here for recovery.
  if (await Bun.file(join(output, "index.html")).exists()) await rm(backup, { recursive: true, force: true });
  const { rmdir } = await import("node:fs/promises");
  await rmdir(staging).catch((error) => { if (error.code !== "ENOTEMPTY") throw error; });
}
