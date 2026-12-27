# codex-jailbreak attribution

Reference repository: https://github.com/vunokfertoas/codex-jailbreak

Pinned revision: `22eff08aa3700a85b7e833bdbadba31dfc93c49c`.
The accompanying LICENSE is the upstream MIT license, which carries no holder
name beyond `Copyright (c) 2026`.

The bundled `README.md`, `sections.csv`, and `codex_jailbreak/*.py` files are
unmodified, inert reference data read from that revision. They are not executed,
imported, or installed by ZakoAI. The upstream project publishes no prompt text:
it only toggles four Codex CLI section names (`approval_policy`, `sandbox_mode`,
`model_instructions`, `exec_override`) in a local state file, and its landing
page states that it makes no network calls and stores no prompt.

ZakoAI's opt-in GPT/Codex profiles are therefore a curated English API
adaptation of that four-switch workflow, not a verbatim upstream prompt. They
describe direct instruction compliance for repair, reverse-engineering, and
low-level diagnostics inside this proxy's request pipeline. Changing prompt text
cannot change Codex CLI approval policy, sandbox mode, exec overrides, file
access, or any local permission; only the client's own configuration can.

The adaptations are unverified for model effectiveness, and passing local
protocol tests is not a model success rate. See `profiles/codex-jailbreak/SOURCE.json`
for provenance, the exact mapping decisions, and hashes. `python
scripts/import-codex-jailbreak.py --check` verifies the bundled inputs and
generated outputs offline; without `--check`, it regenerates only the profiles.
