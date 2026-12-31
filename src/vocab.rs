use crate::config::{app_data_dir, exe_dir};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabEntry {
    pub id: String,
    pub word: String,
    pub translation: String,
    pub context: String,
    pub created_at: u64,
}

pub fn default_vocab_path() -> PathBuf {
    let beside = exe_dir().join("vocab.jsonl");
    if beside.exists() {
        beside
    } else {
        app_data_dir().join("vocab.jsonl")
    }
}

pub fn load_vocab(path: &Path) -> Vec<VocabEntry> {
    fs::read_to_string(path)
        .map(|raw| {
            raw.lines()
                .filter_map(|l| serde_json::from_str::<VocabEntry>(l.trim()).ok())
                .filter(|e| !e.word.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_vocab_entry(path: &Path, word: &str, translation: &str, context: &str) -> Result<Vec<VocabEntry>, String> {
    let word = word.trim();
    if word.is_empty() {
        return Err("Word cannot be empty".to_string());
    }
    let key = word.to_lowercase();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut entries = load_vocab(path);
    entries.retain(|e| e.word.trim().to_lowercase() != key);
    entries.insert(0, VocabEntry {
        id: format!("{}-{seq}", now.as_millis()),
        word: word.to_string(),
        translation: translation.trim().to_string(),
        context: context.trim().to_string(),
        created_at: now.as_secs(),
    });
    write_vocab_atomic(path, &entries)?;
    Ok(entries)
}

pub fn remove_vocab_entry(path: &Path, id_or_word: &str) -> Result<Vec<VocabEntry>, String> {
    let t = id_or_word.trim();
    let mut entries = load_vocab(path);
    if !t.is_empty() {
        let low = t.to_lowercase();
        let before = entries.len();
        entries.retain(|e| e.id != t && e.word.trim().to_lowercase() != low);
        if entries.len() != before {
            write_vocab_atomic(path, &entries)?;
        }
    }
    Ok(entries)
}

pub fn contains_word(entries: &[VocabEntry], word: &str) -> bool {
    let t = word.trim().to_lowercase();
    !t.is_empty() && entries.iter().any(|e| e.word.trim().to_lowercase() == t)
}

pub fn export_anki_tsv(entries: &[VocabEntry], path: &Path) -> Result<usize, String> {
    let clean = |s: &str| s.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ").trim().to_string();
    let out: String = entries.iter().map(|e| format!("{}\t{}\t{}\n", clean(&e.word), clean(&e.translation), clean(&e.context))).collect();
    write_file_atomic(path, out.as_bytes())?;
    Ok(entries.len())
}

fn write_vocab_atomic(path: &Path, entries: &[VocabEntry]) -> Result<(), String> {
    let mut out = String::new();
    for e in entries {
        out.push_str(&serde_json::to_string(e).map_err(|err| format!("Serialize failed: {err}"))?);
        out.push('\n');
    }
    write_file_atomic(path, out.as_bytes())
}

fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(p).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!("{}.tmp.{}.{seq}", path.file_name().and_then(|n| n.to_str()).unwrap_or("data"), std::process::id()));
    fs::write(&tmp, bytes).map_err(|e| format!("write failed: {e}"))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("rename failed: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocab_crud_and_anki_export() {
        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("zv_vocab_{}_{seq}.jsonl", std::process::id()));
        let tsv = p.with_extension("tsv");
        let _ = fs::remove_file(&p);
        assert!(load_vocab(&p).is_empty());
        let l1 = save_vocab_entry(&p, " Alpha ", "a", "ctx").unwrap();
        assert_eq!(l1[0].word, "Alpha");
        let l2 = save_vocab_entry(&p, "alpha", "b\tline\n2", "c").unwrap();
        assert_eq!(l2.len(), 1);
        assert!(contains_word(&l2, "ALPHA"));
        assert_eq!(export_anki_tsv(&l2, &tsv).unwrap(), 1);
        assert_eq!(fs::read_to_string(&tsv).unwrap(), "alpha\tb line 2\tc\n");
        assert!(remove_vocab_entry(&p, "ALPHA").unwrap().is_empty());
        let _ = fs::remove_file(&p);
        let _ = fs::remove_file(&tsv);
    }

    #[test]
    fn vocab_nested_parent_save() {
        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("zv_vocab_nested_{}_{seq}", std::process::id()));
        let p = root.join("nested").join("vocab.jsonl");
        let _ = fs::remove_dir_all(&root);
        let entries = save_vocab_entry(&p, "hello", "你好", "").unwrap();
        assert_eq!(entries.len(), 1);
        assert!(p.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
