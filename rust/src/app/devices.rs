//! 设备簿只保存用户选定的地址和本地备注。不会复用配对码、身份、授权或 SSH 参数。
use super::*;
use crate::storage;
use serde::{Deserialize, Serialize};
use ui::{ACTIVE, BODY, DANGER, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, QUIET, SOFTBUTTON};
const FILE: &str = "远控MCP.设备.dat";
const MAX: usize = 32;
const PER: usize = 4;
const PICK: i32 = 210;
const EDIT: i32 = 220;
const PREV: i32 = 225;
const NEXT: i32 = 226;
const SAVE: i32 = 227;
const DELETE: i32 = 228;
const NAME: i32 = 229;
const BACK_LIST: i32 = 230;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    ip: Ipv4Addr,
    name: String,
}
#[derive(Default)]
pub(super) struct Book {
    saved: Vec<Saved>,
    recent: Vec<Ipv4Addr>,
    invalid: bool,
}
impl Book {
    #[cfg(test)]
    pub fn sample() -> Self {
        Self {
            saved: vec![
                Saved {
                    ip: Ipv4Addr::new(192, 168, 1, 31),
                    name: "开发电脑".into(),
                },
                Saved {
                    ip: Ipv4Addr::new(192, 168, 1, 32),
                    name: "测试笔记本".into(),
                },
            ],
            ..Self::default()
        }
    }
    pub fn open() -> Self {
        match storage::load::<Vec<Saved>>(FILE) {
            Ok(None) => Self::default(),
            Ok(Some(data))
                if data.len() <= MAX
                    && data.iter().enumerate().all(|(i, entry)| {
                        entry.ip.is_private()
                            && valid_name(&entry.name)
                            && data[..i].iter().all(|v| v.ip != entry.ip)
                    }) =>
            {
                Self {
                    saved: data,
                    ..Self::default()
                }
            }
            _ => Self {
                invalid: true,
                ..Self::default()
            },
        }
    }
    pub fn remember(&mut self, ip: Ipv4Addr) {
        if !ip.is_private() {
            return;
        }
        self.recent.retain(|r| *r != ip);
        self.recent.insert(0, ip);
        self.recent.truncate(8);
    }
    pub fn known(&self, ip: Ipv4Addr) -> bool {
        self.recent.contains(&ip) || self.saved.iter().any(|v| v.ip == ip)
    }
    fn update(&mut self, ip: Ipv4Addr, name: Option<String>) -> Result<(), String> {
        if self.invalid {
            return Err("设备资料不可读，已保留原文件。".into());
        }
        let mut next = self.saved.clone();
        next.retain(|s| s.ip != ip);
        if let Some(name) = name {
            let name = name.trim().to_string();
            if !ip.is_private() || !valid_name(&name) {
                return Err("请填写 1 至 16 个普通字符作为备注。".into());
            }
            if next.len() >= MAX {
                return Err("最多保存 32 台设备，请先移除一条记录。".into());
            }
            next.insert(0, Saved { ip, name });
        } else if next.len() == self.saved.len() {
            self.recent.retain(|v| *v != ip);
            return Ok(());
        }
        storage::save(FILE, &next)?;
        if next.iter().all(|v| v.ip != ip) {
            self.recent.retain(|v| *v != ip)
        }
        self.saved = next;
        Ok(())
    }
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 16
        && name.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(c, '_' | '-' | ' ' | '·' | '.' | '(' | ')' | '（' | '）')
        })
}
struct Device {
    ip: Ipv4Addr,
    alias: Option<String>,
    detected: bool,
    recent: bool,
}
pub(super) struct Browser {
    items: Vec<Device>,
    page: usize,
    edit: Option<(usize, String)>,
    hint: String,
}
impl Browser {
    fn new(app: &App) -> Self {
        let mut items: Vec<Device> = vec![];
        let found = app
            .found
            .iter()
            .filter_map(|s| s.parse::<Ipv4Addr>().ok())
            .collect::<Vec<_>>();
        let manual = app.target.trim().parse::<Ipv4Addr>().ok();
        for ip in manual
            .into_iter()
            .chain(found.iter().copied())
            .chain(app.devices.recent.iter().copied())
            .chain(app.devices.saved.iter().map(|s| s.ip))
        {
            if !discovery::valid_peer(ip, &app.ips) || items.iter().any(|d| d.ip == ip) {
                continue;
            }
            items.push(Device {
                ip,
                alias: app
                    .devices
                    .saved
                    .iter()
                    .find(|e| e.ip == ip)
                    .map(|e| e.name.clone()),
                detected: found.contains(&ip),
                recent: app.devices.recent.contains(&ip),
            });
        }
        let hint = if app.devices.invalid {
            "无法读取设备资料。仍可手动配对，原文件不会被覆盖。"
        } else if app.scan_error {
            "局域网发现暂不可用。仍可使用最近的地址重新配对。"
        } else {
            "每次连接都要新的四位码。「未发现」仅表示没有收到等待配对的公告。"
        };
        Self {
            items,
            page: 0,
            edit: None,
            hint: hint.into(),
        }
    }
    pub fn update_presence(&mut self, found: &[String], w: &Window) {
        for (index, item) in self.items.iter_mut().enumerate() {
            item.detected = found.contains(&item.ip.to_string());
            if self.edit.is_none() && index / PER == self.page {
                let id = 234 + (index % PER) as i32;
                w.set(
                    id,
                    if item.detected {
                        "待配对"
                    } else {
                        "未发现"
                    },
                );
                w.tone(id, if item.detected { GOOD } else { NOTE });
            }
        }
        if self.edit.is_none()
            && found
                .iter()
                .any(|ip| !self.items.iter().any(|d| d.ip.to_string() == *ip))
        {
            w.set(STATUS, "发现新的待配对设备。点「刷新列表」查看。")
        }
    }
    pub fn capture(&mut self, w: &Window) {
        if let Some((_, draft)) = self.edit.as_mut()
            && w.has(NAME)
        {
            *draft = w.get(NAME)
        }
    }
    pub fn draw(&self, w: &mut Window) {
        w.titlebar();
        w.button(ui::BACK, "返回配对页", [297, 23, 138, 36], ACTIVE, I::Left);
        w.label(PAGE_TITLE, "设备管理", [70, 110, 310, 38], Hero, NORMAL);
        if let Some((i, draft)) = &self.edit {
            let d = &self.items[*i];
            w.label(
                STATUS,
                "仅保存 IP 和备注。设备簿用当前 Windows 用户加密，存放在 EXE 旁。",
                [71, 149, 591, 36],
                Small,
                ui::STATUS,
            );
            w.card([70, 193, 592, 240], false);
            w.icon(I::Monitor, 112, 241, 26, GOOD);
            w.label(0, &d.ip.to_string(), [140, 218, 365, 41], Heading, NORMAL);
            w.label(0, "设备备注", [104, 276, 420, 27], SmallBold, BODY);
            w.edit(NAME, draft, [104, 310, 523, 42], 16, false, "例如  开发机");
            w.label(
                0,
                "仅在本机显示，不保存配对码、账号或授权。",
                [104, 367, 526, 36],
                Small,
                NOTE,
            );
            w.button(
                BACK_LIST,
                "返回列表",
                [70, 457, 157, 46],
                SOFTBUTTON,
                I::Left,
            );
            if d.alias.is_some() || d.recent {
                w.button(DELETE, "移除记录", [239, 457, 157, 46], DANGER, I::Close);
            }
            w.button(SAVE, "保存到本机", [408, 457, 254, 46], MAIN, I::Check);
            return;
        }
        w.label(STATUS, &self.hint, [71, 149, 591, 36], Small, ui::STATUS);
        w.button(
            DEVICES,
            "刷新列表",
            [527, 109, 135, 37],
            SOFTBUTTON,
            I::Refresh,
        );
        w.card([70, 193, 592, 240], false);
        if self.items.is_empty() {
            w.icon(I::Wifi, 366, 249, 34, GOOD);
            w.centered(0, "暂无可选设备", [88, 282, 556, 38], Heading, NORMAL);
            w.centered(
                0,
                "可先在配对页填入 IP，或让另一台电脑开始共享。",
                [88, 334, 556, 43],
                Text,
                NOTE,
            );
        }
        for (i, d) in self
            .items
            .iter()
            .skip(self.page * PER)
            .take(PER)
            .enumerate()
        {
            let n = i as i32;
            let y = 205 + n * 55;
            let full = d.alias.as_deref().unwrap_or(if d.recent {
                "最近连接"
            } else if d.detected {
                "局域网设备"
            } else {
                "手动地址"
            });
            let mut alias = full.chars().take(12).collect::<String>();
            if alias.len() < full.len() {
                alias.push('…')
            }
            w.label(0, &alias, [94, y, 222, 24], SmallBold, BODY);
            w.label(0, &d.ip.to_string(), [94, y + 24, 222, 23], Small, NOTE);
            w.centered(
                234 + n,
                if d.detected { "待配对" } else { "未发现" },
                [323, y + 4, 77, 37],
                SmallBold,
                if d.detected { GOOD } else { NOTE },
            );
            w.button(
                EDIT + n,
                if d.alias.is_some() {
                    "管理"
                } else {
                    "备注"
                },
                [409, y + 4, 78, 37],
                QUIET,
                I::Pen,
            );
            w.button(
                PICK + n,
                if d.recent {
                    "重新配对"
                } else {
                    "选择设备"
                },
                [498, y + 4, 140, 37],
                SOFTBUTTON,
                I::Right,
            );
            if i < 3 {
                w.rule(94, y + 50, 544)
            }
        }
        let pages = self.items.len().div_ceil(PER).max(1);
        w.button(PREV, "上一页", [70, 458, 107, 44], SOFTBUTTON, I::Left);
        w.centered(
            0,
            &format!("{} / {pages}", self.page + 1),
            [182, 458, 85, 44],
            SmallBold,
            BODY,
        );
        w.button(NEXT, "下一页", [271, 458, 107, 44], SOFTBUTTON, I::Right);
        w.enabled(PREV, self.page > 0);
        w.enabled(NEXT, (self.page + 1) < pages);
        w.button(
            RETURN_FORM,
            "返回配对页",
            [425, 457, 237, 46],
            MAIN,
            I::Arrow,
        );
    }
}

impl App {
    pub(super) fn device_action(&mut self, id: i32) -> Result<bool, String> {
        if self.page != Page::Client {
            return Ok(false);
        }
        if id == DEVICES {
            self.panel = Some(Panel::Devices(Browser::new(self)));
            self.draw();
            self.w.focus(ui::BACK);
            return Ok(true);
        }
        let Some(Panel::Devices(v)) = self.panel.as_mut() else {
            return Ok(false);
        };
        match id {
            PREV if v.page > 0 => v.page -= 1,
            NEXT if (v.page + 1) * PER < v.items.len() => v.page += 1,
            BACK_LIST => v.edit = None,
            x if (PICK..PICK + PER as i32).contains(&x) => {
                let Some(d) = v.items.get(v.page * PER + (x - PICK) as usize) else {
                    return Ok(true);
                };
                self.target = d.ip.to_string();
                self.code.clear();
                self.user.clear();
                self.port = "22".into();
                self.precheck = false;
                self.panel = None;
                self.status = "请填写对方这次显示的四位码并核对指纹。".into();
                self.problem = false;
                self.draw();
                self.w.focus(PIN);
                return Ok(true);
            }
            x if (EDIT..EDIT + PER as i32).contains(&x) => {
                let i = v.page * PER + (x - EDIT) as usize;
                let Some(d) = v.items.get(i) else {
                    return Ok(true);
                };
                v.edit = Some((
                    i,
                    d.alias
                        .clone()
                        .unwrap_or_else(|| format!("电脑 {}", d.ip.octets()[3])),
                ));
                self.draw();
                self.w.focus(NAME);
                return Ok(true);
            }
            SAVE | DELETE => {
                let Some((i, draft)) = &v.edit else {
                    return Ok(true);
                };
                let ip = v.items[*i].ip;
                if id == DELETE
                    && !self.w.confirm(
                        "移除设备记录",
                        "移除本机保存的地址和备注？仍在广播的设备还会出现在列表中。",
                    )
                {
                    return Ok(true);
                }
                self.devices
                    .update(ip, (id == SAVE).then(|| draft.clone()))?;
                if id == DELETE && self.target == ip.to_string() {
                    self.target.clear();
                    self.code.clear()
                }
                self.panel = Some(Panel::Devices(Browser::new(self)));
            }
            _ => return Ok(false),
        }
        self.draw();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_recents() {
        for bad in [
            "",
            "     ",
            "abc\n123",
            "a\u{202e}x",
            "<test>",
            "12345678901234567",
        ] {
            assert!(!valid_name(bad))
        }
        assert!(valid_name("办公机 · 02"));
        let mut book = Book::default();
        for i in 1..=10 {
            book.remember(Ipv4Addr::new(192, 168, 3, i))
        }
        book.remember(Ipv4Addr::LOCALHOST);
        book.remember(Ipv4Addr::new(192, 168, 3, 7));
        assert_eq!(book.recent.len(), 8);
        assert_eq!(book.recent[0].octets()[3], 7);
        assert!(!book.known(Ipv4Addr::new(192, 168, 3, 2)));
        assert!(book.saved.is_empty())
    }
}
