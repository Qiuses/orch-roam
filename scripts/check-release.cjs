const assert = require("node:assert/strict");
const fs = require("node:fs");
const {version} = require("../package.json");
const lock = require("../package-lock.json");
const read = file => fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n");
const toml = read("src-tauri/Cargo.toml");
const cargoLock = read("src-tauri/Cargo.lock");
assert.match(version, /^\d+\.\d+\.\d+$/);
for (const v of [lock.version, lock.packages[""].version, require("../src-tauri/tauri.conf.json").version,
  toml.match(/^version = "([^"]+)"/m)[1],
  cargoLock.match(/name = "orch-roam"\nversion = "([^"]+)"/)[1]]) assert.equal(v,version);
assert.ok(read("ui/index.html").includes('class="brand-ver">v'+version+'<'));
if (process.env.GITHUB_REF_TYPE === "tag") assert.equal(process.env.GITHUB_REF_NAME,"v"+version);
const section = read("CHANGELOG.md").split(/^## /m)[1];
assert.ok(section.startsWith("v"+version+" "));
if (process.argv.includes("--notes")) fs.writeFileSync("release-notes.md",section.trim()+"\n");
console.log("Release metadata consistent:", version);
