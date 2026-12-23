import assert from "node:assert/strict";
import test from "node:test";
import { greet, parseArgs } from "../lib/greet.js";

test("greets by name", () => {
  assert.equal(greet("Ada"), "Hello, Ada!");
});

test("applies upper and shout", () => {
  assert.equal(greet("Ada", { upper: true, shout: true }), "HELLO, ADA!!");
});

test("parses flags and positionals", () => {
  const { flags, positional } = parseArgs(["--upper", "Ada", "--version"]);
  assert.equal(flags.upper, true);
  assert.equal(flags.version, true);
  assert.deepEqual(positional, ["Ada"]);
});
