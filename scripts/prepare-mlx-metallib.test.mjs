import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { findMetallibs } from "./prepare-mlx-metallib.mjs";

test("finds metallibs from current and legacy Qwen Cargo build directories", (t) => {
  const targetRoot = fs.mkdtempSync(
    path.join(os.tmpdir(), "qwenasr-metallib-"),
  );
  t.after(() => fs.rmSync(targetRoot, { recursive: true, force: true }));

  const currentPath = createMetallib(
    targetRoot,
    "release",
    "qwen3-asr-rs-current",
  );
  const legacyPath = createMetallib(targetRoot, "release", "qwen3_asr-legacy");
  createMetallib(targetRoot, "release", "unrelated-crate-build");

  assert.deepEqual(
    findMetallibs([targetRoot], ["release"]).sort(),
    [currentPath, legacyPath].sort(),
  );
});

test("only searches the requested Cargo profile", (t) => {
  const targetRoot = fs.mkdtempSync(
    path.join(os.tmpdir(), "qwenasr-metallib-"),
  );
  t.after(() => fs.rmSync(targetRoot, { recursive: true, force: true }));

  const debugPath = createMetallib(targetRoot, "debug", "qwen3-asr-rs-debug");
  createMetallib(targetRoot, "release", "qwen3-asr-rs-release");

  assert.deepEqual(findMetallibs([targetRoot], ["debug"]), [debugPath]);
});

test("finds metallibs in the Cargo 1.100 per-package build layout", (t) => {
  const targetRoot = fs.mkdtempSync(
    path.join(os.tmpdir(), "qwenasr-metallib-"),
  );
  t.after(() => fs.rmSync(targetRoot, { recursive: true, force: true }));

  const nestedPath = createMetallib(
    targetRoot,
    "release",
    path.join("qwen3-asr-rs", "0123456789abcdef"),
  );
  fs.mkdirSync(
    path.join(targetRoot, "release", "build", "qwen3-asr-rs", "fedcba", "out"),
    { recursive: true },
  );
  createMetallib(
    targetRoot,
    "release",
    path.join("unrelated-crate", "0123456789abcdef"),
  );

  assert.deepEqual(findMetallibs([targetRoot], ["release"]), [nestedPath]);
});

function createMetallib(targetRoot, profile, buildDirectory) {
  const metallibPath = path.join(
    targetRoot,
    profile,
    "build",
    buildDirectory,
    "out",
    "lib",
    "mlx.metallib",
  );
  fs.mkdirSync(path.dirname(metallibPath), { recursive: true });
  fs.writeFileSync(metallibPath, buildDirectory);
  return metallibPath;
}
