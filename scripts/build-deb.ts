import { createHash } from "node:crypto";
import { copyFile, mkdir, mkdtemp, readdir, rm } from "node:fs/promises";
import { resolve } from "node:path";

const args = Bun.argv.slice(2);
const profiles = ["lite", "full", "ytdlp", "ffmpeg"];
const profile = args[0];
if (!profiles.includes(profile) || args.slice(1).some((arg) => arg !== "--debug") || args.length > 2) {
  throw new Error("Usage: bun run build:deb <lite|full|ytdlp|ffmpeg> [--debug]");
}

function run(command: string[]): string {
  const result = Bun.spawnSync(command, { stderr: "inherit" });
  if (result.exitCode !== 0) throw new Error(`Failed: ${command.join(" ")}`);
  return result.stdout.toString().trim();
}

if (process.platform !== "linux") throw new Error("This command builds native Linux .deb packages");
const target = run(["rustc", "--print", "host-tuple"]);
const architecture = target.startsWith("x86_64-") ? "amd64" : target.startsWith("aarch64-") ? "arm64" : undefined;
if (!architecture) throw new Error(`Unsupported Debian architecture: ${target}`);
const debug = args.includes("--debug");
const binaries = resolve("src-tauri/binaries");
await mkdir(binaries, { recursive: true });
const staging = await mkdtemp(`${binaries}/deb-`);
try {
  const externalBin = [];
  if (profile === "full" || profile === "ytdlp") {
    run(["bun", "run", "scripts/prepare-ytdlp.ts", target]);
    externalBin.push("binaries/qt-hook-yt-dlp");
  }

  const files: Record<string, string> = {};
  if (profile === "full" || profile === "ffmpeg") {
    const customInput = process.env.QT_HOOK_FFMPEG_DIR;
    if (!customInput) run(["bun", "run", "scripts/prepare-ffmpeg.ts", target]);
    const input = customInput ?? resolve("src-tauri/binaries/ffmpeg", target, "prepared");
    const checksums = await Bun.file(resolve(input, "SHA256SUMS")).text();
    for (const name of ["ffmpeg", "ffprobe"]) {
      const program = resolve(staging, name);
      await copyFile(resolve(input, name), program);
      const expected = checksums.split(/\r?\n/).find((line) => line.slice(64).trim().replace(/^\*/, "") === name)?.slice(0, 64);
      const actual = createHash("sha256").update(new Uint8Array(await Bun.file(program).arrayBuffer())).digest("hex");
      if (actual !== expected?.toLowerCase()) throw new Error(`SHA-256 mismatch: ${name}`);
      await Bun.$`chmod 0755 ${program}`.quiet();
      const version = run([program, "-version"]);
      if (!version.startsWith(`${name} version `)) throw new Error(`Unexpected version output: ${name}`);
      files[`/usr/lib/QT-Hook/ffmpeg/${name}`] = program;
    }
    const notices = resolve(input, "notices");
    for (const entry of await readdir(notices, { withFileTypes: true })) {
      if (entry.isFile()) files[`/usr/share/doc/QT-Hook/ffmpeg/${entry.name}`] = resolve(notices, entry.name);
    }
  }
  const liteRoot = resolve("src-tauri/binaries/lite-build");
  await mkdir(liteRoot, { recursive: true });
  const marker = profile === "lite" ? resolve(liteRoot, "edition") : resolve(staging, "edition");
  const markerContents = `${profile}\n`;
  if (await Bun.file(marker).text().catch(() => "") !== markerContents) await Bun.write(marker, markerContents);
  files["/usr/lib/QT-Hook/edition"] = marker;

  // Keep the config file and all bundled resource paths stable for Cargo caching.
  const configPath = resolve("src-tauri/binaries/build-deb.conf.json");
  const config = JSON.stringify({ bundle: { externalBin, linux: { deb: { files } } } });
  const previousConfig = await Bun.file(configPath).text().catch(() => "");
  if (previousConfig.trim() !== config) await Bun.write(configPath, `${config}\n`);
  const build = Bun.spawnSync([
    "bun", "run", "tauri", "build", "--target", target, "--bundles", "deb",
    ...args.slice(1), "--config", configPath,
  ], { stdout: "inherit", stderr: "inherit" });
  if (build.exitCode !== 0) throw new Error("Tauri .deb build failed");
  const pkg = JSON.parse(await Bun.file("src-tauri/tauri.conf.json").text());
  const directory = resolve(process.env.CARGO_TARGET_DIR ?? "src-tauri/target", target, debug ? "debug" : "release", "bundle/deb");
  const stem = `${pkg.productName}_${pkg.version}_${architecture}`;
  const output = resolve("src-tauri/target/dist", `${stem}_${profile}${debug ? "_debug" : ""}.deb`);
  await mkdir(resolve(output, ".."), { recursive: true });
  const archive = resolve(directory, `${stem}.deb`);
  const contents = run(["dpkg-deb", "-c", archive]);
  const includes = (path: string) => contents.split("\n").some((line) =>
    line.endsWith(` ${path.slice(1)}`) || line.endsWith(` .${path}`),
  );
  for (const path of Object.keys(files)) {
    if (!includes(path)) throw new Error(`Missing packaged file: ${path}`);
  }
  if (includes("/usr/bin/qt-hook-yt-dlp") !== (externalBin.length > 0)) {
    throw new Error("Packaged yt-dlp does not match the selected edition");
  }
  await copyFile(archive, output);
  console.log(output);
} finally {
  await rm(staging, { recursive: true, force: true });
}
