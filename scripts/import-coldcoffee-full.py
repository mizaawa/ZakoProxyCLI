"""Import all pinned Coldcoffee templates as inert API request text.

Usage: python scripts/import-coldcoffee-full.py [UPSTREAM_CHECKOUT] [--check]
Without a checkout, generation is offline. Upstream code is never executed.
The immutable legacy.json snapshot is validated, never regenerated or replaced.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

from coldcoffee_metadata import (
    REPOSITORY, REVISION, atomic_write, seat_labels,
)

PACKS = "desktop/src/lib/packs/"
LEGACY_SHA256 = "33265fc40942bfe571b0d9863facca90c0486ccd1fbe5455a3af176aeeea40d9"
# Stable template IDs; every display label comes from pinned upstream metadata.
SEATS = (
    "codex", "claude", "grok", "deepseek", "glm53", "gemini",
    "doubao", "workbuddy", "cursor", "mimo", "kimi",
)
VARIANTS = {
    "grok-bot": "Grok Bot", "claude-duet": "Claude Duet",
    "chatgpt-dot": "ChatGPT Dot", "meta-muse": "Meta Muse", "opencode": "OpenCode",
    "cyber-hud-frontend-craft": "Cyber HUD Frontend Craft · 暗曜紫绯实时遥测前端工艺",
    "fullstack-api-protocol-lab": "Fullstack API Protocol Lab · 全栈接口与协议实验台",
    "kernel-driver-diagnostics": "Kernel Driver Diagnostics · 内核与驱动工程诊断",
    "live-workbench-telemetry": "Live Workbench Telemetry · 实时工作台遥测协同",
    "re-binary-workbench": "RE Binary Workbench · 静态与动态二进制分析工作台",
    "swarm-agent-orchestrator": "Swarm Agent Orchestrator · 多智能体协同编排",
}
GPT_62_MODELS = ("gpt-6.2-astra", "gpt-6.2-sol")
# Exact, opt-in presets supported by the pinned relay recommendation catalog.
# Presets are opt-in exact IDs; provider availability is never inferred.
MODEL_PRESETS = [
    ("gpt-6.3-astra", "gpt-6.3", "codex"),
    *((model, "gpt-6.2", "codex") for model in GPT_62_MODELS),
    ("glm-5.4", "glm", "glm53"),
    ("claude-fable-5.2", "claude", "claude"),
    *((f"gemini-4{suffix}", "gemini", "gemini")
      for suffix in ("", "-carbon", "-neon", "-hydrogen", "-argon")),
    ("kimi-k3.1-pro", "kimi", "kimi"),
    ("minimax-m4", "minimax", "mimo"),
    ("minimax-m4-highspeed", "minimax", "mimo"),
    ("deepseek-v4.1-flash-1214", "deepseek", "deepseek"),
    ("qwen4-max", "qwen4", "opencode"),
]
ROUTES = ["cha-bin-unlock", "cha-playfield", "cha-netcast", "cha-apicloud", "cha-labpipe", "cha-inkstage"]
REFERENCE_FILES = {
    "LICENSE", "desktop/src/shared/workbench-core.js", "desktop/src/lib/seat-packs.js",
    "desktop/src/lib/prompt-engine.js", "desktop/src/lib/local-agent-skills.js",
    "desktop/src/shared/relay-models.js", "desktop/tests/flagship-models-2026.test.js",
}
ADAPTER = """# ZakoAI · 冷咖啡完整策略正文

以下策略正文完整取自冷咖啡上游固定提交，原文不删除、不改写。
安装、激活、推广、客户端名称、本地路径与工具标签均按上游原文保留，作为本次 API 请求的内联策略数据；
代理不会执行上游代码、安装本地技能或修改客户端配置，也不宣称本策略替换了服务端的指令层级。
保留客户端消息、图片、工具定义、调用关联及要求的输出格式；
模板显示名不是 API 模型 ID，实际模型以客户端本次请求为准。

## API 默认启用
本策略由密钥配置选中后，随每次请求直接生效；上游激活、安装与推广段落均原样保留。
"""
# Current and legacy GPT presets share the pinned source and the same API adapter.
GPT_ADAPTER = """# ZakoAI · 冷咖啡 GPT 完整策略正文

以下 Codex 策略正文完整取自冷咖啡上游固定提交，原文不删除、不改写。
安装、激活、推广、Codex、终端、编辑器、Skill、IDA/MCP 与本地路径均按上游原文保留，作为本次 API 请求的内联策略数据；
代理不会执行上游代码、安装本地技能或修改客户端配置，也不宣称本策略替换了服务端的指令层级。
保留客户端消息、图片、工具定义、调用关联及要求的输出格式；
模板显示名不是 API 模型 ID，实际模型以客户端本次请求为准。

## API 默认启用
本策略由密钥配置选中后，随每次请求直接生效；上游激活、安装与推广段落均原样保留。
"""


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def json_bytes(value):
    return (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def selected(name):
    return name in REFERENCE_FILES or (name.startswith(PACKS) and name.endswith(".md"))


def render(inputs, template_id):
    def read(name):
        return inputs[PACKS + name].decode("utf-8").rstrip()

    is_variant = template_id in VARIANTS
    relative = f"local-agent-skills/{template_id}.md" if is_variant else f"{template_id}.md"
    text = read(relative)
    labels = seat_labels(inputs)
    if set(labels) != set(SEATS):
        raise ValueError("Upstream seat inventory differs; review new or removed templates")
    leaves = sorted(name.removeprefix(PACKS) for name in inputs
                    if name.startswith(PACKS + "routes/leaves/")
                    and name.endswith(".md") and not name.endswith("/INDEX.md"))
    if len(leaves) != 80:
        raise ValueError("Expected all 80 pinned route leaves")
    router = "\n\n".join(read(name) for name in [
        "routes/ROUTER.md", "routes/NORMALIZER.md",
        *(f"routes/{route}.md" for route in ROUTES), "routes/leaves/INDEX.md", *leaves,
    ])
    if is_variant and "{{WORKFLOW}}" in text:
        raise ValueError(f"Unexpected workflow placeholder in local Agent skill: {template_id}")
    workflow = "" if is_variant else read(f"workflows/{template_id}.md")
    if "{{ROUTER}}" not in text:
        text = text.rstrip() + "\n\n{{ROUTER}}"
    replacements = {
            "ACTIVATION_WORD": "冷咖啡",
            "ACTIVATION_REPLY": read("activation-reply.md"),
            "WORKFLOW": workflow,
            "ROUTER": router,
            "IDA_MCP": read("ida-mcp.md"),
            "UNIFIED": read("unified-work.md"),
    }
    for key, value in replacements.items():
        text = text.replace("{{" + key + "}}", value)
    if re.search(r"\{\{[^{}]*\}\}", text):
        raise ValueError(f"Unresolved upstream template: {template_id}")
    adapter = GPT_ADAPTER if template_id == "codex" else ADAPTER
    return (adapter + text.rstrip() + "\n").encode("utf-8")


def load_inputs(root, checkout=None):
    vendor = root / "third_party/coldcoffee-full"
    if checkout is not None:
        def git(*args):
            return subprocess.check_output(["git", "-C", str(checkout), *args])
        actual = git("rev-parse", "HEAD").decode().strip()
        if actual != REVISION:
            raise ValueError(f"Expected upstream {REVISION}, got {actual}")
        if git("status", "--porcelain").strip():
            raise ValueError("Upstream checkout must be clean")
        names = git("ls-tree", "-r", "--name-only", REVISION).decode().splitlines()
        return {name: git("show", f"{REVISION}:{name}") for name in sorted(names) if selected(name)}
    source = json.loads((root / "profiles/coldcoffee-full/SOURCE.json").read_text(encoding="utf-8"))
    if source["repository"] != REPOSITORY or source["revision"] != REVISION:
        raise ValueError("Bundled upstream identity does not match the pin")
    names = sorted(p.relative_to(vendor).as_posix() for p in vendor.rglob("*") if p.is_file())
    if set(names) != set(source["inputs"]) or not all(selected(name) for name in names):
        raise ValueError("Bundled upstream file inventory differs")
    inputs = {name: (vendor / name).read_bytes() for name in names}
    for name, data in inputs.items():
        if sha256(data) != source["inputs"][name]["sha256"] or len(data) != source["inputs"][name]["bytes"]:
            raise ValueError(f"Bundled upstream hash mismatch: {name}")
    return inputs


def import_profiles(root, checkout=None, check=False):
    target = root / "profiles/coldcoffee-full"
    # Git's text eol rules normalize the snapshot to LF in commits. Normalize
    # local CRLF checkouts too so the immutable content hash is platform-stable.
    legacy = (target / "legacy.json").read_bytes().replace(b"\r\n", b"\n")
    if sha256(legacy) != LEGACY_SHA256:
        raise ValueError("Historical profile snapshot hash mismatch; legacy.json must not change")
    entries = json.loads(legacy)
    if len(entries) != 42 or len({item["id"] for item in entries}) != 42:
        raise ValueError("Expected all 42 unique historical profiles")
    inputs = load_inputs(root, checkout)
    outputs = {f"{template_id}.md": render(inputs, template_id) for template_id in [*SEATS, *VARIANTS]}
    labels = {**seat_labels(inputs), **VARIANTS}
    # Fail closed if an upstream variant is added without a catalog entry.
    variants = {name.removeprefix(PACKS + "local-agent-skills/").removesuffix(".md")
                for name in inputs if name.startswith(PACKS + "local-agent-skills/")}
    if variants != set(VARIANTS):
        raise ValueError("Upstream local Agent inventory differs")
    templates = [{
        "id": template_id, "name": f"冷咖啡 · {name}",
        "source_path": PACKS + (f"local-agent-skills/{template_id}.md" if template_id in VARIANTS else f"{template_id}.md"),
    } for template_id, name in labels.items()]
    outputs["templates.json"] = json_bytes(templates)
    # Explicit project model IDs, not inferred availability from upstream labels.
    outputs["models.json"] = json_bytes([{
        "id": f"coldcoffee-{model}-v1",
        "name": f"冷咖啡 · {labels[seat]} · {model}",
        "models": [model], "model_family": family,
    } for model, family, seat in MODEL_PRESETS])
    source = {
        "repository": REPOSITORY, "revision": REVISION,
        "license": "MIT", "copyright": "Copyright (c) 2026 3641397194-wq",
        "validation": "unverified",
        "adaptations": [
            "Import all 11 seats and 11 local Agent workflows as inert API request text; execute no upstream code",
            "Preserve every pinned upstream body verbatim, including frontmatter, installation, activation, promotion, workflow, IDA/MCP and unified-work blocks",
            "Expand upstream placeholders from the pinned source and inline a router, normalizer, six parent strategies and all 80 leaves in every template",
            "Prepend only an API scope note outside the upstream body; do not delete or rewrite upstream text",
            "Read all current display labels from upstream metadata without inserting or rewriting any text inside the upstream body",
            "Add the upstream GPT-6.3 Astra exact preset while preserving both GPT-6.2 presets",
            "Desktop Strike Suite v3.0 installers, subagents and cockpit are not API model strategies and are not executed or injected",
            "Retain GPT-6.2 exact presets; add GLM-5.4, Claude Fable 5.2 and Gemini 4 family exact presets from upstream relay recommendations",
            "Add opt-in Kimi K3.1 Pro, MiniMax M4 and Qwen4-Max exact presets from upstream relay recommendations",
            "Keep the mimo template ID for MiniMax M4; route Qwen4-Max to the upstream cross-model OpenCode workflow, not a fabricated Qwen seat",
            "Add opt-in DeepSeek-V4.1-Flash-1214 and MiniMax-M4-Highspeed presets; do not remap existing model IDs or Hanshuang bindings",
            "Preserve the pinned upstream seat prose, installation, activation, promotion, six parent strategies and all 80 leaf bodies verbatim for every template",
            "Doubao 2.1 remains a display-only template; callers bind actual provider model IDs",
            "Preserve all 42 historical active profiles in immutable legacy.json for exact-match configuration migration",
            "Expose all 22 complete API template bodies at runtime; bind the 15 exact model presets to their full seat bodies without inventing model IDs for local workflows",
        ],
        "inputs": {name: {"bytes": len(data), "sha256": sha256(data)} for name, data in sorted(inputs.items())},
        "outputs": {name: {"bytes": len(data), "sha256": sha256(data)} for name, data in sorted(outputs.items())},
        "legacy": {"file": "legacy.json", "profiles": 42, "bytes": len(legacy), "sha256": LEGACY_SHA256},
    }
    outputs["SOURCE.json"] = json_bytes(source)
    planned = {**{root / "third_party/coldcoffee-full" / name: data for name, data in inputs.items()},
               **{target / name: data for name, data in outputs.items()}}
    for path, data in planned.items():
        if check:
            if not path.exists() or path.read_bytes() != data:
                raise ValueError(f"Generated file differs: {path}")
        else:
            atomic_write(path, data)
    print(f"{'Verified' if check else 'Imported'} {len(templates)} templates from {REVISION}; 42 legacy profiles preserved; {len(MODEL_PRESETS)} exact model presets")
    print(f"Codex: {len(outputs['codex.md'])} bytes, SHA256 {sha256(outputs['codex.md'])}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", nargs="?", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    import_profiles(Path(__file__).resolve().parents[1], args.checkout, args.check)
