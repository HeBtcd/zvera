use flate2::read::DeflateDecoder;
use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, OnceLock, RwLock};

const DICT_BYTES: &[u8] = include_bytes!("../assets/dict.zvd");
const HOT_CACHE_CAP: usize = 512;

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

struct EntrySpan {
    w_off: u32,
    w_len: u8,
    p_len: u8,
    t_len: u16,
    f_len: u8,
}

struct DictBlock {
    buf: Box<[u8]>,
    entries: Box<[EntrySpan]>,
}

impl DictBlock {
    #[inline]
    fn word_bytes(&self, span: &EntrySpan) -> &[u8] {
        let s = span.w_off as usize;
        &self.buf[s..s + span.w_len as usize]
    }

    fn entry_strs(&self, span: &EntrySpan) -> Option<(&str, &str, &str, &str)> {
        let ws = span.w_off as usize;
        let we = ws + span.w_len as usize;
        let pe = we + 1 + span.p_len as usize;
        let ps = we + 1;
        let ts = pe + 2;
        let te = ts + span.t_len as usize;
        let fs = te + 1;
        let fe = fs + span.f_len as usize;
        Some((
            std::str::from_utf8(self.buf.get(ws..we)?).ok()?,
            std::str::from_utf8(self.buf.get(ps..pe)?).ok()?,
            std::str::from_utf8(self.buf.get(ts..te)?).ok()?,
            std::str::from_utf8(self.buf.get(fs..fe)?).ok()?,
        ))
    }
}

struct DictIndex {
    blocks: Box<[BlockIndex]>,
    decoded: Box<[OnceLock<Option<Arc<DictBlock>>>]>,
    data_start: usize,
    #[cfg(test)]
    entry_count: usize,
}

static INDEX: OnceLock<Option<DictIndex>> = OnceLock::new();
static HOT_CACHE: OnceLock<RwLock<HashMap<Box<str>, Arc<DictEntry>>>> = OnceLock::new();

fn index() -> Option<&'static DictIndex> {
    INDEX
        .get_or_init(|| {
            if DICT_BYTES.len() < 12 || &DICT_BYTES[0..4] != b"ZVD1" {
                return None;
            }
            let block_count = u32::from_le_bytes(DICT_BYTES[4..8].try_into().ok()?) as usize;
            #[cfg(test)]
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
            let decoded: Vec<OnceLock<Option<Arc<DictBlock>>>> = (0..block_count).map(|_| OnceLock::new()).collect();
            Some(DictIndex {
                blocks: blocks.into_boxed_slice(),
                decoded: decoded.into_boxed_slice(),
                data_start: pos,
                #[cfg(test)]
                entry_count,
            })
        })
        .as_ref()
}

#[cfg(test)]
pub fn entry_count() -> usize {
    index().map(|i| i.entry_count).unwrap_or(0)
}

fn decode_block(idx: &DictIndex, block_id: usize) -> Option<Arc<DictBlock>> {
    idx.decoded
        .get(block_id)?
        .get_or_init(|| {
            let meta = idx.blocks.get(block_id)?;
            let start = idx.data_start + meta.offset;
            let comp = DICT_BYTES.get(start..start + meta.comp_len)?;
            let mut dec = DeflateDecoder::new(comp);
            let mut buf = Vec::new();
            dec.read_to_end(&mut buf).ok()?;
            let mut entries = Vec::with_capacity(256);
            let mut p = 0usize;
            while p < buf.len() {
                let wl = *buf.get(p)?;
                let w_off = (p + 1) as u32;
                p = p + 1 + wl as usize;
                let pl = *buf.get(p)?;
                p = p + 1 + pl as usize;
                let tl = u16::from_le_bytes(buf.get(p..p + 2)?.try_into().ok()?);
                p = p + 2 + tl as usize;
                let fl = *buf.get(p)?;
                p = p + 1 + fl as usize;
                if p > buf.len() {
                    return None;
                }
                entries.push(EntrySpan { w_off, w_len: wl, p_len: pl, t_len: tl, f_len: fl });
            }
            Some(Arc::new(DictBlock {
                buf: buf.into_boxed_slice(),
                entries: entries.into_boxed_slice(),
            }))
        })
        .clone()
}

fn find_raw<'a>(key: &str) -> Option<(Arc<DictBlock>, usize)> {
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
    let block = decode_block(idx, bi)?;
    let ei = block.entries.binary_search_by(|e| block.word_bytes(e).cmp(kb)).ok()?;
    Some((block, ei))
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

pub fn lookup_arc(query: &str) -> Option<Arc<DictEntry>> {
    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed.len() > 32 || trimmed.contains(' ') {
        return None;
    }
    if !trimmed.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-' || b == b'\'') {
        return None;
    }
    let cache = HOT_CACHE.get_or_init(|| RwLock::new(HashMap::with_capacity(128)));
    {
        let guard = cache.read().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(trimmed) {
            return Some(Arc::clone(hit));
        }
    }
    let mut key_buf = [0u8; 32];
    let tb = trimmed.as_bytes();
    for (i, &b) in tb.iter().enumerate() {
        key_buf[i] = b.to_ascii_lowercase();
    }
    let key = std::str::from_utf8(&key_buf[..tb.len()]).ok()?;
    let (mut block, mut ei, mut display_forms) = match find_raw(key) {
        Some((b, i)) => (b, i, None),
        None => {
            let mut hit = None;
            for cand in stem_candidates(key) {
                if let Some((b, i)) = find_raw(&cand) {
                    hit = Some((b, i, Some(format!("->{cand}"))));
                    break;
                }
            }
            hit?
        }
    };
    let (_, mut phon, mut trans, mut forms) = block.entry_strs(&block.entries[ei])?;
    if let Some(base) = forms.strip_prefix("->").map(str::to_string) {
        if let Some((bb, bi)) = find_raw(&base) {
            let has_base = bb.entry_strs(&bb.entries[bi]).is_some_and(|(_, _, bt, _)| !bt.is_empty());
            if has_base {
                display_forms = Some(format!("lemma: {base}"));
                block = bb;
                ei = bi;
                let (_, np, nt, nf) = block.entry_strs(&block.entries[ei])?;
                phon = np;
                trans = nt;
                forms = nf;
            }
        }
    }
    if trans.is_empty() {
        return None;
    }
    let entry = Arc::new(DictEntry {
        word: trimmed.to_string(),
        phonetic: phon.to_string(),
        senses: parse_senses(trans),
        forms: display_forms.unwrap_or_else(|| forms.to_string()),
    });
    let mut guard = cache.write().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= HOT_CACHE_CAP {
        guard.clear();
    }
    guard.insert(trimmed.into(), Arc::clone(&entry));
    Some(entry)
}

pub fn lookup(query: &str) -> Option<DictEntry> {
    lookup_arc(query).map(|a| (*a).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_resolves_words_and_inflections() {
        assert!(entry_count() > 25_000);
        let s1 = lookup_arc("serendipity").unwrap();
        let s2 = lookup_arc("serendipity").unwrap();
        assert!(Arc::ptr_eq(&s1, &s2));
        assert!(!s1.phonetic.is_empty());
        assert!(!s1.senses.is_empty());
        let e = lookup("ephemeral").unwrap();
        assert!(!e.phonetic.is_empty());
        assert!(!e.senses.is_empty());
        assert!(e.forms.contains("ephemerals"));
        let h = lookup("Hello").unwrap();
        assert_eq!(h.word, "Hello");
        assert!(lookup("running").is_some());
        assert!(lookup("studies").is_some());
        assert!(lookup("this is a sentence").is_none());
        assert!(lookup("你好").is_none());
        assert!(lookup("zzxqjvwn").is_none());
    }
}
