use crate::config::exe_dir;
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
    exe_dir().join("vocab.jsonl")
}

pub fn load_vocab(path: &Path) -> Vec<VocabEntry> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<VocabEntry>(trimmed) {
            if !entry.word.trim().is_empty() {
                entries.push(entry);
            }
        }
    }
    entries
}

pub fn save_vocab_entry(
    path: &Path,
    word: &str,
    translation: &str,
    context: &str,
) -> Result<Vec<VocabEntry>, String> {
    let word = word.trim();
    if word.is_empty() {
        return Err("词条不能为空".to_string());
    }
    let word_key = word.to_lowercase();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let created_at = now.as_secs();
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let entry = VocabEntry {
        id: format!("{}-{seq}", now.as_millis()),
        word: word.to_string(),
        translation: translation.trim().to_string(),
        context: context.trim().to_string(),
        created_at,
    };

    let mut entries = load_vocab(path);
    entries.retain(|e| e.word.trim().to_lowercase() != word_key);
    entries.insert(0, entry);
    write_vocab_atomic(path, &entries)?;
    Ok(entries)
}

pub fn remove_vocab_entry(path: &Path, id_or_word: &str) -> Result<Vec<VocabEntry>, String> {
    let target = id_or_word.trim();
    let mut entries = load_vocab(path);
    if target.is_empty() {
        return Ok(entries);
    }
    let target_lower = target.to_lowercase();
    let before = entries.len();
    entries.retain(|e| e.id != target && e.word.trim().to_lowercase() != target_lower);
    if entries.len() != before {
        write_vocab_atomic(path, &entries)?;
    }
    Ok(entries)
}

pub fn contains_word(entries: &[VocabEntry], word: &str) -> bool {
    let target = word.trim().to_lowercase();
    if target.is_empty() {
        return false;
    }
    entries.iter().any(|e| e.word.trim().to_lowercase() == target)
}

pub fn export_anki_tsv(entries: &[VocabEntry], path: &Path) -> Result<usize, String> {
    let mut out = String::new();
    for entry in entries {
        let word = sanitize_tsv_field(&entry.word);
        let translation = sanitize_tsv_field(&entry.translation);
        let context = sanitize_tsv_field(&entry.context);
        out.push_str(&word);
        out.push('\t');
        out.push_str(&translation);
        out.push('\t');
        out.push_str(&context);
        out.push('\n');
    }
    write_file_atomic(path, out.as_bytes())?;
    Ok(entries.len())
}

fn sanitize_tsv_field(value: &str) -> String {
    value
        .replace("\r\n", " ")
        .replace(['\r', '\n', '\t'], " ")
        .trim()
        .to_string()
}

fn write_vocab_atomic(path: &Path, entries: &[VocabEntry]) -> Result<(), String> {
    let mut out = String::new();
    for entry in entries {
        let line = serde_json::to_string(entry)
            .map_err(|e| format!("生词序列化失败: {e}"))?;
        out.push_str(&line);
        out.push('\n');
    }
    write_file_atomic(path, out.as_bytes())
}

fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建目录 {}: {e}", parent.display()))?;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("data");
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!("{file_name}.tmp.{}.{seq}", std::process::id());
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, bytes)
        .map_err(|e| format!("无法写入临时文件 {}: {e}", tmp_path.display()))?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("无法覆盖文件 {}: {err}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "qt_vocab_test_{}_{seq}_{name}",
            std::process::id()
        ))
    }

    #[test]
    fn load_missing_and_skip_malformed() {
        let path = temp_path("malformed.jsonl");
        let _ = fs::remove_file(&path);
        assert!(load_vocab(&path).is_empty());

        let content = concat!(
            "{\"id\":\"1\",\"word\":\"ephemeral\",\"translation\":\"短暂的\",\"context\":\"ctx\",\"created_at\":1}\n",
            "not valid json\n",
            "\n",
            "{\"id\":\"2\",\"word\":\"  \",\"translation\":\"blank\",\"context\":\"\",\"created_at\":2}\n",
            "{\"id\":\"3\",\"word\":\"lucid\",\"translation\":\"清晰的\",\"context\":\"\",\"created_at\":3}\n"
        );
        fs::write(&path, content).unwrap();
        let loaded = load_vocab(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].word, "ephemeral");
        assert_eq!(loaded[1].word, "lucid");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn save_dedups_case_insensitively_and_orders_newest_first() {
        let path = temp_path("dedup.jsonl");
        let _ = fs::remove_file(&path);

        let list1 = save_vocab_entry(&path, " Alpha ", "阿尔法", "first").unwrap();
        assert_eq!(list1.len(), 1);
        assert_eq!(list1[0].word, "Alpha");

        let list2 = save_vocab_entry(&path, "Beta", "贝塔", "second").unwrap();
        assert_eq!(list2.len(), 2);
        assert_eq!(list2[0].word, "Beta");
        assert_eq!(list2[1].word, "Alpha");

        let list3 = save_vocab_entry(&path, "alpha", "甲", "updated").unwrap();
        assert_eq!(list3.len(), 2);
        assert_eq!(list3[0].word, "alpha");
        assert_eq!(list3[0].translation, "甲");
        assert_eq!(list3[0].context, "updated");
        assert_eq!(list3[1].word, "Beta");

        assert!(contains_word(&list3, " ALPHA "));
        assert!(contains_word(&list3, "beta"));
        assert!(!contains_word(&list3, "gamma"));

        assert!(save_vocab_entry(&path, "   ", "空", "").is_err());

        let reloaded = load_vocab(&path);
        assert_eq!(reloaded, list3);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn removes_by_id_or_case_insensitive_word() {
        let path = temp_path("remove.jsonl");
        let _ = fs::remove_file(&path);

        save_vocab_entry(&path, "One", "一", "").unwrap();
        let entries = save_vocab_entry(&path, "Two", "二", "").unwrap();
        let two_id = entries[0].id.clone();

        let after_id = remove_vocab_entry(&path, &two_id).unwrap();
        assert_eq!(after_id.len(), 1);
        assert_eq!(after_id[0].word, "One");

        let after_word = remove_vocab_entry(&path, "oNe").unwrap();
        assert!(after_word.is_empty());
        assert!(load_vocab(&path).is_empty());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn exports_anki_tsv_with_escaped_fields() {
        let path = temp_path("anki.tsv");
        let _ = fs::remove_file(&path);

        let entries = vec![
            VocabEntry {
                id: "1".to_string(),
                word: "take\toff".to_string(),
                translation: "起飞\n脱下".to_string(),
                context: "The plane\r\nwill take off.".to_string(),
                created_at: 10,
            },
            VocabEntry {
                id: "2".to_string(),
                word: "lucid".to_string(),
                translation: "清晰的".to_string(),
                context: "a lucid explanation".to_string(),
                created_at: 20,
            },
        ];

        let count = export_anki_tsv(&entries, &path).unwrap();
        assert_eq!(count, 2);
        let content = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "take off\t起飞 脱下\tThe plane will take off.");
        assert_eq!(lines[1], "lucid\t清晰的\ta lucid explanation");
        for line in lines {
            assert_eq!(line.split('\t').count(), 3);
        }
        let _ = fs::remove_file(&path);
    }
}
