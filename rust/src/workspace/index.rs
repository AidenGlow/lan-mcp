//! 只读项目统计。输出汇总和进度，不启动项目中的任何程序。
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub path: Option<String>,
}

impl Index {
    pub fn valid(&self) -> bool {
        self.path
            .as_ref()
            .is_none_or(|s| (1..=1024).contains(&s.chars().count()))
    }
    pub fn run(
        &self,
        ws: &Workspace,
        cancel: &dyn Fn() -> bool,
        report: &dyn Fn(String),
    ) -> Outcome<Value> {
        let start = self.path.as_deref().map(relative_name).unwrap_or(".");
        ws.validated(start, true)?;
        let mut todo = vec![(start.to_owned(), 0usize)];
        let mut groups: BTreeMap<String, [usize; 3]> = BTreeMap::new();
        let (mut files, mut bytes, mut lines, mut skipped, mut dirs, mut seen) =
            (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut incomplete = false;
        let mut next = Instant::now();
        'walk: while let Some((rel, depth)) = todo.pop() {
            if dirs >= 2048 || Instant::now() > deadline {
                incomplete = true;
                break;
            }
            if cancel() {
                return Err("项目统计已停止。".into());
            }
            let Ok(folder) = ws.validated(&rel, true) else {
                skipped += 1;
                continue;
            };
            let Ok(list) = fs::read_dir(&folder.path) else {
                skipped += 1;
                continue;
            };
            dirs += 1;
            for item in list {
                if cancel() {
                    return Err("项目统计已停止。".into());
                }
                seen += 1;
                if seen > 65536
                    || files >= 16384
                    || bytes >= 256 * LIMIT
                    || Instant::now() > deadline
                {
                    incomplete = true;
                    break 'walk;
                }
                if Instant::now() >= next {
                    report(format!("已统计 {files} 个文件、{lines} 行"));
                    next = Instant::now() + Duration::from_millis(750);
                }
                let Ok(item) = item else {
                    skipped += 1;
                    continue;
                };
                let Ok(name) = item.file_name().into_string() else {
                    skipped += 1;
                    continue;
                };
                if check(&name).is_err() {
                    continue;
                }
                let Ok(ty) = item.file_type() else {
                    skipped += 1;
                    continue;
                };
                if ty.is_symlink() {
                    continue;
                }
                if ty.is_dir() {
                    if matches!(
                        name.to_ascii_lowercase().as_str(),
                        "target" | "node_modules" | "vendor" | "__pycache__"
                    ) {
                        continue;
                    }
                    let path = if rel == "." {
                        name
                    } else {
                        format!("{rel}/{name}")
                    };
                    if depth >= 32 || path.chars().count() > 1024 || todo.len() >= 2048 {
                        incomplete = true;
                        continue;
                    }
                    todo.push((path, depth + 1));
                    continue;
                }
                if !ty.is_file() || !readable(&item.path()) {
                    continue;
                }
                let Ok(raw) = read_text(&item.path()) else {
                    skipped += 1;
                    continue;
                };
                if bytes + raw.len() > 256 * LIMIT {
                    incomplete = true;
                    break 'walk;
                }
                let text = std::str::from_utf8(raw.strip_prefix(BOM).unwrap_or(&raw))
                    .map_err(|_| "文本不可读。")?;
                let count = text.lines().count();
                files += 1;
                bytes += raw.len();
                lines += count;
                let stats = groups.entry(extension(&item.path())).or_default();
                stats[0] += 1;
                stats[1] += raw.len();
                stats[2] += count;
            }
        }
        report(format!(
            "合计 {files} 个文件、{lines} 行，跳过 {skipped} 项"
        ));
        let ext=groups.into_iter().map(|(extension,[files,bytes,lines])|json!({ "extension":extension,"files":files,"bytes":bytes,"lines":lines })).collect::<Vec<_>>();
        Ok(
            json!({"files":files,"directories":dirs,"bytes":bytes,"lines":lines,"incomplete":incomplete,"skipped":skipped,"by_extension":ext}),
        )
    }
}
