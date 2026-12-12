import { createHash } from "node:crypto";
import { chmod, mkdir, mkdtemp, rename, rm } from "node:fs/promises";
import { resolve } from "node:path";

const target = Bun.argv[2] ?? Bun.spawnSync(["rustc", "--print", "host-tuple"]).stdout.toString().trim();
const releaseTag = "autobuild-2026-12-08-12-40";
const build = "ffmpeg-N-129650-g2b5f17425f";
const targets: Record<string, { platform: string; sha256: string }> = {
  "x86_64-unknown-linux-gnu": {
    platform: "linux64",
    sha256: "193960db91431a4be5b039ec511060783b455daf18bc8ea0755d689b649106a8",
  },
  "aarch64-unknown-linux-gnu": {
    platform: "linuxarm64",
    sha256: "83b648ad57ed69d2d2ff7bd535df5e1e0fe8f25b5d834c3e293749cec2abb8b6",
  },
  "x86_64-pc-windows-msvc": {
    platform: "win64",
    sha256: "54138c869a3221648afc4d0f1b08b636b2f201c18b77cfd7d2cebd8f76ce0570",
  },
};
const locked = targets[target];
if (!locked) throw new Error(`Unsupported FFmpeg target: ${target}`);
const { platform, sha256: expected } = locked;
const archiveRoot = `${build}-${platform}-gpl`;
const asset = `${archiveRoot}.${platform === "win64" ? "zip" : "tar.xz"}`;
const releaseUrl = `https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/${releaseTag}/${asset}`;

const root = resolve("src-tauri/binaries/ffmpeg", target);
const archive = resolve(root, asset);
await mkdir(root, { recursive: true });

async function download(url: string, destination: string) {
  const response = await fetch(url, { signal: AbortSignal.timeout(300_000) });
  if (!response.ok) throw new Error(`Download failed (${response.status}): ${url}`);
  const staging = `${destination}.${crypto.randomUUID()}.tmp`;
  try {
    await Bun.write(staging, response);
    if (await sha256(staging) !== expected) throw new Error("FFmpeg archive SHA-256 does not match the pinned release checksum");
    await rename(staging, destination);
  } finally {
    await rm(staging, { force: true });
  }
}

async function sha256(path: string) {
  const hash = createHash("sha256");
  for await (const chunk of Bun.file(path).stream()) hash.update(chunk);
  return hash.digest("hex");
}

if (!(await Bun.file(archive).exists()) || await sha256(archive) !== expected) {
  await download(releaseUrl, archive);
}

const staging = await mkdtemp(resolve(root, ".extract-"));
try {
  const result = platform === "win64"
    ? Bun.spawnSync(["tar", "-xf", archive, "--strip-components=2", "-C", staging,
      `${archiveRoot}/bin/ffmpeg.exe`, `${archiveRoot}/bin/ffprobe.exe`], { stderr: "inherit" })
    : Bun.spawnSync(["tar", "-xJf", archive, "--strip-components=2", "-C", staging,
      `${archiveRoot}/bin/ffmpeg`, `${archiveRoot}/bin/ffprobe`], { stderr: "inherit" });
  if (result.exitCode !== 0) throw new Error("Could not extract FFmpeg release executables");
  const notices = resolve(staging, "notices");
  await mkdir(notices);
  const licenseCopy = resolve(notices, "FFmpeg-Builds-LICENSE.txt");
  const license = platform === "win64"
    ? Bun.spawnSync(["tar", "-xf", archive, "-O", `${archiveRoot}/LICENSE.txt`])
    : Bun.spawnSync(["tar", "-xJf", archive, "-O", `${archiveRoot}/LICENSE.txt`]);
  if (license.exitCode !== 0 || license.stdout.length === 0) throw new Error("Could not extract FFmpeg license");
  await Bun.write(licenseCopy, license.stdout);
  const executableNames = platform === "win64" ? ["ffmpeg.exe", "ffprobe.exe"] : ["ffmpeg", "ffprobe"];
  for (const name of executableNames) {
    const binary = resolve(staging, name);
    if (platform !== "win64") await chmod(binary, 0o755);
    const probe = Bun.spawnSync([binary, "-version"]);
    const probeName = name.replace(/\.exe$/i, "");
    if (probe.exitCode !== 0 || !probe.stdout.toString().startsWith(`${probeName} version `)) throw new Error(`${name} executable verification failed`);
  }
  await Bun.write(resolve(notices, "FFmpeg-Builds-source.txt"),
    `FFmpeg binary archive: ${releaseUrl}\nRelease tag: ${releaseTag}\nSHA-256: ${expected}\nSource: https://github.com/FFmpeg-Builds/FFmpeg-Builds\n\n` +
    "This is a GPL build. The license text is included alongside these notices. See the linked project for build instructions. " +
    "Review upstream redistribution requirements before publishing.\n");
  const files = executableNames;
  const lines = [];
  for (const name of files) {
    const digest = await sha256(resolve(staging, name));
    lines.push(`${digest}  ${name}`);
  }
  await Bun.write(resolve(staging, "SHA256SUMS"), `${lines.join("\n")}\n`);
  const output = resolve(root, "prepared");
  await rm(output, { recursive: true, force: true });
  await rename(staging, output);
  console.log(`Prepared verified FFmpeg binaries for ${target}: ${output}`);
} catch (error) {
  await rm(staging, { recursive: true, force: true });
  throw error;
}
