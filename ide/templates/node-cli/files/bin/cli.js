#!/usr/bin/env node
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { greet, parseArgs } from "../lib/greet.js";

const here = dirname(fileURLToPath(import.meta.url));
const pkg = JSON.parse(readFileSync(join(here, "../package.json"), "utf8"));
const { flags, positional } = parseArgs(process.argv.slice(2));

if (flags.help) {
  console.log(`Usage: ${pkg.name} [--upper] [--shout] [name]`);
  console.log("");
  console.log(pkg.description);
  process.exit(0);
}
if (flags.version) {
  console.log(pkg.version);
  process.exit(0);
}

const name = positional[0] || "world";
console.log(greet(name, { upper: Boolean(flags.upper), shout: Boolean(flags.shout) }));
