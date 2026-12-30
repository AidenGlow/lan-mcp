//! 版本随被控端的 Workspace 存活。每次新配对单独创建，不向下一位协作者公开旧内容。
use super::*;
use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};
use std::{
    collections::VecDeque,
    fmt,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const COUNT: usize = 64;
const BYTES: usize = 16 * LIMIT;
const MAX_LINES: usize = 32_768;
pub const MAX_DIFF_OFFSET: usize = 2 * LIMIT;
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Original,
    Created,
    Replaced,
    Edited,
    Copied,
    Moved,
    Restored,
}
impl Change {
    pub fn title(self) -> &'static str {
        match self {
            Self::Original => "原始内容",
            Self::Created => "新建",
            Self::Replaced => "覆盖",
            Self::Edited => "编辑",
            Self::Copied => "复制",
            Self::Moved => "移动",
            Self::Restored => "恢复",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub id: u64,
    pub path: String,
    pub time_ms: u64,
    pub change: Change,
    #[serde(skip)]
    pub digest: String,
    #[serde(with = "encoded")]
    bytes: Vec<u8>,
}
mod encoded {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(data: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(data))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        STANDARD
            .decode(String::deserialize(d)?)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    next: u64,
    entries: VecDeque<Version>,
}

#[derive(Clone, Default)]
pub(super) struct Versions(Arc<Mutex<Book>>);
impl fmt::Debug for Versions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Versions(..)")
    }
}

fn key(path: &str) -> String {
    relative_name(path).replace('\\', "/")
}
impl Book {
    fn record(&mut self, path: &str, bytes: &[u8], change: Change) {
        let digest = hash(bytes);
        if !matches!(change, Change::Moved | Change::Created | Change::Copied)
            && self
                .entries
                .iter()
                .find(|e| e.path == path)
                .is_some_and(|e| e.digest == digest)
        {
            return;
        }
        self.next += 1;
        let time_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.entries.push_front(Version {
            id: self.next,
            path: path.to_owned(),
            time_ms,
            change,
            digest,
            bytes: bytes.to_vec(),
        });
        let mut total = self.entries.iter().map(|e| e.bytes.len()).sum::<usize>();
        while self.entries.len() > COUNT || total > BYTES {
            if let Some(dropped) = self.entries.pop_back() {
                total -= dropped.bytes.len()
            } else {
                break;
            }
        }
    }
    fn find(&self, path: &str, id: u64) -> Outcome<&Version> {
        self.entries
            .iter()
            .find(|e| e.id == id && e.path == path)
            .ok_or_else(|| "文件没有这个版本，可能已超过本次保留上限。".into())
    }
}

#[derive(Clone)]
pub struct Row {
    pub id: u64,
    pub path: String,
    pub time_ms: u64,
    pub kind: &'static str,
    pub size: usize,
}
impl Workspace {
    /// 按实际成功落盘的顺序登记，读取、预览、失败和空改动不产生版本。
    pub(super) fn commit(
        &self,
        rel: &str,
        dest: &Path,
        raw: &[u8],
        expected: Option<&str>,
        change: Change,
    ) -> Outcome<Value> {
        let path = key(rel);
        let mut book = self.versions.0.lock().unwrap();
        let previous = expected.map(|_| read_text(dest)).transpose()?;
        if let (Some(before), Some(want)) = (&previous, expected)
            && hash(before) != want
        {
            return Err("原文件已变动，请先重新读取。".into());
        }
        if previous.as_deref() == Some(raw) {
            return Ok(json!({"bytes":raw.len(),"sha256":hash(raw),"written":false}));
        }
        let mut result = write_text(self.access, dest, raw, expected)?;
        if let Some(before) = previous {
            book.record(&path, &before, Change::Original)
        }
        book.record(&path, raw, change);
        result["version"] = json!(book.next);
        result["written"] = json!(true);
        Ok(result)
    }
    pub(super) fn moved(
        &self,
        rel: &str,
        to: &str,
        src: &Path,
        dst: &Path,
        bytes: &[u8],
    ) -> Outcome<Value> {
        let mut book = self.versions.0.lock().unwrap();
        if read_text(src)? != bytes {
            return Err("原文件已变动，请重新检查。".into());
        }
        publish(src, dst, false).map_err(|_| "无法移动或目标已存在。")?;
        let from = key(rel);
        let path = key(to);
        for item in &mut book.entries {
            if item.path == from {
                item.path.clone_from(&path)
            }
        }
        book.record(&path, bytes, Change::Moved);
        Ok(json!({"ok":true,"sha256":hash(bytes)}))
    }
    fn current_writable(&self, rel: &str) -> Outcome<(Pinned, Vec<u8>)> {
        let dest = self.validated(rel, false)?;
        self.access.permit(&dest.path)?;
        let raw = read_text(&dest.path)?;
        Ok((dest, raw))
    }
    pub fn history(&self, rel: &str, offset: usize, limit: usize) -> Outcome<Value> {
        let (_, current) = self.current_writable(rel)?;
        let path = key(rel);
        let book = self.versions.0.lock().unwrap();
        let all = book
            .entries
            .iter()
            .filter(|v| v.path == path)
            .collect::<Vec<_>>();
        let entries=all.iter().skip(offset).take(limit).map(|v|json!({
            "version":v.id, "time_unix_ms":v.time_ms, "change":v.change, "bytes":v.bytes.len(),"sha256":v.digest
        })).collect::<Vec<_>>();
        let end = offset.saturating_add(entries.len());
        Ok(
            json!({"entries":entries,"current_sha256":hash(&current),"nextOffset":(end<all.len()).then_some(end),
          "scope":"session","max_versions":COUNT,"max_bytes":BYTES}),
        )
    }
    pub fn diff(
        &self,
        rel: &str,
        version: u64,
        other: Option<u64>,
        offset: usize,
        limit: usize,
    ) -> Outcome<Value> {
        let (_, current) = self.current_writable(rel)?;
        let path = key(rel);
        let (a, b) = {
            let book = self.versions.0.lock().unwrap();
            let a = book.find(&path, version)?.bytes.clone();
            let b = match other {
                Some(id) => book.find(&path, id)?.bytes.clone(),
                None => current,
            };
            (a, b)
        };
        let mut diff = compare(&a, &b, offset, limit)?;
        diff["version"] = json!(version);
        diff["other_version"] = json!(other);
        Ok(diff)
    }
    pub fn restore(
        &self,
        rel: &str,
        version: u64,
        expected: &str,
        preview: bool,
    ) -> Outcome<Value> {
        let (dest, current) = self.current_writable(rel)?;
        if hash(&current) != expected {
            return Err("当前文件与预览不一致，请重新读取后核对。".into());
        }
        let path = key(rel);
        let old = self
            .versions
            .0
            .lock()
            .unwrap()
            .find(&path, version)?
            .bytes
            .clone();
        if preview {
            let mut out = compare(&current, &old, 0, 30)?;
            out["preview"] = json!(true);
            out["written"] = json!(false);
            out["target_version"] = json!(version);
            return Ok(out);
        }
        let mut result = self.commit(rel, &dest.path, &old, Some(expected), Change::Restored)?;
        result["preview"] = json!(false);
        result["restored_from"] = json!(version);
        Ok(result)
    }
    /// 本机恢复视图允许查看已丢失文件。MCP 的 FileHistory、FileDiff、FileRestore 仍要求文件实际存在。
    pub fn local_diff(&self, rel: &str, version: u64, offset: usize) -> Outcome<Value> {
        let p = self.validated(rel, false)?;
        self.access.permit(&p.path)?;
        if !matches!(fs::symlink_metadata(&p.path),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        {
            return self.diff(rel, version, None, offset, 5);
        }
        let raw = self
            .versions
            .0
            .lock()
            .unwrap()
            .find(&key(rel), version)?
            .bytes
            .clone();
        let mut result = compare(&raw, &[], offset, 5)?;
        result["missing"] = json!(true);
        Ok(result)
    }
    pub fn recreate(&self, rel: &str, version: u64) -> Outcome<Value> {
        let p = self.validated(rel, false)?;
        self.access.permit(&p.path)?;
        let raw = self
            .versions
            .0
            .lock()
            .unwrap()
            .find(&key(rel), version)?
            .bytes
            .clone();
        self.commit(rel, &p.path, &raw, None, Change::Created)
    }
    pub fn local_rows(&self) -> Vec<Row> {
        self.versions
            .0
            .lock()
            .unwrap()
            .entries
            .iter()
            .map(|v| Row {
                id: v.id,
                path: v.path.clone(),
                time_ms: v.time_ms,
                kind: v.change.title(),
                size: v.bytes.len(),
            })
            .collect()
    }
    fn vault_file(&self) -> String {
        format!(
            "远控MCP.版本-{}.dat",
            &hash(format!("{}|{:?}", self.base.display(), self.original).as_bytes())[..24]
        )
    }
    /// 被控端主动导出或载入。载入只构造独立的本机视图，绝不复用在远程授权中。
    pub fn export_local(&self) -> Outcome<()> {
        let book = self.versions.0.lock().unwrap();
        if book.entries.is_empty() {
            return Err("暂无可以保存的版本。".into());
        }
        crate::storage::save(&self.vault_file(), &*book)
    }
    pub fn import_local(&self) -> Outcome<Self> {
        let book: Book =
            crate::storage::load(&self.vault_file())?.ok_or("当前项目还没有保存过本机版本。")?;
        self.open_book(book)
    }
    fn open_book(&self, mut book: Book) -> Outcome<Self> {
        let error = "版本资料不完整或超出限制。";
        if book.entries.len() > COUNT || book.next >= u64::MAX / 2 || book.entries.is_empty() {
            return Err(error.into());
        }
        let mut last = book.next + 1;
        let mut used = 0;
        for entry in &mut book.entries {
            used += entry.bytes.len();
            if entry.id == 0
                || entry.id >= last
                || entry.path.len() > 3072
                || entry.bytes.len() > LIMIT
                || used > BYTES
                || entry.bytes.contains(&0)
                || std::str::from_utf8(&entry.bytes).is_err()
                || entry.path.split('/').any(|part| check(part).is_err())
            {
                return Err(error.into());
            }
            entry.digest = hash(&entry.bytes);
            last = entry.id;
        }
        Ok(Self {
            versions: Versions(Arc::new(Mutex::new(book))),
            ..self.clone()
        })
    }
}
fn line_value(s: &str, added: bool, index: usize) -> Value {
    let text = s.trim_end_matches(['\r', '\n']);
    let short: String = text.chars().take(512).collect();
    json!({
        "op":if added {"+"} else {"-"},
        "old_line":(!added).then_some(index+1),
        "new_line":added.then_some(index+1),
        "text":short, "clipped":short.len()!=text.len(), "ending":line_ending(s.as_bytes())
    })
}
/// 记录每一行的边界。行尾归入本行，兼容混合 LF、CRLF、CR 以及无结尾换行的文件。
struct Lines<'a> {
    text: &'a str,
    bounds: Vec<u32>,
}
impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let bytes = text.as_bytes();
        let mut bounds = vec![0];
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            i += 1;
            if b == b'\r' && bytes.get(i) == Some(&b'\n') {
                i += 1;
            }
            if matches!(b, b'\r' | b'\n') || i == bytes.len() {
                bounds.push(i as u32);
            }
        }
        Self { text, bounds }
    }
    fn len(&self) -> usize {
        self.bounds.len() - 1
    }
    fn line(&self, i: usize) -> &str {
        &self.text[self.bounds[i] as usize..self.bounds[i + 1] as usize]
    }
}

/// 密集换行时仅对首尾相同部分之间的整段进行替换，分页读取，不创建百万个行对象。
fn block_changes(
    before: &Lines,
    after: &Lines,
    offset: usize,
    limit: usize,
) -> (usize, usize, Vec<Value>) {
    let count = before.len().min(after.len());
    let first = (0..count)
        .take_while(|&n| before.line(n) == after.line(n))
        .count();
    let tail = (0..count - first)
        .take_while(|&n| before.line(before.len() - 1 - n) == after.line(after.len() - 1 - n))
        .count();
    let removed = before.len() - first - tail;
    let added = after.len() - first - tail;
    let rows = (offset..offset.saturating_add(limit).min(removed + added))
        .map(|index| {
            if index < removed {
                let line = first + index;
                line_value(before.line(line), false, line)
            } else {
                let line = first + index - removed;
                line_value(after.line(line), true, line)
            }
        })
        .collect();
    (added, removed, rows)
}
fn compare(a: &[u8], b: &[u8], offset: usize, limit: usize) -> Outcome<Value> {
    fn body(bytes: &[u8]) -> Outcome<&str> {
        std::str::from_utf8(bytes.strip_prefix(BOM).unwrap_or(bytes))
            .map_err(|_| "编码无效。".into())
    }
    let before = Lines::new(body(a)?);
    let after = Lines::new(body(b)?);
    let block = before.len().max(after.len()) > MAX_LINES;
    let (added, removed, lines) = if block {
        block_changes(&before, &after, offset, limit)
    } else {
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(250))
            .diff_lines(before.text, after.text);
        let mut lines = vec![];
        let (mut added, mut removed) = (0usize, 0usize);
        for c in diff.iter_all_changes() {
            let (insert, index) = match c.tag() {
                ChangeTag::Equal => continue,
                ChangeTag::Delete => {
                    removed += 1;
                    (false, c.old_index())
                }
                ChangeTag::Insert => {
                    added += 1;
                    (true, c.new_index())
                }
            };
            if added + removed > offset && lines.len() < limit {
                lines.push(line_value(c.value(), insert, index.ok_or("行号不可用。")?))
            }
        }
        (added, removed, lines)
    };
    let end = offset.saturating_add(lines.len());
    Ok(
        json!({"before_sha256":hash(a),"after_sha256":hash(b),"identical":a==b,
        "before_bom":a.starts_with(BOM),"after_bom":b.starts_with(BOM),
        "before_ending":line_ending(a),"after_ending":line_ending(b),
        "added":added,"removed":removed,"lines":lines,"block_replacement":block,
        "nextOffset":(end<added+removed).then_some(end)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_local_versions_do_not_attach_to_new_grants() {
        let dir = env::temp_dir().join(format!("versions-{}", random_u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        let w = Workspace::new(dir.clone(), true).unwrap();
        let a = w.write("测试.csv", "一,二\r\n", None).unwrap();
        let b = w
            .write("测试.csv", "一,三\r\n", a["sha256"].as_str())
            .unwrap();
        let old = a["version"].as_u64().unwrap();
        assert_eq!(w.history("测试.csv", 0, 1).unwrap()["nextOffset"], 1);
        assert_eq!(
            w.diff("测试.csv", old, b["version"].as_u64(), 1, 4)
                .unwrap()["lines"][0]["text"],
            "一,三"
        );
        assert!(w.diff("测试.csv", old, Some(900), 0, 10).is_err());
        assert!(w.restore("../测试.csv", old, "", false).is_err());
        w.export_local().unwrap();
        let next = Workspace::new(dir.clone(), true).unwrap();
        assert!(next.local_rows().is_empty());
        assert!(
            next.history("测试.csv", 0, 50).unwrap()["entries"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let local = next.import_local().unwrap();
        assert_eq!(local.local_rows().len(), 2);
        let preview = local
            .restore("测试.csv", old, b["sha256"].as_str().unwrap(), true)
            .unwrap();
        assert_eq!(preview["before_bom"], true);
        assert_eq!(preview["after_ending"], "crlf");
        fs::write(dir.join("测试.csv"), "external").unwrap();
        assert!(
            local
                .restore("测试.csv", old, b["sha256"].as_str().unwrap(), false)
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(dir.join("测试.csv")).unwrap(),
            "external"
        );
        let restored = local
            .restore("测试.csv", old, &hash(b"external"), false)
            .unwrap();
        assert_eq!(restored["written"], true);
        assert_eq!(
            fs::read_to_string(dir.join("测试.csv")).unwrap(),
            "\u{feff}一,二\r\n"
        );
        assert_eq!(local.local_rows().len(), 4);
        assert!(next.local_rows().is_empty());
        assert!(local.recreate("测试.csv", old).is_err());
        fs::remove_file(dir.join("测试.csv")).unwrap();
        assert_eq!(
            local.local_diff("测试.csv", old, 0).unwrap()["missing"],
            true
        );
        assert!(local.history("测试.csv", 0, 2).is_err());
        assert!(local.restore("测试.csv", old, &hash(b""), false).is_err());
        local.recreate("测试.csv", old).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("测试.csv")).unwrap(),
            "\u{feff}一,二\r\n"
        );
        fs::remove_file(env::current_exe().unwrap().with_file_name(w.vault_file())).unwrap();
        fs::remove_file(dir.join("测试.csv")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn count_and_size_limits() {
        let mut book = Book::default();
        for i in 1..=90 {
            book.record("history.md", i.to_string().as_bytes(), Change::Edited)
        }
        assert_eq!(book.entries.len(), 64);
        assert_eq!(book.entries.back().unwrap().id, 27);
        assert!(book.find("else.md", 80).is_err());
        for i in 1..=17 {
            book.record("large.md", &vec![i; LIMIT], Change::Edited)
        }
        assert_eq!(book.entries.len(), 16);
        assert_eq!(book.next, 107);
    }
    #[test]
    fn dense_lines_are_still_previewable_and_restorable() {
        let mixed = Lines::new("甲\r\n乙\r丙\n尾");
        assert_eq!(mixed.len(), 4);
        assert_eq!(mixed.line(0), "甲\r\n");
        assert_eq!(mixed.line(1), "乙\r");
        assert_eq!(mixed.line(3), "尾");
        assert_eq!(Lines::new("").len(), 0);
        let a = "开头\r\n".to_owned() + &"\n".repeat(MAX_LINES + 1) + "旧值\n尾";
        let b = "开头\r\n".to_owned() + &"\n".repeat(MAX_LINES + 1) + "新值\n尾";
        let r = compare(a.as_bytes(), b.as_bytes(), 0, 1).unwrap();
        assert_eq!(r["block_replacement"], true);
        assert_eq!(r["lines"][0]["old_line"], MAX_LINES + 3);
        assert_eq!(r["lines"][0]["text"], "旧值");
        assert_eq!(r["removed"], 1);
        assert_eq!(r["added"], 1);
        assert_eq!(r["nextOffset"], 1);
        let r = compare(a.as_bytes(), b.as_bytes(), 1, 1).unwrap();
        assert_eq!(r["lines"][0]["text"], "新值");
        assert!(r["nextOffset"].is_null());
        let r = compare(a.as_bytes(), b"", 0, 5).unwrap();
        assert_eq!(r["removed"], MAX_LINES + 4);
        assert_eq!(r["added"], 0);
        let r = compare(b"", b.as_bytes(), MAX_LINES + 3, 5).unwrap();
        assert_eq!(r["lines"][0]["text"], "尾");
        assert!(r["nextOffset"].is_null());
        let dir = env::temp_dir().join(format!("dense-{}", random_u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        let w = Workspace::new(dir.clone(), true).unwrap();
        let old = w.write("dense.txt", &a, None).unwrap();
        let v = old["version"].as_u64().unwrap();
        let new = w.write("dense.txt", &b, old["sha256"].as_str()).unwrap();
        let target = new["sha256"].as_str().unwrap();
        assert_eq!(
            w.restore("dense.txt", v, target, true).unwrap()["block_replacement"],
            true
        );
        assert_eq!(
            w.restore("dense.txt", v, target, false).unwrap()["sha256"],
            old["sha256"]
        );
        fs::remove_file(dir.join("dense.txt")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn diff_on_chinese_bom_newlines_and_long_lines() {
        let line = "测".repeat(780) + "\n";
        let v = compare(line.as_bytes(), "b\r\n".as_bytes(), 0, 50).unwrap();
        assert_eq!(v["lines"][0]["clipped"], true);
        assert_eq!(v["lines"][0]["text"].as_str().unwrap().chars().count(), 512);
        assert_eq!(v["lines"][1]["new_line"], 1);
        let v = compare(BOM, b"", 0, 50).unwrap();
        assert!(!v["identical"].as_bool().unwrap());
        assert_eq!(v["lines"], json!([]));
    }
}
