import assert from "node:assert/strict";
import { test } from "node:test";

import {
  isCheckDue,
  isNewerVersion,
  UPDATE_CHECK_INTERVAL_MS,
} from "../src/lib/update-check.ts";

test("compares versions numerically", () => {
  assert.equal(isNewerVersion("0.1.14", "0.1.13"), true);
  assert.equal(isNewerVersion("0.1.10", "0.1.9"), true);
  assert.equal(isNewerVersion("v0.2.0", "0.1.14"), true);
  assert.equal(isNewerVersion("0.1.14", "0.1.14"), false);
  assert.equal(isNewerVersion("0.1.13", "0.1.14"), false);
});

test("never reports an unparsable version as newer", () => {
  assert.equal(isNewerVersion("nightly", "0.1.14"), false);
  assert.equal(isNewerVersion("0.2.0-beta.1", "0.1.14"), false);
});

test("checks at most once a day", () => {
  const day = UPDATE_CHECK_INTERVAL_MS;
  assert.equal(isCheckDue(null, 1_000), true);
  assert.equal(isCheckDue(1_000, 1_000 + day - 1), false);
  assert.equal(isCheckDue(1_000, 1_000 + day), true);
});

test("checks again when the clock moved back", () => {
  assert.equal(isCheckDue(5_000, 1_000), true);
});
