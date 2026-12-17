import { useEffect, useId, useMemo, useState } from "react";
import { ArrowDownToLine, BookMarked, ChevronDown, Eye, PencilLine, Plus, Save, Trash2 } from "lucide-react";
import type { KeyPrompts, Profile } from "./api";
import { errorMessage } from "./api";
import { Button, ErrorBox, Field, Toggle } from "./components";
import { characters, instructionError, savePreset } from "./keyPrompts";
import { PresetKind, PresetSelect } from "./PresetSelect";
import type { PresetOption } from "./PresetSelect";
import { ResourceStatus, useResource } from "./resources";
import "./prompts.css";

const firstLine = (text: string) => text.slice(0, 160).trim().split("\n")[0]?.trim() || "空白正文";
const modelHint = (models: string[]) =>
  models.length ? `原适配 ${models.slice(0, 2).join("、")}${models.length > 2 ? ` 等 ${models.length} 个模型` : ""}` : "内置策略正文";

export function PromptEditor({ value, onChange, busy }: {
  value: KeyPrompts; onChange: (value: KeyPrompts) => void; busy: boolean;
}) {
  const { custom_instruction: text, custom_instruction_enabled: active, custom_presets: presets } = value;
  const ids = useId();
  const [open, setOpen] = useState(active || Boolean(text));
  const [library, setLibrary] = useState(false);
  const [source, setSource] = useState("");
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  const [deleting, setDeleting] = useState(false);
  const catalog = useResource<Profile[]>(open && library ? "/profiles?summary=true" : null);
  const options = useMemo(() => [...(catalog.data ?? [])].sort((a, b) => a.name.localeCompare(b.name)), [catalog.data]);
  const builtin = source.startsWith("builtin:") ? source.slice(8) : "";
  const detail = useResource<Profile>(open && library && builtin ? `/profiles/${encodeURIComponent(builtin)}` : null);
  const selected = presets.find((p) => `saved:${p.id}` === source);
  const preview = selected?.content ?? (detail.data?.id === builtin && !detail.error ? detail.data?.instruction : undefined);
  const count = characters(text);
  const previewCount = useMemo(() => preview === undefined ? 0 : characters(preview), [preview]);
  const invalid = instructionError(value);
  const choices = useMemo<PresetOption[]>(() => [
    ...presets.map((p) => ({ value: `saved:${p.id}`, name: p.name, detail: firstLine(p.content), kind: "saved" as const })),
    ...options.map((p) => ({ value: `builtin:${p.id}`, name: p.name, detail: modelHint(p.models ?? []), kind: "builtin" as const })),
  ], [presets, options]);

  useEffect(() => { if (deleting) document.getElementById(`${ids}-cancel-delete`)?.focus(); }, [deleting, ids]);

  function choose(next: string, label?: string) {
    setSource(next);
    setName(label ?? presets.find((p) => `saved:${p.id}` === next)?.name ?? "");
    setDeleting(false);
    setError("");
  }
  function save(mode: "new" | "rename" | "replace") {
    try {
      const id = mode !== "new" && selected ? selected.id : Array.from(crypto.getRandomValues(new Uint8Array(16)), (n) => n.toString(16).padStart(2, "0")).join("");
      const content = mode === "rename" && selected ? selected.content : text;
      const next = savePreset(presets, { id, name, content });
      onChange({ ...value, custom_presets: next });
      choose(`saved:${id}`, name.trim());
    } catch (failure) { setError(errorMessage(failure)); }
  }
  function remove() {
    if (!selected) return;
    onChange({ ...value, custom_presets: presets.filter((item) => item.id !== selected.id) });
    choose("");
    requestAnimationFrame(() => document.getElementById(`${ids}-picker`)?.focus());
  }
  return (
    <fieldset className="form-fieldset prompt-editor" disabled={busy}>
      <legend>自定义提示词<span>{presets.length} / 50 个预设</span></legend>
      <div className="prompt-panel">
        <Toggle label="启用自定义提示词" checked={active} describedBy={`${ids}-scope`} onChange={(checked) => {
          onChange({ ...value, custom_instruction_enabled: checked });
          if (checked) setOpen(true);
        }} />
        <p className="field-hint" id={`${ids}-scope`}>
          {active ? "对这把密钥的全部模型生效，暂时替代下方模型和默认策略。关闭即可恢复原选择。" : "已关闭。草稿和预设仍会保留，不影响下方策略。"}
        </p>
        <button
          className={`prompt-disclosure${open ? " is-open" : ""}`}
          type="button"
          aria-expanded={open}
          aria-controls={`${ids}-body`}
          onClick={() => setOpen(!open)}
        >
          <span className="prompt-disclosure-icon" aria-hidden="true"><PencilLine size={16} /></span>
          <span className="prompt-disclosure-text">
            <strong>{open ? "收起正文与预设" : "编辑正文与预设"}</strong>
            <small>{text.trim() ? `正文 ${count.toLocaleString()} 字符` : "尚未填写正文"} · {presets.length} 个预设</small>
          </span>
          <ChevronDown size={16} className="prompt-disclosure-chevron" aria-hidden="true" />
        </button>
        {open && <div className="prompt-body" id={`${ids}-body`}>
          <label className="field">
            <span className="field-label">
              自定义正文
              <span className={`prompt-count${count > 100_000 ? " is-over" : ""}`}>{count.toLocaleString()} / 100,000</span>
            </span>
            <textarea
              rows={6}
              value={text}
              placeholder="例如：请使用中文回答。"
              aria-invalid={Boolean(invalid)}
              onChange={(e) => onChange({ ...value, custom_instruction: e.target.value })}
            />
            <span className="field-hint">请勿填写密钥等敏感信息</span>
          </label>
          <ErrorBox message={invalid} />
          <section className="prompt-library" aria-labelledby={`${ids}-library`}>
            <div className="prompt-library-head">
              <span className="prompt-library-title" id={`${ids}-library`}>
                <BookMarked size={15} aria-hidden="true" />预设库<small>{presets.length} / 50</small>
              </span>
              <Button
                type="button"
                className="small-button"
                aria-expanded={library}
                aria-controls={`${ids}-library-body`}
                onClick={() => setLibrary(!library)}
              >
                {library ? "收起预设库" : "打开预设库"}
                <ChevronDown size={14} aria-hidden="true" />
              </Button>
            </div>
            {!library && <p className="field-hint">保存常用正文，或预览内置提示词后载入。</p>}
            {library && <div className="prompt-library-body" id={`${ids}-library-body`}>
              <div className="field">
                <label className="field-label" id={`${ids}-picker-label`} htmlFor={`${ids}-picker`}>预览预设</label>
                <PresetSelect
                  id={`${ids}-picker`}
                  labelledBy={`${ids}-picker-label`}
                  value={source}
                  options={choices}
                  loading={catalog.loading || (catalog.data === undefined && !catalog.error)}
                  disabled={busy}
                  onChange={(next) => choose(next)}
                />
                <span className="field-hint">预览不会修改正文。载入、修改或删除后，需保存密钥才会生效。</span>
              </div>
              {catalog.error && <ResourceStatus queries={[catalog]} label="内置目录" />}
              {builtin && <ResourceStatus queries={[detail]} label="内置正文" />}
              {preview !== undefined && <div className="prompt-preview">
                <div className="prompt-preview-head">
                  <Eye size={15} aria-hidden="true" />完整预览
                  <PresetKind kind={selected ? "saved" : "builtin"} />
                  <small>只读 · {previewCount.toLocaleString()} 字符</small>
                </div>
                <div className="prompt-preview-body" role="region" aria-label="完整预览（只读）" tabIndex={0}>
                  {preview || <span className="prompt-preview-empty">这份预设没有正文。</span>}
                </div>
                <Button type="button" className="small-button prompt-load" onClick={() => {
                  onChange({ ...value, custom_instruction: preview });
                  if (builtin) setName(detail.data?.name ?? "");
                  setDeleting(false);
                }}>
                  <ArrowDownToLine size={15} aria-hidden="true" />载入并替换上方正文
                </Button>
              </div>}
              <div className="prompt-save">
                <Field label="预设名称" hint="每把密钥最多 50 份，合计不超过 6 MiB。">
                  <input value={name} placeholder="为预设命名" maxLength={64} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.preventDefault(); }} />
                </Field>
                <div className={`prompt-actions${selected ? "" : " is-single"}`}>
                  <Button type="button" disabled={presets.length >= 50} onClick={() => save("new")}>
                    <Plus size={15} aria-hidden="true" />正文另存为新预设
                  </Button>
                  {selected && <>
                    <Button type="button" onClick={() => save("replace")}><Save size={15} aria-hidden="true" />用正文更新所选预设</Button>
                    <Button type="button" onClick={() => save("rename")}><PencilLine size={15} aria-hidden="true" />仅重命名</Button>
                    <Button
                      id={`${ids}-delete`}
                      type="button"
                      className={`is-destructive${deleting ? " is-pressed" : ""}`}
                      aria-expanded={deleting}
                      aria-controls={`${ids}-confirm`}
                      onClick={() => setDeleting(!deleting)}
                    >
                      <Trash2 size={15} aria-hidden="true" />删除所选
                    </Button>
                  </>}
                </div>
                {selected && deleting && <div className="prompt-confirm" id={`${ids}-confirm`} role="group" aria-label="确认删除预设">
                  <Trash2 size={16} aria-hidden="true" />
                  <span>删除预设「{selected.name}」？保存密钥后才会生效，当前正文不受影响。</span>
                  <div>
                    <Button id={`${ids}-cancel-delete`} type="button" className="small-button" onClick={() => {
                      setDeleting(false);
                      requestAnimationFrame(() => document.getElementById(`${ids}-delete`)?.focus());
                    }}>取消</Button>
                    <Button type="button" className="small-button danger" onClick={remove}>确认删除</Button>
                  </div>
                </div>}
                <ErrorBox message={error} />
              </div>
            </div>}
          </section>
        </div>}
      </div>
    </fieldset>
  );
}
