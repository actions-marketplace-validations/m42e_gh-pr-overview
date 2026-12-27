import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { localPlatform, platforms } from "../src/cli/platforms.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const target = process.env.CARGO_BUILD_TARGET || localPlatform()?.target;
const platform = platforms.find((entry) => entry.target === target);
if (!platform) {
  throw new Error(`Unsupported Rust target: ${target ?? process.platform + "/" + process.arch}`);
}
const dir = resolve(root, process.env.CARGO_TARGET_DIR || "target");
const executable = platform.os === "win32" ? "gh-pr-overview.exe" : "gh-pr-overview";
const output = resolve(root, "dist", platform.asset);
execFileSync(
  "cargo",
  ["build", "--release", "--locked", "--target", target, "--target-dir", dir],
  { cwd: root, stdio: "inherit" },
);
mkdirSync(resolve(root, "dist"), { recursive: true });
copyFileSync(resolve(dir, target, "release", executable), output);
console.log(output);
