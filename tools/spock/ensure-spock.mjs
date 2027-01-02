#!/usr/bin/env node
// Downloads and caches the checksum-pinned Spock CLI binary (v0.22.0) for this host.
// Prints the absolute path to the binary when run directly.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const VERSION = "v0.22.0";
const ARCHIVES = {
  "darwin-arm64": ["aarch64-apple-darwin.tar.gz", "cb58dde2b754d54b3ef20402a30f5d6d0300daa993e6a028bc938d2b41148fa0"],
  "darwin-x64": ["x86_64-apple-darwin.tar.gz", "e35221e5e6fb1318311ce0ac087ed11340989dcf2ba9f49d5c59747245591226"],
  "linux-arm64": ["aarch64-unknown-linux-musl.tar.gz", "aa1bdf397fd90bfd64edc14882d3ad339587e8e14dc606731ad4890c09cc4aed"],
  "linux-x64": ["x86_64-unknown-linux-musl.tar.gz", "2b94efb4002632d8218c001de8b9f19d88dcb10ae608737872704992b59caa01"],
  "win32-x64": ["x86_64-pc-windows-msvc.zip", "0abfa380c63533bc07ad3a44740efd2e615d95491ed8b00a31e438c860f113be"],
};

export function ensureSpock() {
  if (process.env.SPOCK_BIN && existsSync(process.env.SPOCK_BIN)) {
    return process.env.SPOCK_BIN;
  }
  const key = `${process.platform}-${process.arch}`;
  const entry = ARCHIVES[key];
  if (!entry) {
    throw new Error(`Unsupported host platform for pinned Spock ${VERSION}: ${key}`);
  }
  const [asset, expectedSha] = entry;
  const binaryName = process.platform === "win32" ? "spock.exe" : "spock";
  const cacheRoot = process.env.AXO_CACHE_DIR || join(homedir(), ".cache", "axo");
  const installDir = join(cacheRoot, "spock", VERSION, key);
  const binPath = join(installDir, binaryName);
  if (existsSync(binPath)) {
    return binPath;
  }

  const url = `https://github.com/leostera/spock/releases/download/${VERSION}/spock-${asset}`;
  const workDir = join(tmpdir(), `axo-spock-${process.pid}-${Date.now()}`);
  mkdirSync(workDir, { recursive: true });
  mkdirSync(installDir, { recursive: true });
  try {
    const archivePath = join(workDir, `spock-${asset}`);
    execFileSync("curl", ["-fsSL", "--retry", "3", "-o", archivePath, url], { stdio: "inherit" });
    const actualSha = createHash("sha256").update(readFileSync(archivePath)).digest("hex");
    if (actualSha !== expectedSha) {
      throw new Error(`Spock checksum mismatch for ${asset}: expected ${expectedSha}, got ${actualSha}`);
    }
    if (asset.endsWith(".zip")) {
      execFileSync("unzip", ["-oq", archivePath, "-d", installDir], { stdio: "inherit" });
    } else {
      execFileSync("tar", ["-xzf", archivePath, "-C", installDir], { stdio: "inherit" });
    }
    if (process.platform !== "win32") {
      chmodSync(binPath, 0o755);
    }
    if (!existsSync(binPath)) {
      throw new Error(`Spock binary missing after extracting ${asset} into ${installDir}`);
    }
    return binPath;
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.stdout.write(`${ensureSpock()}\n`);
}
