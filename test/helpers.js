import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createProject } from "../src/project.js";

export function tmpDir(prefix = "lm-test-") {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

export function smallProject(options = {}) {
  const dir = tmpDir();
  const project = createProject(dir, {
    name: options.name || "Test",
    width: options.width || 320,
    height: options.height || 180,
    fps: options.fps || 24,
    duration: options.duration || 1,
  });
  return { dir, project, comp: project.comps[0] };
}

export function cleanup(dir) {
  fs.rmSync(dir, { recursive: true, force: true });
}

export function pngSize(buf) {
  const sig = buf.subarray(0, 8).toString("hex");
  if (sig !== "89504e470d0a1a0a") return null;
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}
