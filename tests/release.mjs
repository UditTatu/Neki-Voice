// Run with no arguments for fixture tests, or pass the built dist directory.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const digest = bytes => createHash("sha256").update(bytes).digest("hex");

function verify(catalog, wasm, library, expectedURL) {
   assert.ok(Array.isArray(catalog) && catalog.length === 1, "Expected one catalog entry");
   const [entry] = catalog;
   assert.equal(entry.name, "neki-voice");
   assert.equal(entry.platform, "macos");
   assert.equal(entry.format, "wasm");
   assert.equal(entry.url, "neki-voice.wasm");
   assert.ok(entry.warning?.trim(), "Missing native code warning");
   assert.ok(library.length > 0, "Empty native library");
   assert.equal(entry.sha256, digest(wasm), "Catalog hash does not match WASM");
   assert.ok(wasm.includes(digest(library)), "WASM is missing the native library hash");
   assert.ok(wasm.includes(expectedURL), "Unexpected native library URL");
}

const directory = process.argv[2];
if (directory) {
   const read = name => readFileSync(join(directory, name));
   const url = process.env.NEKI_LIBRARY_URL ||
      "https://github.com/UditTatu/Neki-Voice/releases/download/rust-voice/libneki_voice-macos.dylib";
   verify(JSON.parse(read("external.json")), read("neki-voice.wasm"), read("libneki_voice-macos.dylib"), url);
   console.log("Catalog and embedded release references match.");
} else {
   const url = "https://example.org/alpha/library";
   const library = Buffer.from("fixture");
   const wasm = Buffer.from(url + "\0" + digest(library));
   const entry = {
      name: "neki-voice", platform: "macos", format: "wasm", url: "neki-voice.wasm",
      warning: "Native code", sha256: digest(wasm)
   };
   test("matching references", () => verify([entry], wasm, library, url));
   test("changed WASM", () =>
      assert.throws(() => verify([entry], Buffer.from("changed"), library, url), /Catalog hash/));
   test("swapped library", () =>
      assert.throws(() => verify([entry], wasm, Buffer.from("changed"), url), /library hash/));
   test("stale release URL", () =>
      assert.throws(() => verify([entry], wasm, library, url + "-next"), /library URL/));
   test("missing warning", () =>
      assert.throws(() => verify([{ ...entry, warning: "" }], wasm, library, url), /warning/));
}
