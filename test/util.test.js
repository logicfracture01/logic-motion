import assert from "node:assert/strict";
import test from "node:test";
import {
  LogicError,
  bytes,
  clamp,
  easingFor,
  even,
  formatDuration,
  formatTime,
  lerp,
  normColor,
  normFill,
  parseSize,
  parseTime,
  parseValue,
  round,
} from "../src/util.js";

test("parseTime understands numbers, units and clocks", () => {
  assert.equal(parseTime(1.5), 1.5);
  assert.equal(parseTime("2"), 2);
  assert.equal(parseTime("90s"), 90);
  assert.equal(parseTime("1m30s"), 90);
  assert.equal(parseTime("250ms"), 0.25);
  assert.equal(parseTime("2:10"), 130);
  assert.equal(parseTime("00:02:10.5"), 130.5);
  assert.equal(parseTime("-2s"), -2);
  assert.throws(() => parseTime("soon"), LogicError);
  assert.throws(() => parseTime(""), LogicError);
});

test("durations format compactly", () => {
  assert.equal(formatDuration(0), "0:00");
  assert.equal(formatDuration(65), "1:05");
  assert.equal(formatDuration(3725), "1:02:05");
  assert.equal(formatTime(65.5), "00:01:05.500");
});

test("colours normalise hex, short hex and names", () => {
  assert.equal(normColor("#F06"), "#ff0066");
  assert.equal(normColor("#FF0066"), "#ff0066");
  assert.equal(normColor("white"), "#ffffff");
  assert.throws(() => normColor("not-a-colour!"), LogicError);
});

test("fills accept solids, gradients, none and shorthand", () => {
  assert.equal(normFill("#123456"), "#123456");
  assert.equal(normFill("none"), "none");
  const g = normFill({ type: "linear", angle: 45, stops: [{ at: 0, color: "#f00" }, { at: 1, color: "#00f", opacity: 0.5 }] });
  assert.equal(g.type, "linear");
  assert.equal(g.stops.length, 2);
  assert.equal(g.stops[0].color, "#ff0000");
  assert.throws(() => normFill({ type: "linear", stops: [{ color: "#fff" }] }), LogicError);
});

test("sizes and small maths", () => {
  assert.deepEqual(parseSize("1920x1080"), { width: 1920, height: 1080 });
  assert.deepEqual(parseSize("640×360"), { width: 640, height: 360 });
  assert.throws(() => parseSize("big"), LogicError);
  assert.equal(even(319), 320);
  assert.equal(even(320), 320);
  assert.equal(clamp(12, 0, 10), 10);
  assert.deepEqual(lerp([0, 10], [10, 20], 0.5), [5, 15]);
  assert.deepEqual(round([1.23456, 2.34567], 2), [1.23, 2.35]);
});

test("easing endpoints are stable", () => {
  for (const name of ["linear", "ease", "easeIn", "easeOut", "easeInOut", "expoOut", "backOut"]) {
    const f = easingFor(name);
    assert.ok(Math.abs(f(0)) < 1e-6, `${name}(0)`);
    assert.ok(Math.abs(f(1) - 1) < 1e-6, `${name}(1)`);
    const mid = f(0.5);
    assert.ok(Number.isFinite(mid), `${name}(0.5)`);
  }
  assert.equal(easingFor("hold")(0.9), 0);
  assert.throws(() => easingFor("bogus-ease"), LogicError);
});

test("CLI values coerce sensibly", () => {
  assert.equal(parseValue("42"), 42);
  assert.equal(parseValue("true"), true);
  assert.equal(parseValue("null"), null);
  assert.deepEqual(parseValue("[1,2]"), [1, 2]);
  assert.deepEqual(parseValue("10,20"), [10, 20]);
  assert.equal(parseValue("hello"), "hello");
});

test("bytes are human readable", () => {
  assert.match(bytes(512), /B/);
  assert.match(bytes(2048), /KB/);
});
