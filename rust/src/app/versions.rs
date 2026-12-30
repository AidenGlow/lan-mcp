//! 被控端可以查看和恢复项目记录。只有点保存时才写入本地加密版本文件。
use super::*;
use crate::workspace::versions::Row;
use serde_json::Value;
use ui::{ACTIVE, BODY, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, SOFTBUTTON, WARNING};

const ROWS: usize = 4;
const OPEN: i32 = 260;
const PREV: i32 = 265;
const NEXT: i32 = 266;
const SAVE: i32 = 267;
const LOAD: i32 = 268;
const APPLY: i32 = 269;
const LIST: i32 = 270;
const UP: i32 = 271;
const DOWN: i32 = 272;
const REFRESH_V: i32 = 273;

pub(super) struct View {
    data: Workspace,
    rows: Vec<Row>,
    page: usize,
    diff: Option<(usize, Value, usize)>,
    active: bool,
    loaded: bool,
    hint: String,
}
fn summary(path: &str, limit: usize) -> String {
    if path.chars().count() <= limit {
        return path.to_owned();
    }
    let tail = path
        .chars()
        .rev()
        .take(limit - 1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    format!("…{tail}")
}
fn short_time(ms: u64) -> String {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    let ticks = ms.saturating_mul(10_000).saturating_add(116444736000000000);
    let value = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: 栈上结构在转换期间有效。空时区指针使用本机设置。
    if unsafe {
        FileTimeToSystemTime(&value, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
    } {
        format!(
            "{:02}/{:02}  {:02}:{:02}:{:02}",
            local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
        )
    } else {
        "时间未知".into()
    }
}

impl View {
    pub fn new(data: Workspace, active: bool) -> Self {
        let rows = data.local_rows();
        Self {
            data,
            rows,
            page: 0,
            diff: None,
            active,
            loaded: false,
            hint: "仅保留最近 64 个版本，合计最多 16 MiB。点「保存」可在退出后重新载入。".into(),
        }
    }
    fn refresh(&mut self) {
        self.rows = self.data.local_rows();
        self.diff = None;
        self.page = 0;
    }
    fn preview(&mut self, i: usize, offset: usize) -> Result<(), String> {
        let r = self.rows.get(i).ok_or("找不到这一版。")?;
        let comparison = self.data.local_diff(&r.path, r.id, offset)?;
        if let Some((old, previous, _)) = &self.diff
            && *old == i
            && (previous["after_sha256"] != comparison["after_sha256"]
                || previous["missing"] != comparison["missing"])
        {
            self.diff = None;
            return Err("文件发生了变化，请重新选择版本。".into());
        }
        self.diff = Some((i, comparison, offset));
        Ok(())
    }
    pub fn draw(&self, w: &mut Window) {
        w.titlebar();
        w.button(
            ui::BACK,
            if self.active {
                "返回会话"
            } else {
                "返回共享页"
            },
            [297, 23, 138, 36],
            ACTIVE,
            I::Left,
        );
        if let Some((i, diff, offset)) = &self.diff {
            let row = &self.rows[*i];
            w.label(PAGE_TITLE, "版本对比", [70, 110, 240, 38], Hero, NORMAL);
            w.button(LIST, "版本列表", [525, 108, 137, 38], SOFTBUTTON, I::Left);
            w.label(
                STATUS,
                &format!("#{}  ·  {}", row.id, summary(&row.path, 29)),
                [71, 149, 591, 36],
                Small,
                ui::STATUS,
            );
            w.card([70, 190, 592, 248], false);
            let missing = diff["missing"] == true;
            let title = if missing {
                "文件已不存在，可用此版本重建".into()
            } else if diff["identical"] == true {
                "与当前文件内容相同".into()
            } else if diff["block_replacement"] == true {
                format!(
                    "整段对比 · 选定版本 → 当前文件   − {} 行   + {} 行",
                    diff["removed"], diff["added"]
                )
            } else {
                format!(
                    "选定版本 → 当前文件     − {} 行     + {} 行",
                    diff["removed"], diff["added"]
                )
            };
            w.label(0, &title, [93, 199, 547, 31], SmallBold, BODY);
            w.rule(94, 233, 542);
            let lines = diff["lines"].as_array().unwrap();
            if lines.is_empty() {
                let message = if missing {
                    "这是一个空文件。"
                } else if diff["identical"] == true {
                    "没有需要恢复的更改。"
                } else {
                    "正文相同，文件编码标记存在差异。"
                };
                w.centered(0, message, [90, 303, 552, 36], Text, NOTE)
            }
            for (n, line) in lines.iter().enumerate() {
                let y = 237 + 38 * n as i32;
                let added = line["op"] == "+";
                let prefix = if added { "+" } else { "−" };
                let number = if added {
                    &line["new_line"]
                } else {
                    &line["old_line"]
                };
                w.label(
                    0,
                    &format!("{prefix} {number}"),
                    [94, y, 84, 32],
                    SmallBold,
                    if added { GOOD } else { WARNING },
                );
                let mut value = line["text"].as_str().unwrap_or("").replace('\t', "  ");
                if line["clipped"] == true {
                    value.push('…')
                }
                if value.trim().is_empty() {
                    value = "（空白行）".into()
                }
                let ending = match line["ending"].as_str() {
                    Some("crlf") => "CRLF",
                    Some("lf") => "LF",
                    Some("cr") => "CR",
                    Some("none") => "无换行",
                    _ => "混合",
                };
                w.label(0, &value, [182, y, 374, 32], Small, ui::PATH);
                w.centered(0, ending, [563, y, 76, 32], Small, NOTE);
            }
            let pages = (diff["removed"].as_u64().unwrap_or_default()
                + diff["added"].as_u64().unwrap_or_default())
            .div_ceil(5)
            .max(1);
            w.button(UP, "上一页", [70, 458, 107, 44], SOFTBUTTON, I::Left);
            w.centered(
                0,
                &format!("{} / {pages}", offset / 5 + 1),
                [181, 458, 118, 44],
                Small,
                BODY,
            );
            w.button(DOWN, "下一页", [302, 458, 107, 44], SOFTBUTTON, I::Right);
            w.enabled(UP, *offset > 0);
            w.enabled(DOWN, diff["nextOffset"].is_u64());
            w.button(
                APPLY,
                if missing {
                    "重建文件"
                } else {
                    "恢复选定版本"
                },
                [424, 457, 238, 46],
                MAIN,
                I::History,
            );
            w.enabled(APPLY, missing || diff["identical"] != true);
            return;
        }
        w.label(PAGE_TITLE, "文件版本", [70, 110, 259, 38], Hero, NORMAL);
        w.button(
            REFRESH_V,
            "刷新",
            [557, 109, 105, 37],
            SOFTBUTTON,
            I::Refresh,
        );
        w.label(STATUS, &self.hint, [71, 149, 591, 36], Small, ui::STATUS);
        w.card([70, 193, 592, 240], false);
        if self.rows.is_empty() {
            w.icon(I::History, 366, 250, 36, GOOD);
            w.centered(0, "还没有版本记录", [88, 285, 556, 37], Heading, NORMAL);
            w.centered(
                0,
                "通过协作工具保存文件后，修改前后的版本会出现在这里。",
                [88, 334, 556, 41],
                Text,
                NOTE,
            );
        }
        for (i, row) in self
            .rows
            .iter()
            .skip(self.page * ROWS)
            .take(ROWS)
            .enumerate()
        {
            let y = 205 + 55 * i as i32;
            w.label(
                0,
                &format!("#{}   {}", row.id, summary(&row.path, 19)),
                [94, y, 367, 24],
                SmallBold,
                BODY,
            );
            w.label(
                0,
                &format!(
                    "{}   ·   {}   ·   {} B",
                    short_time(row.time_ms),
                    row.kind,
                    row.size
                ),
                [94, y + 24, 380, 23],
                Small,
                NOTE,
            );
            w.button(
                OPEN + i as i32,
                "对比与恢复",
                [485, y + 4, 152, 37],
                SOFTBUTTON,
                I::Right,
            );
            if i < 3 {
                w.rule(94, y + 50, 544)
            }
        }
        let pages = self.rows.len().div_ceil(ROWS).max(1);
        w.button(PREV, "上一页", [70, 458, 101, 44], SOFTBUTTON, I::Left);
        w.centered(
            0,
            &format!("{} / {pages}", self.page + 1),
            [176, 458, 73, 44],
            SmallBold,
            BODY,
        );
        w.button(NEXT, "下一页", [255, 458, 101, 44], SOFTBUTTON, I::Right);
        w.enabled(PREV, self.page > 0);
        w.enabled(NEXT, self.page + 1 < pages);
        w.button(LOAD, "载入", [376, 457, 129, 46], SOFTBUTTON, I::Folder);
        w.enabled(LOAD, !self.active);
        w.button(SAVE, "保存", [519, 457, 143, 46], MAIN, I::Check);
        w.enabled(SAVE, !self.rows.is_empty());
    }
}

impl App {
    pub(super) fn versions_action(&mut self, id: i32) -> Result<bool, String> {
        if id == VERSIONS && matches!(self.page, Page::Host | Page::Sharing) {
            let data = match self.version_space.clone() {
                Some(ws) => ws,
                None => {
                    let path = self.folder.clone().ok_or("请先选择文件夹。")?;
                    Workspace::with_access(
                        path,
                        Access {
                            documents: true,
                            sources: true,
                            powershell: false,
                        },
                    )?
                }
            };
            self.panel = Some(Panel::Versions(View::new(data, self.page == Page::Sharing)));
            self.draw();
            self.w.focus(ui::BACK);
            return Ok(true);
        }
        let Some(Panel::Versions(v)) = self.panel.as_mut() else {
            return Ok(false);
        };
        match id {
            PREV if v.page > 0 => v.page -= 1,
            NEXT if (v.page + 1) * ROWS < v.rows.len() => v.page += 1,
            LIST => v.diff = None,
            REFRESH_V => v.refresh(),
            SAVE => {
                if !self.w.confirm("在本机保存版本","将当前项目的历史文件内容用 Windows 用户密钥加密，保存到 EXE 旁。此操作会替换之前为本项目保存的记录。是否继续？"){return Ok(true)}
                v.data.export_local()?;
                v.hint =
                    "已加密保存到 EXE 旁。以后在同一台电脑、同一账号下选择原项目并载入。".into();
            }
            LOAD if !v.active => {
                if !v.rows.is_empty() && !self.w.confirm("载入旧记录","载入的记录只在本机使用。将替换当前显示的版本列表，未保存的记录可能丢失。是否继续？"){return Ok(true)}
                let path = self.folder.clone().ok_or("请先选择原项目。")?;
                let local = Workspace::with_access(
                    path,
                    Access {
                        documents: true,
                        sources: true,
                        powershell: false,
                    },
                )?;
                v.data = local.import_local()?;
                v.loaded = true;
                v.hint = "已载入本机版本，不会把旧内容分享给下一次连接。".into();
                self.version_space = Some(v.data.clone());
                v.refresh();
            }
            x if (OPEN..OPEN + ROWS as i32).contains(&x) => {
                v.preview(v.page * ROWS + (x - OPEN) as usize, 0)?
            }
            UP | DOWN => {
                if let Some((index, _, offset)) = &v.diff {
                    let (index, offset) = (*index, *offset);
                    if let Err(e) = v.preview(
                        index,
                        if id == UP {
                            offset.saturating_sub(5)
                        } else {
                            offset + 5
                        },
                    ) {
                        self.draw();
                        return Err(e);
                    }
                }
            }
            APPLY => {
                let Some((index, diff, _)) = &v.diff else {
                    return Ok(true);
                };
                let missing = diff["missing"] == true;
                if !missing && diff["identical"] == true {
                    return Ok(true);
                }
                let row = &v.rows[*index];
                let want = diff["after_sha256"].as_str().ok_or("请重新预览。")?;
                let msg = if missing {
                    format!(
                        "按第 {} 版在原路径重建文件？\n\n{}\n\n不会覆盖已有文件。",
                        row.id, row.path
                    )
                } else {
                    format!(
                        "将以下文件完整恢复到第 {} 版？\n\n{}\n\n当前内容会作为新版本保留。若文件在预览后被修改，恢复将停止。",
                        row.id, row.path
                    )
                };
                if !self.w.confirm("恢复文件版本", &msg) {
                    return Ok(true);
                }
                if missing {
                    v.data.recreate(&row.path, row.id)?;
                } else {
                    v.data.restore(&row.path, row.id, want, false)?;
                }
                v.hint = if v.loaded {
                    "已恢复。点「保存」可以更新本机加密记录。"
                } else {
                    "已恢复选定版本。修改前的内容可在列表中找回。"
                }
                .into();
                v.refresh();
            }
            _ => return Ok(false),
        }
        self.draw();
        Ok(true)
    }
}
