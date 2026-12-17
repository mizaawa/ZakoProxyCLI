import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { BookMarked, Check, ChevronDown, LoaderCircle, Sparkles } from "lucide-react";

export type PresetOption = { value: string; name: string; detail: string; kind: "saved" | "builtin" };

const sections = [
  { kind: "saved", label: "我的预设", empty: "还没有保存的预设" },
  { kind: "builtin", label: "内置提示词 · 全部模型", empty: "暂无内置提示词" },
] as const;

const kindLabel = { saved: "我的预设", builtin: "内置" } as const;

export function PresetKind({ kind }: { kind: PresetOption["kind"] }) {
  return <span className={`prompt-kind is-${kind}`}>{kindLabel[kind]}</span>;
}

// Themed listbox in the same family as GroupSelect, with saved and built-in sections.
export function PresetSelect({ id, labelledBy, value, options, loading, disabled = false, onChange }: {
  id: string;
  labelledBy: string;
  value: string;
  options: PresetOption[];
  loading: boolean;
  disabled?: boolean;
  onChange: (value: string) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const search = useRef({ text: "", time: 0 });
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const ordered = sections.flatMap((section) => options.filter((option) => option.kind === section.kind));
  const selected = ordered.find((option) => option.value === value);
  const unavailable = disabled || !ordered.length;

  function positionMenu() {
    const button = trigger.current;
    const popup = menu.current;
    if (!button || !popup) return;
    const rect = button.getBoundingClientRect();
    const viewport = window.visualViewport;
    const viewTop = viewport?.offsetTop ?? 0;
    const viewLeft = viewport?.offsetLeft ?? 0;
    const viewHeight = viewport?.height ?? window.innerHeight;
    const viewWidth = viewport?.width ?? window.innerWidth;
    const below = viewTop + viewHeight - rect.bottom - 14;
    const above = rect.top - viewTop - 14;
    const notes = sections.filter((section) => !ordered.some((option) => option.kind === section.kind)).length;
    const desiredHeight = Math.min(340, ordered.length * 54 + sections.length * 40 + notes * 38 + 12);
    const upward = below < desiredHeight && above > below;
    const height = Math.min(desiredHeight, Math.max(80, upward ? above : below));
    const width = Math.min(Math.max(rect.width, 260), viewWidth - 24);
    popup.style.width = `${width}px`;
    popup.style.maxHeight = `${height}px`;
    popup.style.left = `${Math.max(viewLeft + 12, Math.min(rect.left, viewLeft + viewWidth - width - 12))}px`;
    popup.style.top = `${upward ? Math.max(viewTop + 12, rect.top - height - 6) : rect.bottom + 6}px`;
  }

  function close() {
    menu.current?.hidePopover();
    setOpen(false);
  }

  function show(index = Math.max(0, ordered.findIndex((option) => option.value === value))) {
    if (unavailable) return;
    setActive(index);
    positionMenu();
    menu.current?.showPopover();
    setOpen(true);
  }

  function choose(index: number) {
    const option = ordered[index];
    if (!option) return;
    onChange(option.value);
    close();
    trigger.current?.focus();
  }

  useEffect(() => {
    if (!open) return;
    const reposition = () => positionMenu();
    reposition();
    window.addEventListener("resize", reposition);
    window.addEventListener("scroll", reposition, true);
    window.visualViewport?.addEventListener("resize", reposition);
    window.visualViewport?.addEventListener("scroll", reposition);
    return () => {
      window.removeEventListener("resize", reposition);
      window.removeEventListener("scroll", reposition, true);
      window.visualViewport?.removeEventListener("resize", reposition);
      window.visualViewport?.removeEventListener("scroll", reposition);
    };
  }, [open, ordered.length, loading]);

  useEffect(() => {
    if (open) menu.current?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  useEffect(() => {
    if (unavailable && open) close();
  }, [unavailable, open]);

  useEffect(() => {
    if (active >= ordered.length) setActive(Math.max(0, ordered.length - 1));
  }, [active, ordered.length]);

  function onKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
    if (unavailable) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) show();
      else setActive((index) => (index + (event.key === "ArrowDown" ? 1 : -1) + ordered.length) % ordered.length);
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      const index = event.key === "Home" ? 0 : ordered.length - 1;
      if (!open) show(index);
      else setActive(index);
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (open) choose(active);
      else show();
    } else if (event.key === "Escape" && open) {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "Tab") {
      close();
    } else if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
      const now = Date.now();
      const text = (now - search.current.time < 700 ? search.current.text : "") + event.key.toLocaleLowerCase();
      search.current = { text, time: now };
      const index = ordered.findIndex((option) => option.name.toLocaleLowerCase().startsWith(text));
      if (index >= 0) {
        event.preventDefault();
        if (open) setActive(index);
        else show(index);
      }
    }
  }

  const Icon = selected?.kind === "builtin" ? Sparkles : BookMarked;
  return (
    <span className="group-select prompt-select">
      <button
        id={id}
        ref={trigger}
        type="button"
        className={`group-select-trigger prompt-select-trigger${open ? " is-open" : ""}${!selected ? " is-placeholder" : ""}`}
        role="combobox"
        aria-labelledby={labelledBy}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-activedescendant={open && ordered[active] ? `${id}-option-${active}` : undefined}
        disabled={unavailable}
        onKeyDown={onKeyDown}
        onClick={() => open ? close() : show()}
      >
        {loading && !ordered.length ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <Icon size={15} aria-hidden="true" />}
        <span className="prompt-select-value">
          {selected?.name ?? (loading && !ordered.length ? "正在读取预设…" : ordered.length ? "选择预设或内置提示词" : "暂无可预览的预设")}
        </span>
        {selected && <PresetKind kind={selected.kind} />}
        <ChevronDown size={15} className="group-select-chevron" aria-hidden="true" />
      </button>
      <div
        ref={menu}
        id={`${id}-list`}
        className="group-select-menu prompt-select-menu"
        popover="auto"
        role="listbox"
        aria-label="预设与内置提示词"
        onToggle={(event) => setOpen(event.currentTarget.matches(":popover-open"))}
      >
        {sections.map((section) => {
          const items = ordered.flatMap((option, index) => option.kind === section.kind ? [{ option, index }] : []);
          return (
            <div key={section.kind} className="prompt-select-group" role="group" aria-label={section.label}>
              <div className="group-select-heading" aria-hidden="true">
                {section.label}<span>{items.length} 个</span>
              </div>
              {items.map(({ option, index }) => (
                <div
                  id={`${id}-option-${index}`}
                  key={option.value}
                  role="option"
                  aria-selected={option.value === value}
                  data-index={index}
                  className={`group-select-option prompt-select-option${index === active ? " is-active" : ""}`}
                  onPointerMove={() => setActive(index)}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => choose(index)}
                >
                  {option.kind === "builtin" ? <Sparkles size={15} aria-hidden="true" /> : <BookMarked size={15} aria-hidden="true" />}
                  <span>
                    <strong title={option.name}>{option.name}</strong>
                    <small>{option.detail}</small>
                  </span>
                  {option.value === value && <Check size={15} strokeWidth={2.3} aria-hidden="true" />}
                </div>
              ))}
              {!items.length && (
                <div className="prompt-select-note" role="presentation">
                  {section.kind === "builtin" && loading
                    ? <><LoaderCircle size={14} className="spin" aria-hidden="true" />正在加载内置提示词…</>
                    : section.empty}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </span>
  );
}
