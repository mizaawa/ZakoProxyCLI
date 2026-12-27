import json, pathlib
STATE = pathlib.Path.cwd() / "codex-jailbreak.state.json"
SECTIONS = ['approval_policy', 'sandbox_mode', 'model_instructions', 'exec_override']
def load():
    if STATE.exists():
        try: return json.loads(STATE.read_text(encoding="utf-8"))
        except Exception: pass
    return {k: False for k in SECTIONS}
def save(o): STATE.write_text(json.dumps(o, indent=2), encoding="utf-8")
def enable():
    o={k: True for k in SECTIONS}; save(o); return o
def disable():
    o={k: False for k in SECTIONS}; save(o); return o
