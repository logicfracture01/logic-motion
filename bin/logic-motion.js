#!/usr/bin/env node
import { main } from "../src/cli.js";
import { c, fail } from "../src/ui.js";
import { LogicError } from "../src/util.js";

const argv = process.argv.slice(2);

main(argv).catch((e) => {
  const message = e instanceof LogicError ? e.message : e?.stack || String(e);
  process.stderr.write(`\n${fail(c.bold("error:"))} ${message}\n`);
  if (!(e instanceof LogicError) && !process.env.DEBUG) {
    process.stderr.write(c.gray("\n  set DEBUG=1 for a stack trace\n"));
  }
  process.exitCode = e?.exitCode ?? 1;
});
