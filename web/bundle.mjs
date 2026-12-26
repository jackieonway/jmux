import fs from "node:fs";
import { createHash } from "node:crypto";
import { extname } from "node:path";
const version = fs
  .readFileSync("../Cargo.toml", "utf8")
  .match(/^version = "([^"]+)"/m)[1];
const sha = (data) => createHash("sha256").update(data).digest("hex");
const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript",
  ".mjs": "application/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".webmanifest": "application/manifest+json",
  ".png": "image/png",
  "": "text/plain",
};
const paths = [
  "index.html",
  ...fs
    .readdirSync("dist/assets")
    .sort()
    .map((n) => "assets/" + n),
];
paths.push(
  "icon.svg",
  "manifest.webmanifest",
  "apple-touch-icon.png",
  "icon-192.png",
  "icon-512.png",
  "maskable.png",
  "vendor/xterm.js",
  "vendor/xterm.css",
  "vendor/LICENSE",
);
function entry(file) {
  const mime = types[extname(file)];
  if (!mime) throw Error(file);
  return {
    path: "/" + file,
    mime,
    sha256: sha(fs.readFileSync("dist/" + file)),
  };
}
// Diagnostic pages are served directly and never added to the main app's offline cache.
const diagnostics = ["input-check/index.html", "input-check/manifest.webmanifest"];
const template = fs.readFileSync("sw.js", "utf8");
const revision = sha(JSON.stringify([version, paths.map(entry), diagnostics.map(entry), template]));
const html = fs
  .readFileSync("dist/index.html", "utf8")
  .replace("__ASSET_REVISION__", revision);
fs.writeFileSync("dist/index.html", html);
const files = paths.map(entry);
fs.writeFileSync(
  "dist/sw.js",
  template
    .replace("__VERSION__", version)
    .replace("__REV__", revision)
    .replace("__FILES__", JSON.stringify(files)),
);
files.push(entry("sw.js"), ...diagnostics.map(entry));
fs.writeFileSync(
  "dist/bundle.json",
  JSON.stringify({ version, revision, files }, null, 2),
);
