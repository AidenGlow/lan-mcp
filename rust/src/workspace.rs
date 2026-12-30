//! 本机自选目录内的 UTF-8 文件。三个授权分别控制文档、项目源码与只读 PowerShell 检查。
#[path = "workspace/index.rs"]
pub mod index;
#[path = "workspace/search.rs"]
pub mod search;
#[path = "workspace/versions.rs"]
pub mod versions;
use crate::common::{publish, random_u64, wide};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf},
};
use versions::{Change, Versions};
use windows_sys::Win32::{Storage::FileSystem::*, System::WindowsProgramming::DRIVE_FIXED};

const LIMIT: usize = 1024 * 1024;
pub const DOCS: &[&str] = &["txt", "md", "csv", "tsv", "rst", "log"];
pub const SOURCE: &[&str] = &[
    "rs", "py", "pyi", "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "cs", "java", "kt", "go", "js",
    "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte", "css", "scss", "html", "sql", "m", "jl",
    "dart", "swift", "lua", "rb", "zig",
];
const READ_ONLY: &[&str] = &[
    "json", "jsonc", "yaml", "yml", "toml", "ini", "xml", "ps1", "psm1", "psd1", "sh", "bat",
    "cmd", "gradle", "csproj", "props", "targets", "lock", "cmake",
];
#[derive(Default, Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    pub documents: bool,
    pub sources: bool,
    pub powershell: bool,
}
const BOM: &[u8] = b"\xef\xbb\xbf";
fn relative_name(mut rel: &str) -> &str {
    while let Some(rest) = rel.strip_prefix("./").or_else(|| rel.strip_prefix(".\\")) {
        if rest.is_empty() {
            return ".";
        }
        rel = rest;
    }
    rel
}
type Outcome<T> = Result<T, String>;
fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
fn line_ending(raw: &[u8]) -> &'static str {
    let lf = raw.iter().filter(|b| **b == b'\n').count();
    let cr = raw.iter().filter(|b| **b == b'\r').count();
    match (lf, cr) {
        (0, 0) => "none",
        (0, _) => "cr",
        (_, 0) => "lf",
        (l, r) if l == r && raw.windows(2).filter(|w| *w == b"\r\n").count() == l => "crlf",
        _ => "mixed",
    }
}
fn preview_block(body: &str, start: usize, old: &str, new: &str) -> Value {
    let prefix = body[..start].rsplit('\n').next().unwrap_or_default();
    let suffix = body[start + old.len()..]
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default();
    let left = prefix
        .chars()
        .rev()
        .take(96)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    let right = suffix.chars().take(96).collect::<String>();
    let snippet = |value: &str| {
        let center = value.chars().take(640).collect::<String>();
        let ends = center.len() == value.len();
        json!({"text":format!("{left}{center}{}",if ends{right.as_str()}else{""}),
            "clipped":left.len()!=prefix.len() || !ends || right.len()!=suffix.len()})
    };
    json!({"before":snippet(old),"after":snippet(new)})
}
fn extension(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn readable(p: &Path) -> bool {
    let ext = extension(p);
    [DOCS, SOURCE, READ_ONLY]
        .iter()
        .any(|list| list.contains(&ext.as_str()))
}
pub fn is_source(p: &Path) -> bool {
    SOURCE.contains(&extension(p).as_str())
}
impl Access {
    fn permit(self, p: &Path) -> Outcome<()> {
        let name = p
            .file_name()
            .ok_or("文件名无效。")?
            .to_string_lossy()
            .to_ascii_lowercase();
        if self.documents && DOCS.contains(&extension(p).as_str()) && name.matches('.').count() == 1
        {
            return Ok(());
        }
        if self.sources && is_source(p) {
            if matches!(
                name.as_str(),
                "build.rs"
                    | "setup.py"
                    | "conftest.py"
                    | "sitecustomize.py"
                    | "usercustomize.py"
                    | "gulpfile.js"
                    | "gruntfile.js"
                    | "autorun.lua"
            ) || name.contains(".config.")
                || name.contains("..")
            {
                return Err("构建入口、自动加载文件或含歧义的名称不可写。".into());
            }
            return Ok(());
        }
        Err("该文件类型不在本次写入授权内，请先查看 CommandList。".into())
    }
}
fn check(part: &str) -> Outcome<()> {
    let s = part.to_lowercase();
    let stem = s.split('.').next().unwrap_or("").trim_end();
    let device = matches!(stem, "aux" | "nul" | "con" | "prn" | "conin$" | "conout$")
        || (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.chars().count() == 4
            && stem.chars().last().is_some_and(|c| c.is_numeric());
    if s.is_empty()
        || part.encode_utf16().count() > 255
        || s.starts_with(['.', '$', ' '])
        || s.ends_with(['.', ' '])
        || s.contains(['/', '\\', ':', '~', '*', '?', '"', '<', '>', '|'])
        || s.chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        || device
        || matches!(
            s.as_str(),
            "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "appdata"
                | "system volume information"
                | "startup"
                | "启动"
                | "agents.md"
                | "authorized_keys"
                | "known_hosts"
        )
        || [
            "password",
            "secret",
            "credential",
            "token",
            "private_key",
            "id_rsa",
            "id_ed25519",
            "api_key",
            "apikey",
            "密码",
            "密钥",
        ]
        .iter()
        .any(|v| s.contains(v))
    {
        return Err("路径包含受限名称或非法字符。".into());
    }
    Ok(())
}

fn info(f: &File) -> Outcome<BY_HANDLE_FILE_INFORMATION> {
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: 持有打开的 File 直到读取返回，i 是有效的输出缓冲区。
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0
        || i.dwFileAttributes
            & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT)
            != 0
        || (i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 && i.nNumberOfLinks != 1)
    {
        return Err("仅支持本地普通文件，不接受链接、隐藏或系统项目。".into());
    }
    Ok(i)
}
fn pin(p: &Path, dir: bool, read: bool) -> Outcome<File> {
    let mut opts = OpenOptions::new();
    opts.share_mode(FILE_SHARE_READ).custom_flags(
        FILE_FLAG_OPEN_REPARSE_POINT | if dir { FILE_FLAG_BACKUP_SEMANTICS } else { 0 },
    );
    if read {
        opts.read(true);
    } else {
        opts.access_mode(FILE_READ_ATTRIBUTES);
    }
    let f = opts
        .open(p)
        .map_err(|_| "路径不可用，文件不存在或被占用。")?;
    let i = info(&f)?;
    if (i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != dir {
        return Err("文件或目录类型不符。".into());
    }
    Ok(f)
}
fn identity(f: &File) -> Outcome<(u32, u32, u32)> {
    let i = info(f)?;
    Ok((i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow))
}
fn read_text(p: &Path) -> Outcome<Vec<u8>> {
    if !readable(p) {
        return Err("请指定支持的文本格式。".into());
    }
    let f = pin(p, false, true)?;
    if f.metadata().map_err(|_| "文件信息不可读。")?.len() > LIMIT as u64 {
        return Err("文件超过 1 MiB。".into());
    }
    let mut raw = Vec::new();
    f.take((LIMIT + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| "读取失败。")?;
    if raw.len() > LIMIT || raw.contains(&0) || std::str::from_utf8(&raw).is_err() {
        return Err("需要 1 MiB 以内的 UTF-8 文本。".into());
    }
    Ok(raw)
}
fn write_text(access: Access, path: &Path, raw: &[u8], expected: Option<&str>) -> Outcome<Value> {
    access.permit(path)?;
    if raw.len() > LIMIT || raw.contains(&0) {
        return Err("文档超过 1 MiB 或含空字符。".into());
    }
    let tmp = path.with_file_name(format!(
        ".mcp-{:016x}.tmp",
        random_u64().map_err(|_| "无法新建文件。")?
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&tmp)
        .map_err(|_| "无法写入此目录。")?;
    let result = f.write_all(raw).and_then(|_| f.sync_all());
    drop(f);
    let done = (|| -> Outcome<Value> {
        result.map_err(|_| "写入未完成。")?;
        if let Some(expected) = expected
            && hash(&read_text(path)?) != expected
        {
            return Err("原文件已变动，请先重新读取。".into());
        }
        publish(&tmp, path, expected.is_some())
            .map_err(|_| "文件已存在、正在被使用或没有权限。")?;
        Ok(json!({"bytes":raw.len(),"sha256":hash(raw)}))
    })();
    if done.is_err() {
        let _ = fs::remove_file(tmp);
    }
    done
}

#[derive(Clone, Debug)]
pub struct Workspace {
    base: PathBuf,
    pub access: Access,
    original: (u32, u32, u32),
    versions: Versions,
}
struct Pinned {
    path: PathBuf,
    _guards: Vec<File>,
}
impl Workspace {
    pub fn new(base: PathBuf, writable: bool) -> Outcome<Self> {
        Self::with_access(
            base,
            Access {
                documents: writable,
                ..Access::default()
            },
        )
    }
    pub fn with_access(base: PathBuf, access: Access) -> Outcome<Self> {
        let path = base.to_str().ok_or("目录路径无效。")?;
        let bytes = path.as_bytes();
        if bytes.len() < 4
            || !bytes[0].is_ascii_alphabetic()
            || &bytes[1..3] != b":\\"
            || path[3..].split('\\').any(|c| check(c).is_err())
        {
            return Err("请选择本机专用子目录，不可选择整盘、系统或隐藏目录。".into());
        }
        let drive = wide(&path[..3]);
        // SAFETY: drive 是以 NUL 结尾的本地驱动器根目录。
        if unsafe { GetDriveTypeW(drive.as_ptr()) } != DRIVE_FIXED {
            return Err("仅支持本机固定磁盘。".into());
        }
        let normalized = PathBuf::from(path.to_lowercase());
        for key in [
            "USERPROFILE",
            "SystemRoot",
            "ProgramData",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "LOCALAPPDATA",
            "APPDATA",
        ] {
            if let Some(p) = env::var_os(key) {
                let p = PathBuf::from(p.to_string_lossy().to_lowercase());
                if p.starts_with(&normalized) || (key != "USERPROFILE" && normalized.starts_with(p))
                {
                    return Err("禁止共享系统目录或个人主目录。".into());
                }
            }
        }
        if let Ok(exe) = env::current_exe()
            && PathBuf::from(exe.to_string_lossy().to_lowercase()).starts_with(&normalized)
        {
            return Err("请将程序放在共享目录以外。".into());
        }
        let mut ws = Self {
            base,
            access,
            original: (0, 0, 0),
            versions: Versions::default(),
        };
        ws.original = ws.lock_root()?.1;
        Ok(ws)
    }
    fn lock_root(&self) -> Outcome<(Vec<File>, (u32, u32, u32))> {
        let mut path = PathBuf::new();
        let mut guards = Vec::new();
        for c in self.base.components() {
            path.push(c);
            if matches!(c, Component::Normal(_)) {
                guards.push(pin(&path, true, false)?);
            }
        }
        let id = identity(guards.last().ok_or("无效的共享根目录。")?)?;
        Ok((guards, id))
    }
    fn validated(&self, relative: &str, directory: bool) -> Outcome<Pinned> {
        let relative = relative_name(relative);
        let (mut guards, id) = self.lock_root()?;
        if self.original != id {
            return Err("共享目录已更换，请重新授权。".into());
        }
        let mut path = self.base.clone();
        if !(relative == "." && directory) {
            if relative.len() > 3072 {
                return Err("相对路径过长。".into());
            }
            let mut parts = relative.split(['\\', '/']).peekable();
            while let Some(name) = parts.next() {
                check(name)?;
                path.push(name);
                if directory || parts.peek().is_some() {
                    guards.push(pin(&path, true, false)?);
                }
                if guards.len() > 128 {
                    return Err("目录嵌套过深。".into());
                }
            }
        }
        Ok(Pinned {
            path,
            _guards: guards,
        })
    }
    pub fn list(&self, rel: &str, offset: usize, limit: usize) -> Outcome<Value> {
        let dir = self.validated(rel, true)?;
        let mut items = Vec::new();
        for entry in fs::read_dir(&dir.path)
            .map_err(|_| "目录不可读。")?
            .flatten()
        {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if check(&name).is_err() {
                continue;
            }
            let Ok(t) = entry.file_type() else { continue };
            if t.is_symlink() || (!t.is_dir() && !readable(&entry.path())) {
                continue;
            }
            let Ok(f) = pin(&entry.path(), t.is_dir(), false) else {
                continue;
            };
            let v = if t.is_dir() {
                json!({"type":"directory","name":name})
            } else {
                json!({"type":"file","name":name,"bytes":f.metadata().map(|m|m.len()).unwrap_or(0),
                    "writable":self.access.permit(&entry.path()).is_ok()})
            };
            items.push((name.to_lowercase(), v));
            if items.len() > 8192 {
                return Err("单层项目过多，请选择更具体的目录。".into());
            }
        }
        items.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let end = offset.saturating_add(limit);
        let more = (end < items.len()).then_some(end);
        let entries: Vec<_> = items
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(_, v)| v)
            .collect();
        Ok(json!({"entries":entries,"nextOffset":more}))
    }
    pub fn contents(&self, rel: &str) -> Outcome<Vec<u8>> {
        let path = self.validated(rel, false)?;
        read_text(&path.path)
    }
    fn inspect(&self, rel: &str) -> Outcome<Value> {
        let rel = relative_name(rel);
        let dest = self.validated(rel, rel == ".")?;
        let obj = match pin(&dest.path, true, false) {
            Ok(dir) => dir,
            Err(_) if readable(&dest.path) => pin(&dest.path, false, false)?,
            Err(_) => return Err("文件不可用或类型未开放。".into()),
        };
        let meta = obj.metadata().map_err(|_| "无法查询文件信息。")?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis());
        let mut result =
            json!({"type":if meta.is_dir(){"directory"}else{"file"},"modified_unix_ms":modified});
        if meta.is_file() {
            result["bytes"] = json!(meta.len());
            result["extension"] = json!(extension(&dest.path));
            result["within_limit"] = json!(meta.len() <= LIMIT as u64);
            result["read_only_attribute"] = json!(meta.permissions().readonly());
            result["writable"] = json!(self.access.permit(&dest.path).is_ok());
        } else {
            result["can_create"] = json!(self.access.documents || self.access.sources);
        }
        Ok(result)
    }
    pub fn read(&self, rel: &str, offset: usize, limit: usize) -> Outcome<Value> {
        let raw = self.contents(rel)?;
        let text =
            std::str::from_utf8(raw.strip_prefix(BOM).unwrap_or(&raw)).map_err(|_| "编码无效。")?;
        let length = text.chars().count();
        let end = offset.saturating_add(limit);
        let piece: String = text.chars().skip(offset).take(limit).collect();
        Ok(
            json!({"text":piece,"sha256":hash(&raw),"characters":length,"nextOffset":(end<length).then_some(end),
                "bom":raw.starts_with(BOM),"line_ending":line_ending(&raw),
                "writable":self.access.permit(Path::new(rel)).is_ok()}),
        )
    }
    fn can_write(&self) -> Outcome<()> {
        if self.access.documents || self.access.sources {
            Ok(())
        } else {
            Err("被控端仅授权读取。".into())
        }
    }
    pub fn write(&self, rel: &str, text: &str, expected: Option<&str>) -> Outcome<Value> {
        self.can_write()?;
        let dest = self.validated(rel, false)?;
        self.access.permit(&dest.path)?;
        let mut raw = vec![];
        let original = expected.map(|_| read_text(&dest.path)).transpose()?;
        if original.as_ref().is_some_and(|v| v.starts_with(BOM))
            || (original.is_none() && extension(&dest.path) == "csv")
        {
            raw.extend_from_slice(BOM);
        }
        let bytes = text.as_bytes();
        let bytes = if raw.is_empty() {
            bytes
        } else {
            bytes.strip_prefix(BOM).unwrap_or(bytes)
        };
        raw.extend_from_slice(bytes);
        self.commit(
            rel,
            &dest.path,
            &raw,
            expected,
            if expected.is_some() {
                Change::Replaced
            } else {
                Change::Created
            },
        )
    }
    /// 每个编辑只允许精确匹配一个片段。使用原字节的摘要，避免逐页读取后误覆盖整个源文件。
    pub fn edit(
        &self,
        rel: &str,
        old: &str,
        new: &str,
        expected: &str,
        preview: bool,
    ) -> Outcome<Value> {
        self.can_write()?;
        let dest = self.validated(rel, false)?;
        self.access.permit(&dest.path)?;
        let raw = read_text(&dest.path)?;
        if hash(&raw) != expected {
            return Err("原文件已变动，请先重新读取。".into());
        }
        if old.is_empty() || new.contains('\0') {
            return Err("请提供非空原文，替换内容不能含空字符。".into());
        }
        let prefix = if raw.starts_with(BOM) { BOM.len() } else { 0 };
        let body = std::str::from_utf8(&raw[prefix..]).map_err(|_| "编码无效。")?;
        let start = body.find(old).ok_or("没有精确匹配，请核对空白和换行。")?;
        if body.rfind(old) != Some(start) {
            return Err("片段出现多次，请增加上下文再试。".into());
        }
        let line = body[..start].bytes().filter(|b| *b == b'\n').count() + 1;
        let at = prefix + start;
        let size = raw
            .len()
            .checked_sub(old.len())
            .and_then(|n| n.checked_add(new.len()))
            .filter(|n| *n <= LIMIT)
            .ok_or("编辑后超过 1 MiB。")?;
        let mut edited = Vec::with_capacity(size);
        edited.extend_from_slice(&raw[..at]);
        edited.extend_from_slice(new.as_bytes());
        edited.extend_from_slice(&raw[at + old.len()..]);
        let changed = raw != edited;
        let saved = if changed && !preview {
            Some(self.commit(rel, &dest.path, &edited, Some(expected), Change::Edited)?)
        } else {
            None
        };
        let mut result = json!({"preview":preview,"changed":changed,"written":changed && !preview,
            "line":line, "old_bytes":old.len(), "new_bytes":new.len(),"bytes":size,
            "previous_sha256":expected,"sha256":hash(&edited)});
        if let Some(saved) = saved {
            result["version"] = saved["version"].clone();
        }
        if preview {
            result["context"] = preview_block(body, start, old, new)
        }
        Ok(result)
    }
    pub fn manage(&self, rel: &str, action: &str, to: Option<&str>) -> Outcome<Value> {
        if action == "info" && to.is_none() {
            return self.inspect(rel);
        }
        self.can_write()?;
        let src = self.validated(rel, false)?;
        if action == "mkdir" && to.is_none() {
            fs::create_dir(&src.path).map_err(|_| "无法新建子目录。")?;
        } else {
            let to = to.ok_or("缺少目标文件路径。")?;
            let dst = self.validated(to, false)?;
            self.access.permit(&src.path)?;
            self.access.permit(&dst.path)?;
            if extension(&src.path) != extension(&dst.path) {
                return Err("必须保留扩展名。".into());
            }
            let data = read_text(&src.path)?;
            match action {
                "copy" => return self.commit(to, &dst.path, &data, None, Change::Copied),
                "move" => return self.moved(rel, to, &src.path, &dst.path, &data),
                _ => return Err("仅支持 info、mkdir、copy 或 move。".into()),
            }
        }
        Ok(json!({"ok":true}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Sample(PathBuf);
    impl Sample {
        fn new() -> Self {
            let dir = env::temp_dir().join(format!("doc-{:016x}", random_u64().unwrap()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Sample {
        fn drop(&mut self) {
            if self.0.parent() == Some(env::temp_dir().as_path())
                && self
                    .0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("doc-")
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }
    #[test]
    fn file_info_respects_scope_and_uses_no_body() {
        let sample = Sample::new();
        let ws = Workspace::new(sample.0.clone(), false).unwrap();
        fs::create_dir(sample.0.join("src")).unwrap();
        fs::write(sample.0.join("src/demo.py"), "示例").unwrap();
        fs::write(sample.0.join("src/blocked.exe"), "示例").unwrap();
        let info = |p: &str| ws.manage(p, "info", None);
        assert_eq!(info("./").unwrap()["type"], "directory");
        assert_eq!(info("src").unwrap()["can_create"], false);
        let data = info(r".\src\demo.py").unwrap();
        assert_eq!(data["extension"], "py");
        assert_eq!(data["bytes"], 6);
        assert_eq!(data["writable"], false);
        assert!(data["modified_unix_ms"].is_number() && !data.to_string().contains("示例"));
        for path in [
            "./../src",
            "src/blocked.exe",
            "./C:/",
            "..\\",
            "/.",
            "src/..",
            "src/demo.py:stream",
        ] {
            assert!(info(path).is_err(), "{path}");
        }
        assert_eq!(ws.read("./src/demo.py", 0, 3).unwrap()["text"], "示例");
    }
    #[test]
    fn source_grants_independent_and_constrained() {
        let sample = Sample::new();
        let ws = Workspace::with_access(
            sample.0.clone(),
            Access {
                sources: true,
                ..Default::default()
            },
        )
        .unwrap();
        let docs = Workspace::new(sample.0.clone(), true).unwrap();
        let ro = Workspace::new(sample.0.clone(), false).unwrap();
        let path = "组件/显示.test.tsx";
        ws.manage("组件", "mkdir", None).unwrap();
        let first = ws.write(path, "const x = '数据'\r\n", None).unwrap();
        let sha = first["sha256"].as_str().unwrap();
        assert_eq!(ws.read(path, 0, 2).unwrap()["writable"], true);
        assert_eq!(docs.read(path, 0, 2).unwrap()["writable"], false);
        for limited in [&docs, &ro] {
            assert!(limited.write("index.ts", "x", None).is_err());
            assert!(limited.write(path, "x", Some(sha)).is_err());
            assert!(limited.edit(path, "数据", "新", sha, false).is_err());
            assert!(limited.manage(path, "copy", Some("copy.tsx")).is_err());
            assert!(limited.manage(path, "move", Some("other.tsx")).is_err());
        }
        for denied in [
            "readme.md",
            "a.exe",
            "b.cmd",
            "c.ps1",
            "../d.rs",
            "a.py:ads",
            "x.bat.txt",
            "build.rs",
            "Setup.py",
            "vite.config.ts",
            ".git/hooks/commit.py",
            "foo.json",
            "AGENTS.md",
            "package.json",
        ] {
            assert!(ws.write(denied, "no", None).is_err(), "{denied}");
        }
        ws.manage(path, "copy", Some("copy.tsx")).unwrap();
        assert!(ws.manage(path, "move", Some("copy.tsx")).is_err());
        assert!(ws.manage(path, "move", Some("rename.ts")).is_err());
        ws.manage("copy.tsx", "move", Some("rename.tsx")).unwrap();
        assert!(!sample.0.join("copy.tsx").exists());
        assert_eq!(
            fs::read_to_string(sample.0.join("rename.tsx")).unwrap(),
            "const x = '数据'\r\n"
        );
        let all = Workspace::with_access(
            sample.0.clone(),
            Access {
                documents: true,
                sources: true,
                powershell: true,
            },
        )
        .unwrap();
        all.write("表格.csv", "项目,数量\r\n示例,1", None).unwrap();
        assert!(
            fs::read(sample.0.join("表格.csv"))
                .unwrap()
                .starts_with(BOM)
        );
        all.write("main.rs", "fn main() {}", None).unwrap();
    }

    #[test]
    fn precise_edits_preserve_bytes_preview_and_conflicts() {
        let sample = Sample::new();
        let ws = Workspace::with_access(
            sample.0.clone(),
            Access {
                sources: true,
                ..Default::default()
            },
        )
        .unwrap();
        let p = "代码.py";
        let text = "\u{feff}# 值\r\nn = 2\r\nprint(n)\r\n# aaa\r\n";
        let orig = ws.write(p, text, None).unwrap();
        let sha = orig["sha256"].as_str().unwrap();
        for old in ["", "n", "aa", "n = 2\n", "absent"] {
            assert!(ws.edit(p, old, "x", sha, false).is_err(), "{old}");
        }
        assert!(ws.edit(p, "2", "a\0b", sha, false).is_err());
        assert!(ws.edit(p, "2", &"A".repeat(LIMIT), sha, false).is_err());
        let dry = ws.edit(p, "n = 2", "n = 3", sha, true).unwrap();
        assert_eq!(dry["line"], 2);
        assert_eq!(dry["written"], false);
        assert_eq!(dry["context"]["before"]["text"], "n = 2");
        assert_eq!(dry["context"]["after"]["text"], "n = 3");
        assert_eq!(ws.read(p, 0, 5).unwrap()["line_ending"], "crlf");
        assert_eq!(fs::read_to_string(sample.0.join(p)).unwrap(), text);
        let result = ws.edit(p, "n = 2", "n = 3", sha, false).unwrap();
        assert_eq!(result["sha256"], dry["sha256"]);
        assert_eq!(result["written"], true);
        assert_eq!(
            fs::read_to_string(sample.0.join(p)).unwrap(),
            text.replace('2', "3")
        );
        assert!(ws.edit(p, "n = 3", "n = 4", sha, false).is_err());
        assert!(ws.write(p, "old", Some(sha)).is_err());
        assert_eq!(fs::read_dir(&sample.0).unwrap().count(), 1);
        fs::write(sample.0.join(p), "外部内容\n").unwrap();
        assert!(
            ws.edit(
                p,
                "外部内容",
                "覆盖",
                dry["sha256"].as_str().unwrap(),
                false
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(sample.0.join(p)).unwrap(), "外部内容\n");
    }

    #[test]
    fn unicode_offsets_and_bounded_preview() {
        use search::Search;
        let sample = Sample::new();
        let ws = Workspace::new(sample.0.clone(), true).unwrap();
        let prefix = format!("{}İ", "界🌿".repeat(99));
        let text = format!("\u{feff}前文\r\n{prefix}foo() // 一条注释\r\n");
        let sha = ws.write("sample.txt", &text, None).unwrap();
        let search = Search {
            query: "Foo".into(),
            ..Default::default()
        };
        let found = search.run(&ws).unwrap();
        let hit = &found["matches"][0];
        assert_eq!(hit["column"], prefix.chars().count() + 1);
        assert_eq!(hit["line"], 2);
        let page = ws
            .read(
                "sample.txt",
                hit["readOffset"].as_u64().unwrap() as usize,
                hit["text"].as_str().unwrap().chars().count(),
            )
            .unwrap();
        assert_eq!(page["text"], hit["text"]);
        assert!(search.run_until(&ws, &|| true).is_err());
        let edit = ws
            .edit(
                "sample.txt",
                "foo()",
                "test()",
                sha["sha256"].as_str().unwrap(),
                true,
            )
            .unwrap();
        assert_eq!(edit["context"]["before"]["clipped"], true);
        assert!(
            edit["context"]["after"]["text"]
                .as_str()
                .unwrap()
                .ends_with("test() // 一条注释")
        );
        assert_eq!(
            fs::read_to_string(sample.0.join("sample.txt")).unwrap(),
            text
        );
    }

    #[test]
    fn project_search_literal_paging_scoped() {
        use search::{Mode, Search};
        let sample = Sample::new();
        let ws = Workspace::new(sample.0.clone(), false).unwrap();
        let dir = sample.0.join("项目");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("1.ts"), "\u{feff}第一行\r\nFoo.*\r\nfoo.*\n").unwrap();
        fs::write(dir.join("a.py"), "foo.*\n").unwrap();
        for name in ["b.jpg", ".hidden.ts", "mySecret.ts"] {
            fs::write(dir.join(name), "foo.*\n").unwrap();
        }
        fs::write(dir.join("broken.ts"), [0xfe, 0xfe]).unwrap();
        fs::create_dir(dir.join("node_modules")).unwrap();
        fs::write(dir.join("node_modules/n.ts"), "foo.*\n").unwrap();
        fs::write(dir.join("original.ts"), "foo.*\n").unwrap();
        fs::hard_link(dir.join("original.ts"), dir.join("link.ts")).unwrap();
        let mut search = Search {
            query: "Foo.*".into(),
            limit: Some(2),
            ..Default::default()
        };
        let first = search.run(&ws).unwrap();
        assert_eq!(first["nextOffset"], 2, "{first}");
        assert_eq!(first["matches"][0]["path"], "项目/1.ts");
        assert_eq!(first["matches"][0]["line"], 2);
        search.offset = Some(2);
        let next = search.run(&ws).unwrap();
        assert_eq!(next["matches"].as_array().unwrap().len(), 1, "{next}");
        assert_eq!(next["matches"][0]["path"], "项目/a.py");
        assert_eq!(next["nextOffset"], Value::Null);
        search.offset = None;
        search.extension = Some("ts".into());
        search.case_sensitive = true;
        assert_eq!(
            search.run(&ws).unwrap()["matches"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        search.mode = Mode::Name;
        search.query = "1.".into();
        assert_eq!(
            search.run(&ws).unwrap()["matches"][0],
            json!({"path":"项目/1.ts"})
        );
        search.path = Some("../".into());
        assert!(search.run(&ws).is_err());
    }
    #[test]
    fn names_and_escape() {
        for p in [
            "",
            "..",
            "C:",
            "con",
            "LPT1.txt",
            "foo.",
            "bar ",
            ".ssh",
            "foo:bar",
            "a/b",
            "passwords",
            "AGENTS.md",
            "a\\b",
            "seCret.md",
        ] {
            assert!(check(p).is_err(), "{p}");
        }
        assert!(Workspace::new(PathBuf::from(r"C:\"), false).is_err());
        let sample = Sample::new();
        let ws = Workspace::new(sample.0.clone(), true).unwrap();
        for s in [
            "../x.txt",
            "x.exe",
            "x.cmd.txt",
            "x.md:ads",
            "a\\\\b.txt",
            "c:/x.md",
            "nul.txt",
            "/x.md",
        ] {
            assert!(ws.write(s, "test", None).is_err(), "{s}");
        }
        assert!(ws.write("a.txt", "x\0", None).is_err());
        assert!(ws.write("a.txt", &"a".repeat(LIMIT + 1), None).is_err());
    }
    #[test]
    fn nested_read_and_write() {
        let sample = Sample::new();
        let ws = Workspace::new(sample.0.clone(), true).unwrap();
        ws.manage("子目录", "mkdir", None).unwrap();
        let path = "子目录/记录.md";
        ws.write(path, "\u{feff}中文内容", None).unwrap();
        let obj = ws.read(path, 1, 2).unwrap();
        assert_eq!(obj["text"], "文内");
        assert_eq!(obj["nextOffset"], 3);
        assert!(ws.write(path, "不可覆盖", None).is_err());
        assert!(ws.write(path, "不可覆盖", Some(&"0".repeat(64))).is_err());
        ws.write(path, "内容二", obj["sha256"].as_str()).unwrap();
        assert!(fs::read(sample.0.join(path)).unwrap().starts_with(BOM));
        ws.manage(path, "copy", Some("副本.md")).unwrap();
        assert!(ws.manage(path, "move", Some("副本.md")).is_err());
        ws.manage("副本.md", "move", Some("移动.md")).unwrap();
        assert_eq!(ws.list(".", 0, 1).unwrap()["nextOffset"], 1);
        let ro = Workspace::new(sample.0.clone(), false).unwrap();
        assert!(ro.manage("x", "mkdir", None).is_err());
        assert!(ro.write("new.md", "a", None).is_err());
    }
    #[test]
    fn hardlinks_are_not_shared() {
        let sample = Sample::new();
        let ws = Workspace::new(sample.0.clone(), true).unwrap();
        let old = sample.0.join("原文.txt");
        let other = sample.0.join("副本.txt");
        fs::write(&old, "不可通过硬链接访问").unwrap();
        fs::hard_link(&old, &other).unwrap();
        assert!(ws.read("副本.txt", 0, 20).is_err());
        assert!(ws.write("原文.txt", "拒绝", Some("")).is_err());
        assert!(
            ws.list(".", 0, 10).unwrap()["entries"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(fs::read_to_string(old).unwrap(), "不可通过硬链接访问");
    }
    #[test]
    fn refuse_swapped_root() {
        let sample = Sample::new();
        fs::create_dir(sample.0.join("old")).unwrap();
        let ws = Workspace::new(sample.0.join("old"), true).unwrap();
        fs::rename(sample.0.join("old"), sample.0.join("saved")).unwrap();
        fs::create_dir(sample.0.join("old")).unwrap();
        assert!(ws.write("x.txt", "x", None).is_err());
    }
}
