import { readFileSync, writeFileSync, readdirSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { randomBytes, createHash } from "node:crypto";
import { join } from "node:path";
import {
  grammarAsset,
  hasDedicatedFunctions,
  tagQuerySource,
  extensions,
  filenames,
} from "../src/parsing/grammar-catalog.mjs";

const require = createRequire(import.meta.url);
const names = Object.keys(require("tree-sitter-wasm/manifest.json"));
const config = process.env.PR_OVERVIEW_LANGUAGES || "languages.txt";
const selected = new Set(
  readFileSync(config, "utf8").trim().split(/\s+/).filter(Boolean),
);
for (const name of selected)
  if (!names.includes(name)) throw Error("Unknown grammar: " + name);

function asset(name) {
  const wasm = gzipSync(readFileSync(grammarAsset(name)), { level: 6 });
  // This class reference is incompatible with the bundled C# grammar.
  let query = tagQuerySource(name) ?? "";
  if (name === "c_sharp")
    query = query.replace(/^\(type_parameter_constraint .*$/m, "");
  const kind = hasDedicatedFunctions(name)
    ? "Functions"
    : ["json", "yaml", "toml", "markdown"].includes(name)
      ? "Structure"
      : query
        ? "Tags"
        : "Parse only";
  if (kind !== "Tags") query = "";
  return {
    name,
    kind,
    query,
    wasm,
    size: wasm.length + Buffer.byteLength(query),
  };
}

if (process.argv[2] === "build") {
  const out = process.argv[3];
  const rows = [];
  // Only explicit --plugin invocations need the Node compatibility files.
  const files = {};
  const add = (path) => {
    files[path] = readFileSync(path).toString("base64");
  };
  for (const path of [
    "LICENSE",
    "change-overview.mjs",
    ...readdirSync("src", { recursive: true })
      .filter((p) => /\.(html|mjs)$/.test(p))
      .map((p) => "src/" + p),
  ])
    add(path);
  for (const pkg of Object.keys(require("../package.json").dependencies)) {
    const dir = "node_modules/" + pkg;
    add(dir + "/package.json");
    for (const f of readdirSync(dir))
      if (/^(license|notice|copying)/i.test(f)) add(dir + "/" + f);
  }
  for (const ext of ["js", "wasm"])
    add("node_modules/@vscode/tree-sitter-wasm/wasm/tree-sitter." + ext);
  const manifest = Object.fromEntries([...selected].map(name => [name, tagQuerySource(name) ? ["tags"] : []]));
  files["node_modules/tree-sitter-wasm/manifest.json"] = Buffer.from(
    JSON.stringify(manifest),
  ).toString("base64");
  writeFileSync(join(out, "compat.gz"), gzipSync(JSON.stringify(files)));
  const { types, fileType } = await import("../src/report/file-types.mjs");
  writeFileSync(
    join(out, "catalog.json"),
    JSON.stringify({
      extensions: Object.fromEntries(extensions),
      filenames: Object.fromEntries(filenames),
      types: Object.fromEntries(
        types.flatMap(([, , , ...matches]) =>
          matches.map((m) => [
            m.toLowerCase(),
            fileType(m.startsWith(".") ? "x" + m : m),
          ]),
        ),
      ),
    }),
  );
  for (const name of selected) {
    const { kind, query, wasm } = asset(name);
    const path = grammarAsset(name)
      .slice(process.cwd().length + 1)
      .replaceAll("\\", "/");
    if (!path.startsWith("node_modules/") || path.includes(".."))
      throw Error("Invalid asset path: " + path);
    writeFileSync(join(out, name + ".gz"), wasm);
    rows.push(
      "Grammar { path: " +
        JSON.stringify(path) +
        ", name: " +
        JSON.stringify(name) +
        ", kind: " +
        JSON.stringify(kind) +
        ", query: " +
        JSON.stringify(query) +
        ', bytes: include_bytes!("' +
        name +
        '.gz") }',
    );
  }
  writeFileSync(join(out, "grammars.rs"), "&[\n" + rows.join(",\n") + "\n]");
  const template = readFileSync("src/report/preview.html", "utf8").replaceAll(
    "\r\n",
    "\n",
  );
  const hash = createHash("sha256")
    .update(/<script>([\s\S]*?)<\/script>/.exec(template)[1])
    .digest("base64");
  writeFileSync(
    join(out, "preview.html"),
    template.replaceAll("{{SCRIPT_HASH}}", "sha256-" + hash),
  );
} else {
  const data = names
    .map((name) => {
      const { kind, size } = asset(name);
      return { name, kind, size, checked: selected.has(name) };
    })
    .sort((a, b) => b.size - a.size);
  const route = "/" + randomBytes(16).toString("hex");
  const html = readFileSync(
    new URL("./languages.html", import.meta.url),
    "utf8",
  );
  const server = createServer(async (req, res) => {
    const origin = "http://127.0.0.1:" + server.address().port;
    if (req.url !== route || req.headers.host !== origin.slice(7))
      return res.writeHead(404).end();
    if (req.method === "GET")
      return res
        .writeHead(200, {
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "no-store",
          "Referrer-Policy": "no-referrer",
        })
        .end(
          html.replace(
            "/*DATA*/",
            JSON.stringify(
              data.map((r) => ({ ...r, checked: selected.has(r.name) })),
            ),
          ),
        );
    if (req.method !== "POST" || req.headers.origin !== origin)
      return res.writeHead(403).end();
    try {
      let body = "";
      for await (const chunk of req) {
        body += chunk;
        if (body.length > 4096) throw Error();
      }
      const list = JSON.parse(body);
      if (!Array.isArray(list) || list.some((n) => !names.includes(n)))
        throw Error();
      const next = new Set(list);
      writeFileSync(config, names.filter((n) => next.has(n)).join("\n") + "\n");
      selected.clear();
      for (const name of next) selected.add(name);
      res.end(
        "Saved " +
          selected.size +
          " languages. Rebuild with cargo build --release.",
      );
    } catch {
      res.writeHead(400).end("Could not save selection.");
    }
  });
  server.listen(0, "127.0.0.1", () =>
    console.log("http://127.0.0.1:" + server.address().port + route),
  );
}
