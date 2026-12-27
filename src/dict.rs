use flate2::read::DeflateDecoder;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Mutex, OnceLock};

const DICT_BYTES: &[u8] = include_bytes!("../assets/dict.zvd");
const BLOCK_CACHE_CAP: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictEntry {
    pub word: String,
    pub phonetic: String,
    pub senses: Vec<(Option<String>, String)>,
    pub forms: String,
}

impl DictEntry {
    pub fn summary(&self) -> String {
        self.senses
            .iter()
            .map(|(pos, m)| match pos {
                Some(p) => format!("{p} {m}"),
                None => m.clone(),
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

struct BlockIndex {
    first_key: Vec<u8>,
    offset: usize,
    comp_len: usize,
}

struct DictIndex {
    blocks: Vec<BlockIndex>,
    data_start: usize,
    entry_count: usize,
}

type RawEntry = (String, String, String, String);
static INDEX: OnceLock<Option<DictIndex>> = OnceLock::new();
static BLOCK_CACHE: OnceLock<Mutex<VecDeque<(usize, Vec<RawEntry>)>>> = OnceLock::new();

fn index() -> Option<&'static DictIndex> {
    INDEX
        .get_or_init(|| {
            if DICT_BYTES.len() < 12 || &DICT_BYTES[0..4] != b"ZVD1" {
                return None;
            }
            let block_count = u32::from_le_bytes(DICT_BYTES[4..8].try_into().ok()?) as usize;
            let entry_count = u32::from_le_bytes(DICT_BYTES[8..12].try_into().ok()?) as usize;
            let mut pos = 12usize;
            let mut blocks = Vec::with_capacity(block_count);
            for _ in 0..block_count {
                let klen = *DICT_BYTES.get(pos)? as usize;
                pos += 1;
                let key = DICT_BYTES.get(pos..pos + klen)?.to_vec();
                pos += klen;
                let offset = u32::from_le_bytes(DICT_BYTES.get(pos..pos + 4)?.try_into().ok()?) as usize;
                let comp_len = u32::from_le_bytes(DICT_BYTES.get(pos + 4..pos + 8)?.try_into().ok()?) as usize;
                pos += 8;
                blocks.push(BlockIndex { first_key: key, offset, comp_len });
            }
            Some(DictIndex { blocks, data_start: pos, entry_count })
        })
        .as_ref()
}

pub fn entry_count() -> usize {
    index().map(|i| i.entry_count).unwrap_or(0)
}

fn load_block(idx: &DictIndex, block_id: usize) -> Option<Vec<RawEntry>> {
    let lock = BLOCK_CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(BLOCK_CACHE_CAP)));
    {
        let mut cache = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = cache.iter().position(|(id, _)| *id == block_id) {
            let item = cache.remove(pos)?;
            let out = item.1.clone();
            cache.push_front(item);
            return Some(out);
        }
    }
    let meta = idx.blocks.get(block_id)?;
    let start = idx.data_start + meta.offset;
    let comp = DICT_BYTES.get(start..start + meta.comp_len)?;
    let mut dec = DeflateDecoder::new(comp);
    let mut buf = Vec::new();
    dec.read_to_end(&mut buf).ok()?;
    let mut out = Vec::with_capacity(256);
    let mut p = 0usize;
    while p < buf.len() {
        let wl = *buf.get(p)? as usize;
        p += 1;
        let word = std::str::from_utf8(buf.get(p..p + wl)?).ok()?.to_string();
        p += wl;
        let pl = *buf.get(p)? as usize;
        p += 1;
        let phon = std::str::from_utf8(buf.get(p..p + pl)?).ok()?.to_string();
        p += pl;
        let tl = u16::from_le_bytes(buf.get(p..p + 2)?.try_into().ok()?) as usize;
        p += 2;
        let trans = std::str::from_utf8(buf.get(p..p + tl)?).ok()?.to_string();
        p += tl;
        let fl = *buf.get(p)? as usize;
        p += 1;
        let forms = std::str::from_utf8(buf.get(p..p + fl)?).ok()?.to_string();
        p += fl;
        out.push((word, phon, trans, forms));
    }
    let mut cache = lock.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(id, _)| *id != block_id);
    cache.push_front((block_id, out.clone()));
    if cache.len() > BLOCK_CACHE_CAP {
        cache.pop_back();
    }
    Some(out)
}

fn lookup_exact_raw(key: &str) -> Option<RawEntry> {
    let idx = index()?;
    if idx.blocks.is_empty() {
        return None;
    }
    let kb = key.as_bytes();
    let bi = match idx.blocks.binary_search_by(|b| b.first_key.as_slice().cmp(kb)) {
        Ok(i) => i,
        Err(0) => return None,
        Err(i) => i - 1,
    };
    let block = load_block(idx, bi)?;
    block.binary_search_by(|e| e.0.as_str().cmp(key)).ok().map(|i| block[i].clone())
}

fn parse_senses(raw: &str) -> Vec<(Option<String>, String)> {
    const POS: &[&str] = &[
        "interj.", "prep.", "conj.", "pron.", "abbr.", "adj.", "adv.", "art.", "num.", "aux.",
        "int.", "vt.", "vi.", "n.", "v.", "a.", "r.", "s.",
    ];
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        let mut matched = None;
        for tag in POS {
            if let Some(rest) = lower.strip_prefix(tag) {
                if rest.starts_with(' ') || rest.starts_with('\t') {
                    let norm = match *tag {
                        "a." => "adj.",
                        "r." => "adv.",
                        other => other,
                    };
                    matched = Some((Some(norm.to_string()), t[tag.len()..].trim().to_string()));
                    break;
                }
            }
        }
        out.push(matched.unwrap_or_else(|| (None, t.to_string())));
    }
    out
}

fn stem_candidates(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<String>, s: String| {
        if s.len() >= 2 && s != word && !out.contains(&s) {
            out.push(s);
        }
    };
    for (suf, rep) in [
        ("ies", "y"), ("ied", "y"), ("ing", ""), ("ing", "e"),
        ("ed", ""), ("ed", "e"), ("es", ""), ("s", ""),
        ("er", ""), ("er", "e"), ("est", ""), ("est", "e"), ("ly", ""),
    ] {
        if let Some(stem) = word.strip_suffix(suf) {
            let cand = format!("{stem}{rep}");
            push(&mut out, cand);
            if rep.is_empty() && stem.len() >= 3 {
                let b = stem.as_bytes();
                if b[b.len() - 1] == b[b.len() - 2] {
                    push(&mut out, stem[..stem.len() - 1].to_string());
                }
            }
        }
    }
    out
}

pub fn lookup(query: &str) -> Option<DictEntry> {
    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed.len() > 32 || trimmed.contains(' ') {
        return None;
    }
    if !trimmed.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-' || b == b'\'') {
        return None;
    }
    let key = trimmed.to_ascii_lowercase();
    let (mut found, mut display_forms) = match lookup_exact_raw(&key) {
        Some(raw) => (raw, None),
        None => {
            let mut hit = None;
            for cand in stem_candidates(&key) {
                if let Some(raw) = lookup_exact_raw(&cand) {
                    hit = Some((raw, Some(format!("->{cand}"))));
                    break;
                }
            }
            hit?
        }
    };
    if let Some(base) = found.3.strip_prefix("->").map(str::to_string) {
        if let Some(base_raw) = lookup_exact_raw(&base) {
            if !base_raw.2.is_empty() {
                display_forms = Some(format!("lemma: {base}"));
                found = base_raw;
            }
        }
    }
    if found.2.is_empty() {
        return None;
    }
    Some(DictEntry {
        word: trimmed.to_string(),
        phonetic: found.1,
        senses: parse_senses(&found.2),
        forms: display_forms.unwrap_or(found.3),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_resolves_words_and_inflections() {
        assert!(entry_count() > 25_000);
        let s = lookup("serendipity").unwrap();
        assert!(!s.phonetic.is_empty());
        assert!(!s.senses.is_empty());
        let h = lookup("Hello").unwrap();
        assert_eq!(h.word, "Hello");
        assert!(lookup("running").is_some());
        assert!(lookup("studies").is_some());
        assert!(lookup("this is a sentence").is_none());
        assert!(lookup("你好").is_none());
        assert!(lookup("zzxqjvwn").is_none());
    }
}
