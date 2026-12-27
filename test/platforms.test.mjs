import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { localPlatform, platforms } from "../src/cli/platforms.mjs";

test("each OS and CPU combination has one gh release asset and Rust target", () => {
  assert.equal(platforms.length, 6);
  for (const [os, goOS, abi] of [
    ["linux", "linux", "unknown-linux-gnu"],
    ["darwin", "darwin", "apple-darwin"],
    ["win32", "windows", "pc-windows-msvc"],
  ]) {
    for (const [arch, goArch, cpu] of [["x64", "amd64", "x86_64"], ["arm64", "arm64", "aarch64"]]) {
      const expected = `${goOS}-${goArch}${os === "win32" ? ".exe" : ""}`;
      const entry = localPlatform(os, arch);
      assert.equal(entry.target, `${cpu}-${abi}`);
      assert.equal(entry.asset, "gh-pr-overview-" + expected);
      assert.deepEqual(platforms.filter(({ asset }) => asset.endsWith(expected)), [entry]);
    }
  }
  assert.equal(localPlatform("linux", "ia32"), undefined);
  assert.equal(localPlatform("freebsd", "x64"), undefined);
});

test("the native binary and checkout launcher agree with this runner", {
  skip: !process.env.PR_OVERVIEW_EXPECTED_ASSET,
}, () => {
  const root = fileURLToPath(new URL("../", import.meta.url));
  const { asset, target } = localPlatform();
  assert.equal(asset, process.env.PR_OVERVIEW_EXPECTED_ASSET);
  assert.equal(target, process.env.CARGO_BUILD_TARGET);
  const version = execFileSync(join(root, "dist", asset), ["--version"], { encoding: "utf8" });
  assert.ok(version.trim().endsWith(`(${target})`), version);
  assert.equal(execFileSync(process.execPath, [join(root, "gh-pr-overview"), "--version"], {
    cwd: join(root, "test"), encoding: "utf8",
  }), version);
});
