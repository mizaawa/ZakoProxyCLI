import type { KeyPrompts, PromptPreset } from "./api";

export const emptyPrompts: KeyPrompts = {
  custom_instruction: "", custom_instruction_enabled: false, custom_presets: [], prompt_revision: 0,
};

// Rust counts Unicode scalar values, not JavaScript UTF-16 code units.
export const characters = (text: string) => Array.from(text).length;

export function instructionError(value: KeyPrompts) {
  if (value.custom_instruction_enabled && !value.custom_instruction.trim()) return "启用自定义提示词前请先填写正文";
  return characters(value.custom_instruction) > 100_000 ? "自定义提示词不能超过 100,000 字符" : "";
}

export function promptChanges(initial: KeyPrompts, value: KeyPrompts): Partial<KeyPrompts> {
  const text = value.custom_instruction !== initial.custom_instruction;
  const toggle = value.custom_instruction_enabled !== initial.custom_instruction_enabled;
  const presets = value.custom_presets !== initial.custom_presets;
  if (!text && !toggle && !presets) return {};
  return {
    prompt_revision: initial.prompt_revision,
    ...(text && { custom_instruction: value.custom_instruction }),
    ...((text || toggle) && { custom_instruction_enabled: value.custom_instruction_enabled }),
    ...(presets && { custom_presets: value.custom_presets }),
  };
}

export function savePreset(current: PromptPreset[], item: PromptPreset): PromptPreset[] {
  const name = item.name.trim();
  if (!name || characters(name) > 64) throw new Error("预设名称需为 1–64 个字符");
  if (characters(item.content) > 100_000) throw new Error("预设正文不能超过 100,000 字符");
  if (current.some((p) => p.id !== item.id && p.name.trim() === name)) throw new Error("名称已使用，请换一个名称或选择原预设更新");
  const next = [...current];
  const index = next.findIndex((p) => p.id === item.id);
  next[index < 0 ? next.length : index] = { ...item, name };
  if (next.length > 50) throw new Error("每把密钥最多保存 50 个预设");
  if (new TextEncoder().encode(JSON.stringify(next)).length > 6 * 1024 * 1024) throw new Error("预设总大小不能超过 6 MiB");
  return next;
}
