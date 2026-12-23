import assert from "node:assert/strict";
import test from "node:test";
import { clamp, slugify } from "../src/index.js";

test("clamp keeps values in range", () => {
  assert.equal(clamp(5, 0, 10), 5);
  assert.equal(clamp(-3, 0, 10), 0);
  assert.equal(clamp(42, 0, 10), 10);
  assert.throws(() => clamp(1, 5, 2), RangeError);
});

test("slugify builds url-safe slugs", () => {
  assert.equal(slugify("  Hello, World!  "), "hello-world");
  assert.equal(slugify("Already Slugged"), "already-slugged");
});
