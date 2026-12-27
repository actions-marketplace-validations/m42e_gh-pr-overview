// gh extension install matches the Go GOOS-GOARCH suffix, including .exe on Windows.
export const platforms = [
  ["linux", "x64", "x86_64-unknown-linux-gnu", "linux-amd64"],
  ["linux", "arm64", "aarch64-unknown-linux-gnu", "linux-arm64"],
  ["darwin", "x64", "x86_64-apple-darwin", "darwin-amd64"],
  ["darwin", "arm64", "aarch64-apple-darwin", "darwin-arm64"],
  ["win32", "x64", "x86_64-pc-windows-msvc", "windows-amd64.exe"],
  ["win32", "arm64", "aarch64-pc-windows-msvc", "windows-arm64.exe"],
].map(([os, arch, target, suffix]) => ({ os, arch, target, asset: `gh-pr-overview-${suffix}` }));

export function localPlatform(os = process.platform, arch = process.arch) {
  return platforms.find((entry) => entry.os === os && entry.arch === arch);
}
