import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const FONT_EXT = /\.(ttf|otf|ttc)$/i;

export function fontDirs(project = null) {
  const dirs = [];
  const add = (dir) => {
    if (!dir) return;
    const abs = path.resolve(dir);
    if (!dirs.includes(abs) && fs.existsSync(abs)) dirs.push(abs);
  };
  for (const d of String(process.env.LOGIC_MOTION_FONTS || "").split(":")) add(d.trim());
  if (project) {
    add(path.join(project.dir, "fonts"));
    add(path.join(project.dir, "assets", "fonts"));
  }
  const prefix = process.env.PREFIX || "/data/data/com.termux/files/usr";
  add(path.join(prefix, "share", "fonts"));
  add("/system/fonts");
  add(path.join(os.homedir(), ".fonts"));
  add(path.join(os.homedir(), ".local", "share", "fonts"));
  return dirs;
}

function findConfDir() {
  const candidates = [
    path.join(process.env.PREFIX || "/data/data/com.termux/files/usr", "etc", "fonts", "conf.d"),
    "/etc/fonts/conf.d",
    "/usr/share/fontconfig/conf.avail",
  ];
  return candidates.find((d) => fs.existsSync(d)) || null;
}

/** Build (and write) a fontconfig file that includes the project's font folders. */
export function ensureFontConfig(project) {
  const dir = path.join(project.cacheDir(), "fontconfig");
  fs.mkdirSync(dir, { recursive: true });
  const conf = path.join(dir, "fonts.conf");
  const cache = path.join(dir, "cache");
  fs.mkdirSync(cache, { recursive: true });
  const dirs = fontDirs(project);
  const confDir = findConfDir();
  const xml = `<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
${dirs.map((d) => `  <dir>${escapeXml(d)}</dir>`).join("\n")}
  <cachedir>${escapeXml(cache)}</cachedir>
${confDir ? `  <include ignore_missing="yes">${escapeXml(confDir)}</include>` : ""}
</fontconfig>
`;
  let current = "";
  try {
    current = fs.readFileSync(conf, "utf8");
  } catch {}
  if (current !== xml) fs.writeFileSync(conf, xml);
  return conf;
}

function escapeXml(s) {
  return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

function listFiles(dir, depth = 0) {
  let out = [];
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory() && depth < 2) out = out.concat(listFiles(full, depth + 1));
    else if (entry.isFile() && FONT_EXT.test(entry.name)) out.push(full);
  }
  return out;
}

/** Read the family and style from a TTF/OTF/TTC without any dependencies. */
export function readFontName(file) {
  const buf = fs.readFileSync(file);
  if (buf.length < 12) throw new Error("not a font");
  let base = 0;
  if (buf.toString("latin1", 0, 4) === "ttcf") {
    if (buf.length < 16) throw new Error("bad TTC");
    base = buf.readUInt32BE(12);
  }
  const numTables = buf.readUInt16BE(base + 4);
  let nameOffset = -1;
  for (let i = 0; i < numTables; i++) {
    const rec = base + 12 + i * 16;
    if (rec + 16 > buf.length) break;
    if (buf.toString("latin1", rec, rec + 4) === "name") {
      nameOffset = buf.readUInt32BE(rec + 8);
      break;
    }
  }
  if (nameOffset < 0) throw new Error("no name table");
  const count = buf.readUInt16BE(nameOffset + 2);
  const stringOffset = buf.readUInt16BE(nameOffset + 4);
  const records = [];
  for (let i = 0; i < count; i++) {
    const rec = nameOffset + 6 + i * 12;
    if (rec + 12 > buf.length) break;
    const platform = buf.readUInt16BE(rec);
    const language = buf.readUInt16BE(rec + 4);
    const nameID = buf.readUInt16BE(rec + 6);
    const length = buf.readUInt16BE(rec + 8);
    const offset = buf.readUInt16BE(rec + 10);
    if (nameID !== 1 && nameID !== 2) continue;
    const start = nameOffset + stringOffset + offset;
    const raw = buf.subarray(start, start + length);
    if (raw.length < length) continue;
    let value;
    if (platform === 3 || platform === 0) {
      const chars = [];
      for (let j = 0; j + 1 < raw.length; j += 2) chars.push(raw.readUInt16BE(j));
      value = String.fromCharCode(...chars);
    } else {
      value = raw.toString("latin1");
    }
    value = value.replace(/\u0000/g, "").trim();
    if (!value) continue;
    const score = (platform === 3 ? 10 : 5) + (language === 0x409 ? 4 : 0);
    records.push({ nameID, value, score });
  }
  const family = best(records.filter((r) => r.nameID === 1)) || path.basename(file, path.extname(file));
  const style = best(records.filter((r) => r.nameID === 2)) || "Regular";
  return { family, style };
}

function best(records) {
  if (!records.length) return null;
  records.sort((a, b) => b.score - a.score);
  return records[0].value;
}

const scanCache = new Map();

/** Scan all known font folders, returning unique families. */
export function scanFonts(project = null, { refresh = false } = {}) {
  const key = fontDirs(project).join("|");
  if (!refresh && scanCache.has(key)) return scanCache.get(key);
  const seen = new Map();
  for (const dir of fontDirs(project)) {
    for (const file of listFiles(dir)) {
      let meta;
      try {
        meta = readFontName(file);
      } catch {
        continue;
      }
      const id = `${meta.family}\u0000${meta.style}`;
      if (!seen.has(id)) seen.set(id, { ...meta, file });
    }
  }
  const fonts = [...seen.values()].sort((a, b) =>
    a.family.toLowerCase().localeCompare(b.family.toLowerCase()) || a.style.localeCompare(b.style),
  );
  scanCache.set(key, fonts);
  return fonts;
}

export function fontFamilies(project = null) {
  return [...new Set(scanFonts(project).map((f) => f.family))].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
}
