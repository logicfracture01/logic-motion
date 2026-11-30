const enabled =
  process.env.NO_COLOR === undefined &&
  (process.env.FORCE_COLOR !== undefined
    ? process.env.FORCE_COLOR !== "0"
    : Boolean(process.stdout.isTTY));

const wrap = (open, close) => (s) => (enabled ? `\x1b[${open}m${s}\x1b[${close}m` : String(s));

export const c = {
  bold: wrap(1, 22),
  dim: wrap(2, 22),
  italic: wrap(3, 23),
  underline: wrap(4, 24),
  red: wrap(31, 39),
  green: wrap(32, 39),
  yellow: wrap(33, 39),
  blue: wrap(34, 39),
  magenta: wrap(35, 39),
  cyan: wrap(36, 39),
  gray: wrap(90, 39),
  bgRed: wrap(41, 49),
};

export function out(s = "") {
  process.stdout.write(s + "\n");
}

export function err(s = "") {
  process.stderr.write(s + "\n");
}

export function banner() {
  return [
    c.cyan(c.bold("  logic") + "-" + c.bold("motion")),
    c.gray("  motion graphics for machines that think"),
  ].join("\n");
}

export function heading(s) {
  return `\n${c.bold(s)}`;
}

export function ok(s) {
  return `${c.green("✓")} ${s}`;
}

export function info(s) {
  return `${c.cyan("·")} ${s}`;
}

export function warn(s) {
  return `${c.yellow("!")} ${s}`;
}

export function fail(s) {
  return `${c.red("✗")} ${s}`;
}

export function kv(pairs) {
  const width = Math.max(...pairs.map(([k]) => String(k).length), 0);
  return pairs.map(([k, v]) => `  ${c.gray(String(k).padEnd(width))}  ${v}`).join("\n");
}

export function table(columns, rows) {
  const all = [columns.map((c2) => c2.header), ...rows.map((r) => r.map((v) => String(v ?? "")))];
  const widths = columns.map((col, i) => {
    const max = Math.max(...all.map((r) => visibleLength(r[i] ?? "")));
    return Math.min(col.max || 60, Math.max(max, visibleLength(col.header)));
  });
  const pad = (s, w) => {
    const len = visibleLength(s);
    return s + " ".repeat(Math.max(0, w - len));
  };
  const head = columns.map((col, i) => c.gray(pad(col.header, widths[i]))).join("  ");
  const body = rows.map((r) => r.map((v, i) => pad(String(v ?? ""), widths[i])).join("  "));
  return ["  " + head, "  " + c.gray("─".repeat(widths.reduce((a, b) => a + b + 2, 0))), ...body.map((l) => "  " + l)].join("\n");
}

function visibleLength(s) {
  return String(s).replace(/\x1b\[[0-9;]*m/g, "").length;
}

export function progressBar(percent, width = 28) {
  const p = Math.max(0, Math.min(100, percent));
  const filled = Math.round((p / 100) * width);
  return `[${c.cyan("█".repeat(filled))}${c.gray("░".repeat(width - filled))}] ${String(Math.round(p)).padStart(3)}%`;
}

export function progressLine(text) {
  if (enabled) process.stderr.write(`\r${text}\x1b[K`);
  else process.stderr.write(`${text}\n`);
}

export function clearProgress() {
  if (enabled) process.stderr.write("\r\x1b[K");
}
