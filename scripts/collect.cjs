const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");
const {createHash} = require("node:crypto");
const {version} = require("../package.json");
const target = process.argv[2];
const dir = "installers";
if (target) {
  const root = path.join("src-tauri","target",target,"release","bundle");
  fs.mkdirSync(dir);
  const expected = target.includes("windows") ? [".msi", "-setup.exe"] :
    [target.startsWith("aarch64") ? "_aarch64.dmg" : "_x64.dmg"];
  const files = fs.readdirSync(root,{recursive:true});
  for (const ext of expected) {
    const matches = files.filter(file => file.endsWith(ext) && file.includes(version));
    assert.equal(matches.length,1,"Missing or ambiguous package: "+ext);
    const file = matches[0];
    fs.copyFileSync(path.join(root,file),path.join(dir,path.basename(file)));
  }
} else {
  const files = fs.readdirSync(dir).sort();
  assert.equal(files.length,4);
  for (const suffix of ["_aarch64.dmg","_x64.dmg","-setup.exe",".msi"]) {
    assert.ok(files.some(f => f.includes(version) && f.endsWith(suffix)));
  }
  const sums = files.map(file => {
    const data = fs.readFileSync(path.join(dir,file));
    assert.ok(data.length > 100000, file);
    return createHash("sha256").update(data).digest("hex")+"  "+file;
  }).join("\n")+"\n";
  fs.writeFileSync(path.join(dir,"SHA256SUMS.txt"),sums);
  console.log(sums);
}
