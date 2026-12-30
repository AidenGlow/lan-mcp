//! 有界、确定顺序的项目搜索。匹配字面量，不解释通配符或正则表达式。
use super::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 8192;
const MAX_FILES: usize = 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 16;
const MAX_DIRS: usize = 256;

#[derive(Debug, Serialize, Deserialize, Default, Copy, Clone, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Content,
    Name,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub query: String,
    pub path: Option<String>,
    #[serde(default)]
    pub mode: Mode,
    pub extension: Option<String>,
    #[serde(default)]
    pub case_sensitive: bool,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}
impl Search {
    pub fn valid(&self) -> bool {
        (1..=256).contains(&self.query.chars().count())
            && !self.query.contains(['\r', '\n', '\0'])
            && self
                .path
                .as_ref()
                .is_none_or(|v| (1..=1024).contains(&v.chars().count()))
            && self.extension.as_deref().is_none_or(|v| {
                (1..=16).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            && self.offset.unwrap_or_default() <= MAX_BYTES
            && (1..=50).contains(&self.limit.unwrap_or(20))
    }
    #[cfg(test)]
    pub fn run(&self, ws: &Workspace) -> Outcome<Value> {
        self.run_until(ws, &|| false)
    }
    pub fn run_until(&self, ws: &Workspace, cancelled: &dyn Fn() -> bool) -> Outcome<Value> {
        if !self.valid() {
            return Err("搜索条件无效。".into());
        }
        let start = relative_name(self.path.as_deref().unwrap_or("."));
        let mut walk = Walk {
            spec: self,
            ws,
            cancelled,
            deadline: Instant::now() + Duration::from_secs(3),
            needle: if self.case_sensitive {
                self.query.clone()
            } else {
                self.query.to_lowercase()
            },
            matches: vec![],
            found: 0,
            files: 0,
            dirs: 0,
            entries: 0,
            bytes: 0,
            skipped: 0,
            incomplete: false,
            more: false,
        };
        walk.dir(start, 0)?;
        if cancelled() {
            return Err("项目搜索已停止。".into());
        }
        let next = walk
            .more
            .then(|| self.offset.unwrap_or_default() + walk.matches.len());
        Ok(
            json!({"matches":walk.matches,"nextOffset":next,"scannedFiles":walk.files,
            "skipped":walk.skipped,"incomplete":walk.incomplete,
            "hint":walk.incomplete.then_some("达到本次搜索上限，请指定更小的子目录或扩展名。")}),
        )
    }
}

struct Walk<'a> {
    spec: &'a Search,
    ws: &'a Workspace,
    cancelled: &'a dyn Fn() -> bool,
    needle: String,
    deadline: Instant,
    matches: Vec<Value>,
    found: usize,
    dirs: usize,
    entries: usize,
    files: usize,
    bytes: usize,
    skipped: usize,
    incomplete: bool,
    more: bool,
}
impl Walk<'_> {
    fn done(&mut self) -> bool {
        self.incomplete |= Instant::now() >= self.deadline || (self.cancelled)();
        self.incomplete || self.more
    }
    fn test(&mut self, rel: &str, text: &str, line: Option<(usize, usize)>) {
        let lower;
        let hay = if self.spec.case_sensitive {
            text
        } else {
            lower = text.to_lowercase();
            &lower
        };
        let Some(index) = hay.find(&self.needle) else {
            return;
        };
        self.found += 1;
        if self.found <= self.spec.offset.unwrap_or_default() {
            return;
        }
        if self.matches.len() >= self.spec.limit.unwrap_or(20) {
            self.more = true;
            return;
        }
        let mut result = json!({"path":rel});
        if let Some((number, offset)) = line {
            // FileRead 按 Unicode 标量分页。大小写转换可能把一个原字符展开成多个字符。
            let column = if self.spec.case_sensitive || text.is_ascii() {
                hay[..index].chars().count()
            } else {
                let mut consumed = 0;
                text.chars()
                    .take_while(|ch| {
                        consumed += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
                        consumed <= index
                    })
                    .count()
            };
            let start = column.saturating_sub(80);
            let mut iter = text.chars().skip(start);
            let excerpt: String = iter.by_ref().take(360).collect();
            result["line"] = json!(number);
            result["column"] = json!(column + 1);
            result["readOffset"] = json!(offset + start);
            result["text"] = json!(excerpt);
            result["clipped"] = json!(start != 0 || iter.next().is_some());
        }
        self.matches.push(result);
    }
    fn dir(&mut self, rel: &str, depth: usize) -> Outcome<()> {
        self.dirs += 1;
        if self.dirs > MAX_DIRS || depth > MAX_DEPTH {
            self.incomplete = true;
            return Ok(());
        }
        let dir = self.ws.validated(rel, true)?;
        let mut entries = vec![];
        for item in fs::read_dir(&dir.path).map_err(|_| "目录不可读。")? {
            self.entries += 1;
            if self.entries > MAX_ENTRIES || self.done() {
                self.incomplete = true;
                return Ok(());
            }
            let Ok(item) = item else {
                self.skipped += 1;
                continue;
            };
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if check(&name).is_err() {
                continue;
            }
            let Ok(kind) = item.file_type() else {
                self.skipped += 1;
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    "node_modules" | "target" | "__pycache__" | "vendor"
                ) {
                    continue;
                }
            } else if !kind.is_file()
                || !readable(&item.path())
                || self
                    .spec
                    .extension
                    .as_ref()
                    .is_some_and(|ext| !extension(&item.path()).eq_ignore_ascii_case(ext))
            {
                continue;
            }
            entries.push((name, kind.is_dir()));
        }
        entries.sort_unstable();
        for (name, is_dir) in entries {
            if self.done() {
                break;
            }
            let path = if rel == "." {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if path.chars().count() > 1024 {
                self.skipped += 1;
                continue;
            }
            if is_dir {
                if self.dir(&path, depth + 1).is_err() {
                    self.skipped += 1
                }
                continue;
            }
            if self.files >= MAX_FILES {
                self.incomplete = true;
                break;
            }
            let full = dir.path.join(&name);
            if self.spec.mode == Mode::Name {
                if pin(&full, false, false).is_ok() {
                    self.files += 1;
                    self.test(&path, &name, None);
                } else {
                    self.skipped += 1
                }
                continue;
            }
            let Ok(raw) = read_text(&full) else {
                self.skipped += 1;
                continue;
            };
            self.bytes += raw.len();
            if self.bytes > MAX_BYTES {
                self.incomplete = true;
                break;
            }
            self.files += 1;
            let body = std::str::from_utf8(raw.strip_prefix(BOM).unwrap_or(&raw))
                .map_err(|_| "编码无效。")?;
            let mut offset = 0;
            for (n, full_line) in body.split_inclusive('\n').enumerate() {
                if self.more || (n % 256 == 0 && self.done()) {
                    break;
                }
                let line = full_line.strip_suffix('\n').unwrap_or(full_line);
                let line = line.strip_suffix('\r').unwrap_or(line);
                self.test(&path, line, Some((n + 1, offset)));
                offset += full_line.chars().count();
            }
        }
        Ok(())
    }
}
