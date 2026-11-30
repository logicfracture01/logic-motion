import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { missingTools } from "../src/ffmpeg.js";
import { cleanup, smallProject } from "./helpers.js";

const BIN = fileURLToPath(new URL("../bin/logic-motion.js", import.meta.url));
const missing = missingTools();

function mcp(cwd, messages) {
  const input = messages.map((m) => JSON.stringify(m)).join("\n") + "\n";
  const res = spawnSync(process.execPath, [BIN, "mcp"], { cwd, input, encoding: "utf8", timeout: 120000 });
  const responses = res.stdout
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => JSON.parse(line));
  return { res, responses };
}

function byId(responses, id) {
  return responses.find((m) => m.id === id);
}

test("MCP server exposes tools and edits a project", () => {
  const { dir, project } = smallProject({ width: 320, height: 180, duration: 1 });
  try {
    project.save();
    const messages = [
      { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2024-11-05", capabilities: {}, clientInfo: { name: "test", version: "1" } } },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      { jsonrpc: "2.0", id: 2, method: "tools/list" },
      { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "project_info", arguments: {} } },
      {
        jsonrpc: "2.0",
        id: 4,
        method: "tools/call",
        params: {
          name: "layer_add",
          arguments: { type: "shape", name: "Card", shape: "rect", width: 100, height: 50, fill: "#ff3366", position: [160, 90] },
        },
      },
      { jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "keyframe_set", arguments: { layer: "Card", property: "transform.rotation", time: 0, value: -10, ease: "easeOut" } } },
      { jsonrpc: "2.0", id: 6, method: "tools/call", params: { name: "keyframe_set", arguments: { layer: "Card", property: "transform.rotation", time: 1, value: 10 } } },
      { jsonrpc: "2.0", id: 7, method: "tools/call", params: { name: "layer_get", arguments: { layer: "Card" } } },
      { jsonrpc: "2.0", id: 8, method: "tools/call", params: { name: "no_such_tool", arguments: {} } },
      { jsonrpc: "2.0", id: 9, method: "resources/read", params: { uri: "logic-motion://schema" } },
      { jsonrpc: "2.0", id: 10, method: "ping" },
    ];
    const { res, responses } = mcp(dir, messages);
    assert.equal(res.status, 0, res.stderr);
    assert.equal(byId(responses, 1).result.serverInfo.name, "logic-motion");
    assert.equal(byId(responses, 1).result.protocolVersion, "2024-11-05");

    const tools = byId(responses, 2).result.tools;
    assert.ok(tools.length >= 30);
    const names = tools.map((t) => t.name);
    for (const required of ["project_create", "layer_add", "keyframe_set", "expression_set", "effect_add", "mask_add", "marker_add", "marker_list", "render", "still", "batch", "schema"]) {
      assert.ok(names.includes(required), `missing tool ${required}`);
    }

    const infoText = byId(responses, 3).result.content[0].text;
    assert.match(infoText, /"name": "Test"/);

    const added = byId(responses, 4);
    assert.ok(!added.result.isError, added.result.content[0].text);
    assert.ok(added.result.structuredContent.id.startsWith("l_"));

    const layer = JSON.parse(byId(responses, 7).result.content[0].text);
    assert.equal(layer.name, "Card");
    assert.equal(layer.keyframes["transform.rotation"].length, 2);

    const unknown = byId(responses, 8);
    assert.equal(unknown.result.isError, true);
    assert.match(unknown.result.content[0].text, /unknown tool/);

    const schema = byId(responses, 9);
    assert.match(schema.result.contents[0].text, /"name": "logic-motion"/);
    assert.deepEqual(byId(responses, 10).result, {});
  } finally {
    cleanup(dir);
  }
});

test("MCP still tool writes a frame", { skip: missing.length ? "missing render tools" : false }, () => {
  const { dir, project } = smallProject({ width: 160, height: 90, duration: 0.5 });
  try {
    project.save();
    const out = path.join(dir, "mcp-still.png");
    const { res, responses } = mcp(dir, [
      { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2024-11-05" } },
      { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "still", arguments: { at: 0.2, out } } },
    ]);
    assert.equal(res.status, 0, res.stderr);
    const result = byId(responses, 2).result;
    assert.ok(!result.isError, result.content[0].text);
    assert.equal(fs.readFileSync(out).toString("hex", 0, 8), "89504e470d0a1a0a");
  } finally {
    cleanup(dir);
  }
});
