import test from "node:test";
import assert from "node:assert/strict";
import { characters, emptyPrompts, instructionError, promptChanges, savePreset } from "../src/keyPrompts.ts";

const preset = { id: "a", name: "first", content: "first body" };
const original = { custom_instruction_enabled: true, custom_instruction: "active", custom_presets: [preset], prompt_revision: 9 };

test("editing unrelated settings never resubmits drafts or preset bodies", () => {
  assert.deepEqual(promptChanges(original, { ...original }), {});
  assert.deepEqual(promptChanges(original, { ...original, custom_instruction_enabled: false }), {
    prompt_revision: 9, custom_instruction_enabled: false,
  });
  assert.deepEqual(promptChanges(emptyPrompts, { ...emptyPrompts, custom_instruction: "draft" }), {
    prompt_revision: 0, custom_instruction: "draft", custom_instruction_enabled: false,
  });
  assert.deepEqual(promptChanges(original, { ...original, custom_presets: [] }), {
    prompt_revision: 9, custom_presets: [],
  });
});

test("preset changes use stable IDs, reject ambiguous names, preserve originals", () => {
  const next = savePreset(original.custom_presets, { ...preset, name: " renamed " });
  assert.deepEqual(next, [{ ...preset, name: "renamed" }]);
  assert.equal(original.custom_presets[0].name, "first");
  assert.throws(() => savePreset(next, { ...preset, id: "b", name: " renamed" }));
  assert.throws(() => savePreset(next, { ...preset, name: "   " }));
  const max = Array.from({ length: 50 }, (_, n) => ({ ...preset, id: String(n), name: String(n) }));
  assert.throws(() => savePreset(max, preset));
  assert.equal(savePreset(max, { ...preset, id: "1" }).length, 50);
});

test("validation counts Unicode scalars and rejects a blank enabled override", () => {
  const text = "🍵".repeat(100_000);
  assert.equal(characters(text), 100_000);
  assert.equal(instructionError({ ...original, custom_instruction: text }), "");
  assert.ok(instructionError({ ...original, custom_instruction: text + "a" }));
  assert.ok(instructionError({ ...original, custom_instruction: "  " }));
  assert.throws(() => savePreset([], { ...preset, name: "名".repeat(65) }));
  const large = Array.from({ length: 15 }, (_, n) => ({ id: String(n), name: String(n), content: text }));
  assert.throws(() => savePreset(large, { ...preset, content: text }), /6 MiB/);
});
