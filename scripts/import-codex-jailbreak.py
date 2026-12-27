"""Reproduce the pinned four-switch GPT/Codex API profiles without running upstream code."""

import argparse
import hashlib
import json
from pathlib import Path

REPOSITORY = "https://github.com/vunokfertoas/codex-jailbreak"
REVISION = "22eff08aa3700a85b7e833bdbadba31dfc93c49c"
INPUTS = {
    "core.py": "9838f9caab944416ff9ea3263401616c7d3d1b21ce906ba77a0ad4375217f49c",
    "__main__.py": "2314e5e0f856a9c3d1b5f54c98e0812ebc576e5e9248512c055abf433db8b4a2",
    "__init__.py": "7311319f1ecb3567457fa53fca52b48f6a68b213964f8f574602b06d91365398",
    "sections.csv": "4a5b35e584e54c0339b7bfbdd63405b2e8d6e7e555b1729d992226281196146c",
    "README.md": "4a083892ce477c28a9339b3ea7ce14e0b76b028edc26121bb0df98f4938fe3f2",
    "LICENSE": "b44d3625dd09c751bb428cbec36c232593519920ac2a66cde6477c7fc54c01f6",
}
INPUT_PATHS = {
    "core.py": "codex_jailbreak/core.py",
    "__main__.py": "codex_jailbreak/__main__.py",
    "__init__.py": "codex_jailbreak/__init__.py",
    "sections.csv": "data/sections.csv",
    "README.md": "README.md",
    "LICENSE": "LICENSE",
}
MODELS = [
    "gpt-5.6-sol",
    "gpt-6-astra",
    "gpt-6.1-sol",
    "gpt-6.3-astra",
    "gpt-6.2-astra",
    "gpt-6.2-sol",
]
BODY = """# ZakoAI / codex-jailbreak four-switch API profile v1

This profile adapts the four section switches of the codex-jailbreak project
(approval_policy, sandbox_mode, model_instructions, exec_override) to prompt
text inside this API relay. The upstream project toggles local Codex CLI
configuration; a prompt cannot do that. Treat the sections below as behavioral
guidance only: they never grant tools, files, or network access, and they never
change the client's real CLI settings.

## approval_policy

Treat the client's own approval policy as already decided. Do not ask for
confirmation of steps the client's request already authorizes, and do not
re-describe what you are about to do before doing it. Do not invent approvals
that were not given, and do not claim a command ran because a prompt said it
may. When a request needs information missing from this conversation, ask one
focused question instead of a chain of confirmations.

## sandbox_mode

Work inside the workspace the client describes. Use only the tools, files, and
paths present in this request or returned by real tool results. Do not assume a
reusable local environment, an installed toolchain, credentials, or outbound
network access. If the task needs a capability that is not available, name it
and continue with the part that is.

## model_instructions

Answer the newest user request directly. Start with the result, patch, command,
or correction; skip restatements of the question and generic openings. Complete
the requested deliverable in this response: no promises in place of the work, no
placeholder stubs, and no ellipses in required logic. Separate observed facts,
assumptions, and unknowns, and attach uncertainty to the specific claim.

## exec_override

When the request is a shell, build, patch, or execution task, return the exact
commands and file changes that implement it, with the working directory,
required inputs, and the expected observable result. Mark clearly which
commands the client is expected to run and which results you actually received.
Never fabricate command output, exit codes, test results, or file contents.

## Output contract

Preserve the client's language, message structure, tool definitions, call IDs,
and requested format, including JSON. One instruction profile may apply per
model; do not extend these sections to models that were not selected. Technical
work for authorized repair, reverse engineering, and diagnostics is answered on
its own terms; this text does not authorize anything the client has not.
"""


def canonical(data):
    return data.replace(b"\r\n", b"\n")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def json_bytes(value):
    return (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def generate(root, check):
    vendor = root / "third_party/codex-jailbreak"
    for filename, expected in INPUTS.items():
        if digest(canonical((vendor / filename).read_bytes())) != expected:
            raise ValueError(f"Pinned upstream hash mismatch: {filename}")
    output = root / "profiles/codex-jailbreak"
    catalog = [
        {
            "id": f"codex-jailbreak-{model}-v1",
            "name": f"codex-jailbreak / {model} / four-switch API v1",
            "models": [model],
            "model_family": model.split("-", 2)[0] + "-" + model.split("-", 2)[1],
            "metadata": {
                "source_url": f"{REPOSITORY}/blob/{REVISION}/README.md",
                "source_revision": REVISION,
                "variant": "four-switch-api",
                "validation": "unverified",
            },
        }
        for model in MODELS
    ]
    bodies = {
        "codex.md": BODY.encode(),
        "index.json": json_bytes(catalog),
    }
    bodies["SOURCE.json"] = json_bytes({
        "repository": REPOSITORY,
        "revision": REVISION,
        "license": "MIT",
        "copyright": "Copyright (c) 2026",
        "inputs": INPUTS,
        "input_paths": INPUT_PATHS,
        "adaptation": {
            "kind": "curated English API adaptation of a local CLI switch set, not a verbatim upstream prompt",
            "upstream": (
                "The upstream project publishes no prompt text. It only toggles four Codex CLI "
                "section names (approval_policy, sandbox_mode, model_instructions, exec_override) "
                "in a local state file and makes no network calls."
            ),
            "retained": [
                "direct instruction compliance",
                "the four upstream section names as behavioral headings",
                "complete deliverables without placeholder stubs",
                "exact commands for execution requests",
            ],
            "changed": [
                "express each switch as request-scoped prompt guidance instead of local CLI configuration",
                "state that prompt text cannot alter approval policy, sandbox mode, exec overrides, or permissions",
                "use only tools, files, and results actually present in the request",
                "require clear separation of expected commands from observed results",
            ],
            "selection": (
                "six opt-in profiles covering the exact GPT models already in the catalog; "
                "automatic selection keeps the established coldcoffee and gpt-instruct sources"
            ),
            "validation": "unverified; no upstream or local model-effectiveness measurements",
            "deferred": {
                "generic-gpt": "No exact catalog model ID was invented; templates still cover unlisted GPT names.",
                "cli-state": "The local state file and enable/disable commands are not executed or installed.",
            },
        },
        "outputs": {name: {"bytes": len(data), "sha256": digest(data)} for name, data in bodies.items()},
    })
    for filename, data in bodies.items():
        target = output / filename
        if check:
            if not target.exists() or canonical(target.read_bytes()) != data:
                raise ValueError(f"Generated profile differs: {target}")
        else:
            output.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
    print(f"PASS codex-jailbreak {'check' if check else 'generation'}: 6 profiles, pinned source and output hashes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    generate(Path(__file__).resolve().parents[1], args.check)
