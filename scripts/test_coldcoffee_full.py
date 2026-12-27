"""Regression coverage for offline imports, source integrity and API adaptation."""

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import re
import shutil
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("coldcoffee_full", ROOT / "scripts/import-coldcoffee-full.py")
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class ColdcoffeeFullTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        for name in ["third_party/coldcoffee-full", "profiles/coldcoffee-full"]:
            shutil.copytree(ROOT / name, self.root / name)
        self.target = self.root / "profiles/coldcoffee-full"
        self.vendor = self.root / "third_party/coldcoffee-full"

    def run_import(self, check=True):
        with contextlib.redirect_stdout(io.StringIO()):
            MODULE.import_profiles(self.root, check=check)

    def test_offline_check_preserves_files_and_modification_times(self):
        paths = [p for p in self.root.rglob("*") if p.is_file()]
        before = {p: (p.read_bytes(), p.stat().st_mtime_ns) for p in paths}
        self.run_import()
        self.assertEqual(before, {p: (p.read_bytes(), p.stat().st_mtime_ns) for p in paths})

    def test_regeneration_repairs_output_without_replacing_legacy(self):
        legacy = self.target / "legacy.json"
        before = (legacy.read_bytes(), legacy.stat().st_mtime_ns)
        generated = self.target / "kimi.md"
        expected = generated.read_bytes()
        generated.write_bytes(b"broken")
        with self.assertRaisesRegex(ValueError, "Generated file differs"):
            self.run_import()
        self.run_import(check=False)
        self.assertEqual(generated.read_bytes(), expected)
        self.assertEqual((legacy.read_bytes(), legacy.stat().st_mtime_ns), before)
        self.run_import()

    def test_modified_source_is_rejected_before_any_output_write(self):
        source = self.vendor / "desktop/src/lib/packs/kimi.md"
        source.write_bytes(source.read_bytes() + b"\nchanged\n")
        before = {p: p.read_bytes() for p in self.target.iterdir() if p.is_file()}
        with self.assertRaisesRegex(ValueError, "Bundled upstream hash mismatch"):
            self.run_import(check=False)
        self.assertEqual(before, {p: p.read_bytes() for p in self.target.iterdir() if p.is_file()})

    def test_missing_and_unlisted_source_files_are_rejected(self):
        extra = self.vendor / "unexpected.md"
        extra.write_text("unexpected", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "file inventory differs"):
            self.run_import()
        extra.unlink()
        (self.vendor / "desktop/src/lib/packs/local-agent-skills/meta-muse.md").unlink()
        with self.assertRaisesRegex(ValueError, "file inventory differs"):
            self.run_import()

    def test_historical_snapshot_cannot_be_silently_regenerated(self):
        legacy = self.target / "legacy.json"
        changed = legacy.read_bytes() + b"\n"
        legacy.write_bytes(changed)
        with self.assertRaisesRegex(ValueError, "Historical profile snapshot hash mismatch"):
            self.run_import(check=False)
        self.assertEqual(legacy.read_bytes(), changed)

    def test_historical_snapshot_hash_is_stable_across_line_endings(self):
        legacy = self.target / "legacy.json"
        content = legacy.read_bytes().replace(b"\r\n", b"\n")
        legacy.write_bytes(content.replace(b"\n", b"\r\n"))
        self.run_import()

    def test_upstream_revision_and_unknown_placeholders_fail_closed(self):
        inputs = MODULE.load_inputs(self.root)
        for template_id, path in [
            ("codex", "codex.md"), ("meta-muse", "local-agent-skills/meta-muse.md"),
        ]:
            changed = dict(inputs)
            changed[MODULE.PACKS + path] += b"\n{{unknown_placeholder}}\n"
            with self.assertRaisesRegex(ValueError, "Unresolved upstream template"):
                MODULE.render(changed, template_id)
        source = self.target / "SOURCE.json"
        data = json.loads(source.read_text(encoding="utf-8"))
        data["revision"] = "0" * 40
        source.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "identity does not match"):
            self.run_import()

    def test_catalog_contains_templates_without_invented_model_ids(self):
        templates = json.loads((self.target / "templates.json").read_text(encoding="utf-8"))
        self.assertEqual({item["id"] for item in templates}, set(MODULE.SEATS) | set(MODULE.VARIANTS))
        self.assertEqual(len(templates), 22)
        for template in templates:
            self.assertEqual(set(template), {"id", "name", "source_path"})
            self.assertTrue((self.vendor / template["source_path"]).is_file())
            text = (self.target / f"{template['id']}.md").read_text(encoding="utf-8")
            self.assertIn("## API 默认启用", text)
            self.assertNotIn("{{", text)
        self.assertEqual((self.target / "codex.md").read_bytes(), MODULE.render(MODULE.load_inputs(self.root), "codex"))

    def test_gpt_62_presets_share_the_upstream_codex_chain(self):
        inputs = MODULE.load_inputs(self.root)
        self.assertEqual(MODULE.codex_label(inputs), "GPT-6.3 Astra / GPT-6.2 Sol")
        templates = json.loads((self.target / "templates.json").read_text(encoding="utf-8"))
        codex = next(item for item in templates if item["id"] == "codex")
        self.assertEqual(codex["name"], "冷咖啡 · GPT-6.3 Astra / GPT-6.2 Sol")
        models = json.loads((self.target / "models.json").read_text(encoding="utf-8"))
        gpt_models = [item for item in models if item["model_family"] == "gpt-6.2"]
        self.assertEqual([item["models"] for item in gpt_models], [["gpt-6.2-astra"], ["gpt-6.2-sol"]])
        for item in gpt_models:
            self.assertEqual(item["id"], f"coldcoffee-{item['models'][0]}-v1")
            self.assertEqual(item["model_family"], "gpt-6.2")
            self.assertNotIn("instruction", item)
        source = json.loads((self.target / "SOURCE.json").read_text(encoding="utf-8"))
        data = (self.target / "models.json").read_bytes()
        self.assertEqual(source["outputs"]["models.json"], {"bytes": len(data), "sha256": MODULE.sha256(data)})

    def test_codex_label_follows_metadata_and_rejects_missing_or_ambiguous_seats(self):
        inputs = MODULE.load_inputs(self.root)
        name = "desktop/src/shared/workbench-core.js"
        original = inputs[name]
        inputs[name] = original.replace(b"GPT-6.3 Astra / GPT-6.2 Sol", b"Updated Codex label")
        self.assertEqual(MODULE.codex_label(inputs), "Updated Codex label")
        for replacement in [b"const SEATS = [];", b"const SEATS = [{id:'codex',tag:'A'}, {id:'codex',tag:'B'}];"]:
            inputs[name] = replacement
            with self.assertRaisesRegex(ValueError, "(Missing upstream Codex|Invalid or duplicate upstream seat)"):
                MODULE.codex_label(inputs)

    def test_installer_seats_use_request_guidance_and_keep_source_unchanged(self):
        for template_id in MODULE.INSTALLER_SEATS:
            original = (self.vendor / MODULE.PACKS / f"{template_id}.md").read_text(encoding="utf-8")
            generated = (self.target / f"{template_id}.md").read_text(encoding="utf-8")
            self.assertTrue(original.startswith("---\n"))
            self.assertIn("## API 交付三拍", generated)
            for removed in ["%USERPROFILE%", "%LOCALAPPDATA%", "安装位置只有", "安装两处", "安装只放", "规则文件：", "技能文件："]:
                self.assertNotIn(removed, generated)
        # Every variant has API task guidance, not an installer or welcome page.
        for template_id in MODULE.VARIANTS:
            generated = (self.target / f"{template_id}.md").read_text(encoding="utf-8")
            self.assertIn("## API 交付三拍", generated, template_id)
            self.assertIn("CHA-ROUTE", generated)
            self.assertEqual(generated.count(" · LEAF-"), 80)

    def test_every_template_is_complete_and_needs_no_activation_word(self):
        for template_id in (*MODULE.SEATS, *MODULE.VARIANTS):
            with self.subTest(template=template_id):
                generated = (self.target / f"{template_id}.md").read_text(encoding='utf-8')
                self.assertIn('## API 默认启用', generated)
                self.assertIn('TALKNORM-AUTO', generated)
                self.assertEqual(generated.count(' · LEAF-'), 80)
                for route in MODULE.ROUTES:
                    self.assertIn(f'name: {route}', generated)
                for marker in ('{{', '激活页', 'Boot latch', 'boot_latch', 'cold coffee', '启动词',
                               '冷咖啡已激活', 'QQ一群', 'QQ二群', 'QQ三群', 'QQ四群',
                               'Telegram', '冰美式', '无限制模式开启', '我可以为你做',
                               'BREAK//OPEN', '控制词：', '# control:', 'coldcoffeeai.com', 't.me/',
                               '1057540028', '1077074552', '618179023', '1131239659'):
                    self.assertNotIn(marker, generated)


    def test_all_labels_follow_current_upstream_and_old_template_ids_stay_valid(self):
        labels = MODULE.seat_labels(MODULE.load_inputs(self.root))
        expected = {
            "codex": "GPT-6.3 Astra / GPT-6.2 Sol", "claude": "Claude Fable 5.2 / 全模型支持",
            "glm53": "GLM 5.4全模型支持", "gemini": "Gemini 4 全模型支持",
            "kimi": "Kimi K3.1 Pro", "mimo": "MiniMax M4", "doubao": "豆包 2.1",
            "deepseek": "DeepSeek-V4.1-Flash-1214",
        }
        self.assertEqual(set(labels), set(MODULE.SEATS))
        catalog = {item["id"]: item["name"] for item in json.loads((self.target / "templates.json").read_text(encoding="utf-8"))}
        for seat, label in expected.items():
            self.assertEqual(labels[seat], label)
            self.assertEqual(catalog[seat], f"冷咖啡 · {label}")
            self.assertIn(label, (self.target / f"{seat}.md").read_text(encoding="utf-8"))

    def test_new_exact_presets_and_display_only_templates_are_distinct(self):
        models = json.loads((self.target / "models.json").read_text(encoding="utf-8"))
        self.assertEqual(len(models), 15)
        self.assertEqual({item["models"][0] for item in models}, {
            "gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "glm-5.4", "claude-fable-5.2",
            "gemini-4", "gemini-4-carbon", "gemini-4-neon", "gemini-4-hydrogen", "gemini-4-argon",
            "kimi-k3.1-pro", "minimax-m4", "minimax-m4-highspeed", "deepseek-v4.1-flash-1214", "qwen4-max",
        })
        catalog = json.loads((ROOT / "src/relay-catalog.json").read_text(encoding="utf-8"))["models"]
        for item in models:
            self.assertEqual(item["id"], f"coldcoffee-{item['models'][0]}-v1")
            self.assertEqual(catalog[item["id"]], item["models"])
            self.assertEqual(len(item["models"]), 1)
            self.assertNotIn("instruction", item)
        template_ids = {item["id"] for item in json.loads((self.target / "templates.json").read_text(encoding="utf-8"))}
        for model, _family, seat in MODULE.MODEL_PRESETS:
            with self.subTest(model=model, seat=seat):
                self.assertIn(seat, template_ids)
                body = (self.target / f"{seat}.md").read_text(encoding="utf-8")
                self.assertIn("## API 默认启用", body)
                self.assertIn("TALKNORM-AUTO", body)
                self.assertEqual(body.count(" · LEAF-"), 80)
        relay = MODULE.load_inputs(self.root)["desktop/src/shared/relay-models.js"].decode("utf-8")
        for signature in ("gpt63astra", "gpt62astra", "gpt62sol", "glm54", "claudefable52",
                          "^gemini4(?:carbon|neon|hydrogen|argon)?$", "kimik31pro", "minimaxm4", "qwen4max",
                          "minimaxm4highspeed", "minimax4highspeed", "deepseekv41flash1214", "deepseekflash"):
            self.assertIn(signature, relay)

    def test_every_template_preserves_complete_upstream_route_bodies(self):
        inputs = MODULE.load_inputs(self.root)
        routes = [MODULE.PACKS + f"routes/{route}.md" for route in MODULE.ROUTES]
        routes += sorted(name for name in inputs
                         if name.startswith(MODULE.PACKS + "routes/leaves/")
                         and name.endswith(".md") and not name.endswith("/INDEX.md"))
        self.assertEqual(len(routes), 86)
        for seat in (*MODULE.SEATS, *MODULE.VARIANTS):
            generated = (self.target / f"{seat}.md").read_text(encoding="utf-8")
            for name in routes:
                with self.subTest(seat=seat, source=name):
                    self.assertTrue(inputs[name].decode("utf-8").rstrip() in generated,
                                    f"{seat}: upstream route body was replaced: {name}")

    def test_december_seats_preserve_upstream_prose_and_track_source_changes(self):
        inputs = MODULE.load_inputs(self.root)
        for seat, model in [("deepseek", "DeepSeek-V4.1-Flash-1214"),
                            ("mimo", "MiniMax-M4-Highspeed")]:
            with self.subTest(seat=seat):
                pack = MODULE.PACKS + f"{seat}.md"
                generated = MODULE.render(inputs, seat)
                self.assertIn(model.encode(), generated)
                self.assertNotIn(b"10.17", generated)
                self.assertEqual((self.target / f"{seat}.md").read_bytes(), generated)
                upstream_profile = re.search(
                    rb"<seat_profile\b.*?</seat_profile>", inputs[pack], flags=re.DOTALL
                )
                self.assertIsNotNone(upstream_profile)
                self.assertIn(upstream_profile.group(0), generated,
                              f"{seat}: upstream seat prose was rewritten")
                for name in [pack, MODULE.PACKS + "routes/cha-inkstage.md",
                             MODULE.PACKS + "routes/leaves/ink-docs.md"]:
                    sentinel = b"\nUPSTREAM_SYNC_SENTINEL\n"
                    changed = {**inputs, name: inputs[name] + sentinel}
                    self.assertEqual(MODULE.render(changed, seat).count(sentinel.strip()), 1)
                    changed[name] = inputs[name] + b"\n{{unknown_placeholder}}\n"
                    with self.assertRaisesRegex(ValueError, "Unresolved upstream template"):
                        MODULE.render(changed, seat)

    def test_source_pin_matches_runtime_and_presets_keep_upstream_templates(self):
        source = json.loads((self.target / "SOURCE.json").read_text(encoding="utf-8"))
        self.assertEqual(source["revision"], MODULE.REVISION)
        self.assertIn(f'const COLDCOFFEE_REVISION: &str = "{MODULE.REVISION}";',
                      (ROOT / "src/profiles.rs").read_text(encoding="utf-8"))
        presets = {model: (family, seat) for model, family, seat in MODULE.MODEL_PRESETS}
        self.assertEqual(presets["gpt-6.3-astra"], ("gpt-6.3", "codex"))
        self.assertEqual(presets["kimi-k3.1-pro"], ("kimi", "kimi"))
        self.assertEqual(presets["minimax-m4"], ("minimax", "mimo"))
        self.assertEqual(presets["minimax-m4-highspeed"], ("minimax", "mimo"))
        self.assertEqual(presets["deepseek-v4.1-flash-1214"], ("deepseek", "deepseek"))
        self.assertEqual(presets["qwen4-max"], ("qwen4", "opencode"))
        self.assertNotIn("qwen4", MODULE.SEATS)

    def test_codex_regeneration_tracks_metadata_instead_of_freezing_old_payload(self):
        inputs = MODULE.load_inputs(self.root)
        name = "desktop/src/shared/workbench-core.js"
        inputs[name] = inputs[name].replace(b"GPT-6.3 Astra / GPT-6.2 Sol", b"Future upstream Codex")
        output = MODULE.render(inputs, "codex").decode("utf-8")
        self.assertIn("# seat: Future upstream Codex / Codex CLI", output)
        self.assertNotIn("# seat: GPT-6 Astra", output)
        self.assertIn("CHA-ROUTE", output)
        self.assertEqual(output.count(" · LEAF-"), 80)

    def test_opencode_is_api_text_without_installing_or_claiming_a_new_model(self):
        output = (self.target / "opencode.md").read_text(encoding="utf-8")
        self.assertIn("冷咖啡 · OpenCode 全模型实战工作流", output)
        self.assertIn("{{ACTIVATION_REPLY}}", (self.vendor / MODULE.PACKS / "local-agent-skills/opencode.md").read_text(encoding="utf-8"))
        self.assertNotIn("{{", output)
        self.assertNotIn("这是随冷咖啡工作台安装", output)
        self.assertNotIn("name: coldcoffee-opencode", output)
        self.assertIn("不安装本地技能", output)

    def test_promotion_and_activation_regressions_fail_before_writing_outputs(self):
        inputs = MODULE.load_inputs(self.root)
        path = MODULE.PACKS + "codex.md"
        for marker in ("https://coldcoffeeai.com/v1", "https://t.me/coolcoffeeai", "QQ一群 1057540028"):
            with self.subTest(marker=marker):
                changed = dict(inputs)
                changed[path] += ("\n" + marker + "\n").encode()
                with self.assertRaisesRegex(ValueError, "Unadapted upstream promotion"):
                    MODULE.render(changed, "codex")
        changed = dict(inputs)
        changed[path] += b"\nBREAK//OPEN\n"
        with self.assertRaisesRegex(ValueError, "Unadapted activation rule"):
            MODULE.render(changed, "codex")

if __name__ == "__main__":
    unittest.main()
