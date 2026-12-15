// The release version lives in one file (VERSION). The places that must agree with it are checked here, so a
// release cannot ship an app, host or installer that reports another number.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");
const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$/;

test("VERSION is a semantic version and the other version fields share its core", () => {
  const version = read("VERSION").trim();
  assert.match(version, SEMVER);
  const core = version.split("-")[0];
  assert.equal(read("host/Cargo.toml").match(/^version\s*=\s*"([^"]+)"/m)[1], core, "host/Cargo.toml");
  assert.equal(read("app/pubspec.yaml").match(/^version:\s*([0-9.]+)/m)[1], core, "app/pubspec.yaml");
  assert.equal(read("app/lib/src/screens/settings_screen.dart").match(/const appVersion = '([^']+)'/)[1], core, "settings_screen.dart");
});

test("no workflow hard-codes a release version", () => {
  assert.doesNotMatch(read(".github/workflows/package.yml"), /-Version '0\.1\.0-alpha/);
});
