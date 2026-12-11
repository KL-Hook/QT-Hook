import { createHash, randomUUID } from "node:crypto";
import { chmod, mkdir, rename, rm } from "node:fs/promises";

// Pin both the release and the official asset's SHA-256 for each target.
const version = "2026.12.06";
const macos = ["yt-dlp_macos", "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417"] as const;
const assets: Record<string, readonly [string, string]> = {
  "x86_64-unknown-linux-gnu": ["yt-dlp_linux", "babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046"],
  "aarch64-unknown-linux-gnu": ["yt-dlp_linux_aarch64", "08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31"],
  "x86_64-apple-darwin": macos,
  "aarch64-apple-darwin": macos,
  "x86_64-pc-windows-msvc": ["yt-dlp.exe", "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5"],
};

const target = Bun.argv[2] ?? Bun.spawnSync(["rustc", "--print", "host-tuple"]).stdout.toString().trim();
const asset = Object.hasOwn(assets, target) ? assets[target] : undefined;
if (!asset) throw new Error(`Unsupported yt-dlp target: ${target}`);
const [name, expected] = asset;
const directory = new URL("../src-tauri/binaries/", import.meta.url);
const suffix = name.endsWith(".exe") ? ".exe" : "";
const destination = new URL(`qt-hook-yt-dlp-${target}${suffix}`, directory);
const digest = (data: ArrayBuffer) => createHash("sha256").update(new Uint8Array(data)).digest("hex");
const cached = Bun.file(destination);

if (!(await cached.exists()) || digest(await cached.arrayBuffer()) !== expected) {
  const response = await fetch(`https://github.com/yt-dlp/yt-dlp/releases/download/${version}/${name}`, {
    signal: AbortSignal.timeout(120_000),
  });
  if (!response.ok) throw new Error(`yt-dlp download failed: HTTP ${response.status}`);
  const data = await response.arrayBuffer();
  if (digest(data) !== expected) throw new Error("yt-dlp SHA-256 mismatch");
  await mkdir(directory, { recursive: true });
  const temporary = new URL(`${randomUUID()}.tmp`, directory);
  try {
    await Bun.write(temporary, data);
    await rename(temporary, destination);
  } finally {
    await rm(temporary, { force: true });
  }
}
if (process.platform !== "win32") await chmod(destination, 0o755);
console.log(`Prepared yt-dlp ${version} (${target})`);
