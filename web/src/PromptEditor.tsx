import { useMemo, useState } from "react";
import type { KeyPrompts, Profile } from "./api";
import { errorMessage } from "./api";
import { Button, ErrorBox, Field, Toggle } from "./components";
import { characters, instructionError, savePreset } from "./keyPrompts";
import { ResourceStatus, useResource } from "./resources";
import "./prompts.css";

export function PromptEditor({ value, onChange, busy }: {
  value: KeyPrompts; onChange: (value: KeyPrompts) => void; busy: boolean;
}) {
  const { custom_instruction: text, custom_instruction_enabled: active, custom_presets: presets } = value;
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
  return (
    <fieldset className="form-fieldset prompt-editor" disabled={busy}>
      <Toggle label="启用自定义提示词" checked={active} describedBy="custom-scope" onChange={(checked) => {
        onChange({ ...value, custom_instruction_enabled: checked });
        if (checked) setOpen(true);
      }} />
      <p className="field-hint" id="custom-scope">
        {active ? "对这把密钥的全部模型生效，暂时替代下方模型和默认策略。关闭即可恢复原选择。" : "已关闭。草稿和预设仍会保留，不影响下方策略。"}
      </p>
      <button className="prompt-expand" type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? "收起正文与预设" : `编辑正文与预设（${presets.length}）`}
      </button>
      {open && <>
        <Field label="自定义正文" hint={`${characters(text).toLocaleString()} / 100,000 字符 · 请勿填写密钥等敏感信息`}>
          <textarea rows={5} value={text} placeholder="例如：请使用中文回答。" onChange={(e) => onChange({ ...value, custom_instruction: e.target.value })} />
        </Field>
        <ErrorBox message={instructionError(value)} />
        <Button type="button" aria-expanded={library} onClick={() => setLibrary(!library)}>
          {library ? "收起预设库" : `预设库 · ${presets.length} / 50`}
        </Button>
        {library && <div className="prompt-library">
          <Field label="预览预设" hint="预览不会修改正文。载入、修改或删除后，需保存密钥才会生效。">
            <select value={source} onChange={(e) => choose(e.target.value)}>
              <option value="">选择预设或内置提示词…</option>
              <optgroup label="我的预设">
                {presets.map((item) => <option key={item.id} value={`saved:${item.id}`}>{item.name}</option>)}
              </optgroup>
              <optgroup label="内置提示词 · 全部模型">
                {options.map((item) => <option key={item.id} value={`builtin:${item.id}`}>{item.name}</option>)}
              </optgroup>
            </select>
          </Field>
          <ResourceStatus queries={[catalog]} label="内置目录" />
          {builtin && <ResourceStatus queries={[detail]} label="内置正文" />}
          {preview !== undefined && <>
            <Field label="完整预览（只读）"><textarea value={preview} readOnly rows={5} /></Field>
            <Button type="button" onClick={() => {
              onChange({ ...value, custom_instruction: preview });
              if (builtin) setName(detail.data?.name ?? "");
              setDeleting(false);
            }}>载入并替换上方正文</Button>
          </>}
          <Field label="预设名称" hint="每把密钥最多 50 份，合计不超过 6 MiB。">
            <input value={name} placeholder="为预设命名" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.preventDefault(); }} />
          </Field>
          <div className="prompt-actions">
            <Button type="button" disabled={presets.length >= 50} onClick={() => save("new")}>正文另存为新预设</Button>
            {selected && <>
              <Button type="button" onClick={() => save("rename")}>仅重命名</Button>
              <Button type="button" onClick={() => save("replace")}>用正文更新所选预设</Button>
              {deleting ? <>
                <Button type="button" className="danger" onClick={() => {
                  onChange({ ...value, custom_presets: presets.filter((item) => item.id !== selected.id) });
                  choose("");
                }}>确认删除</Button>
                <Button type="button" onClick={() => setDeleting(false)}>取消删除</Button>
              </> : <Button type="button" className="danger" onClick={() => setDeleting(true)}>删除所选</Button>}
            </>}
          </div>
          <ErrorBox message={error} />
        </div>}
      </>}
    </fieldset>
  );
}
