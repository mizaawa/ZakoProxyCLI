//! Per-key prompts are not part of the shared configuration. The forwarding
//! path reads just one active instruction, never drafts or preset collections.
use super::{Config, Result, Store, id};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const MAX_CHARS: usize = 100_000;
const MAX_PRESET_BYTES: usize = 6 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Preset {
    #[serde(default = "id")]
    id: String,
    name: String,
    #[serde(default)]
    content: String,
}

#[derive(Default, Deserialize)]
pub(crate) struct PromptPatch {
    custom_instruction: Option<String>,
    custom_instruction_enabled: Option<bool>,
    custom_presets: Option<Vec<Preset>>,
    prompt_revision: Option<u64>,
}

#[derive(Default, Serialize)]
pub(crate) struct KeyPrompts {
    custom_instruction: String,
    custom_instruction_enabled: bool,
    custom_presets: Vec<Preset>,
    prompt_revision: u64,
}

// Empty instruction ciphertext denotes an empty draft; whitespace in a
// nonempty draft is preserved verbatim, including leading and trailing lines.
struct Prepared {
    instruction: Option<(String, bool)>,
    enabled: Option<bool>,
    presets: Option<(usize, String)>,
    revision: Option<u64>,
}

pub(super) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS key_prompts (
        key_id TEXT PRIMARY KEY, revision INTEGER NOT NULL, enabled INTEGER NOT NULL,
        has_text INTEGER NOT NULL, instruction TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS key_presets (
        key_id TEXT PRIMARY KEY REFERENCES key_prompts(key_id) ON DELETE CASCADE,
        count INTEGER NOT NULL, payload TEXT NOT NULL);",
    )
    .map_err(|e| e.to_string())
}

impl PromptPatch {
    // Validate and encrypt before taking the shared SQLite lock. Imports from
    // the original PR must not lose data to new size or uniqueness rules.
    fn prepare(self, store: &Store, importing: bool) -> Result<Prepared> {
        let instruction = if let Some(text) = self.custom_instruction {
            if !importing && text.chars().count() > MAX_CHARS {
                return Err("Custom instruction exceeds 100000 characters".into());
            }
            Some((store.seal(&text)?, !text.trim().is_empty()))
        } else {
            None
        };
        let presets = if let Some(mut items) = self.custom_presets {
            if !importing && items.len() > 50 {
                return Err("At most 50 presets per key".into());
            }
            let mut names = HashSet::new();
            let mut ids = HashSet::new();
            for p in &mut items {
                if importing {
                    continue;
                }
                p.name = p.name.trim().to_owned();
                if p.name.is_empty() || p.name.chars().count() > 64 || !names.insert(p.name.clone())
                {
                    return Err("Preset names must be unique and 1–64 characters".into());
                }
                if p.id.trim().is_empty() || p.id.len() > 64 || !ids.insert(p.id.clone()) {
                    return Err("Invalid or duplicate preset ID".into());
                }
                if p.content.chars().count() > MAX_CHARS {
                    return Err("Preset exceeds 100000 characters".into());
                }
            }
            let json = serde_json::to_string(&items).map_err(|e| e.to_string())?;
            if !importing && json.len() > MAX_PRESET_BYTES {
                return Err("Presets exceed 6 MiB per key".into());
            }
            Some((items.len(), store.seal(&json)?))
        } else {
            None
        };
        Ok(Prepared {
            instruction,
            enabled: self.custom_instruction_enabled,
            presets,
            revision: self.prompt_revision,
        })
    }
}

impl Prepared {
    fn save(self, db: &Connection, key: &str) -> Result<()> {
        if self.instruction.is_none() && self.presets.is_none() && self.enabled.is_none() {
            return Ok(());
        }
        let (revision, enabled, has_text): (u64, bool, bool) = db
            .query_row(
                "SELECT revision, enabled, has_text FROM key_prompts WHERE key_id=?",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        if self.revision.is_some_and(|v| v != revision) {
            return Err("密钥提示词已被修改，请重新打开编辑器".into());
        }
        let present = self.instruction.as_ref().map(|(_, valid)| *valid);
        // PR #5 clients only send text: nonblank text activates it, clearing restores the original policy.
        let active = self.enabled.or(present).unwrap_or(enabled);
        let available = present.unwrap_or(has_text);
        if active && !available {
            return Err("启用自定义提示词前请先填写正文".into());
        }
        let body = self.instruction.map(|(sealed, _)| sealed);
        db.execute(
            "INSERT INTO key_prompts(key_id,revision,enabled,has_text,instruction)
            VALUES (?1,1,?2,?3,COALESCE(?4,'')) ON CONFLICT(key_id) DO UPDATE SET
            revision=revision+1,enabled=?2,has_text=?3,instruction=COALESCE(?4,instruction)",
            params![key, active, available, body],
        )
        .map_err(|e| e.to_string())?;
        if let Some((count, payload)) = self.presets {
            db.execute(
                "INSERT INTO key_presets(key_id,count,payload) VALUES (?1,?2,?3)
                ON CONFLICT(key_id) DO UPDATE SET count=?2,payload=?3",
                params![key, count, payload],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl Store {
    pub(super) fn migrate_prompts(&self, db: &Connection, raw: &Value) -> Result<()> {
        // An older binary can rename or remove keys while the new tables are dormant.
        db.execute("DELETE FROM key_prompts WHERE key_id NOT IN (
                SELECT json_extract(value,'$.id') FROM json_each((SELECT value FROM config WHERE id=1),'$.keys'))",[]).map_err(|e|e.to_string())?;
        for k in raw["keys"].as_array().into_iter().flatten() {
            if k.get("custom_instruction").is_none() && k.get("custom_presets").is_none() {
                continue;
            }
            let key = k["id"]
                .as_str()
                .ok_or("Missing key ID during prompt migration")?;
            let patch: PromptPatch =
                serde_json::from_value(k.clone()).map_err(|e| e.to_string())?;
            patch.prepare(self, true)?.save(db, key)?;
        }
        Ok(())
    }

    pub(crate) fn update_key(
        &self,
        key: &str,
        patch: PromptPatch,
        change: impl FnOnce(&mut Config) -> Result<()>,
    ) -> Result<()> {
        let prepared = patch.prepare(self, false)?;
        self.update_with(|cfg, db| {
            change(cfg)?;
            prepared.save(db, key)
        })
    }

    pub(crate) fn delete_key(&self, key: &str) -> Result<()> {
        self.update_with(|cfg, db| {
            cfg.keys.retain(|k| k.id != key);
            db.execute("DELETE FROM key_prompts WHERE key_id=?", [key])
                .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    pub(crate) fn active_instruction(&self, key: &str) -> Result<String> {
        let sealed: Option<String> = self
            .db
            .lock()
            .map_err(|e| e.to_string())?
            .query_row(
                "SELECT instruction FROM key_prompts WHERE key_id=? AND enabled=1",
                [key],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        sealed
            .map(|s| self.unseal(&s))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(crate) fn prompt_summaries(&self) -> Result<HashMap<String, (bool, usize)>> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let mut statement = db
            .prepare(
                "SELECT key_id, enabled, COALESCE(count, 0)
             FROM key_prompts LEFT JOIN key_presets USING(key_id)",
            )
            .map_err(|e| e.to_string())?;
        statement
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub(crate) fn key_prompts(&self, key: &str) -> Result<KeyPrompts> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let row: Option<(u64, bool, String, Option<String>)> = db
            .query_row(
                "SELECT revision, enabled, instruction, payload
             FROM key_prompts LEFT JOIN key_presets USING(key_id) WHERE key_id=?",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        drop(db);
        let Some((prompt_revision, custom_instruction_enabled, body, presets)) = row else {
            return Ok(KeyPrompts::default());
        };
        let custom_instruction = if body.is_empty() {
            String::new()
        } else {
            self.unseal(&body)?
        };
        let custom_presets = match presets {
            Some(sealed) => {
                serde_json::from_str(&self.unseal(&sealed)?).map_err(|e| e.to_string())?
            }
            None => Vec::new(),
        };
        Ok(KeyPrompts {
            prompt_revision,
            custom_instruction_enabled,
            custom_instruction,
            custom_presets,
        })
    }
}
