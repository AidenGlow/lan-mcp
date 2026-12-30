//! 候选列表始终留在本机。返回丢弃草稿，应用选择后才替换共享范围。
use super::*;
use crate::desktop::{self, Selection, Target, WINDOW_LIMIT};
use ui::{ACTIVE, BODY, DANGER, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, SOFTBUTTON};

const PICK: i32 = 241;
const SAVE: i32 = 244;
const CLEAR: i32 = 245;
const PREV: i32 = 246;
const NEXT: i32 = 247;
const REMOVE_TARGET: i32 = 248;
const ROWS: usize = 3;
pub(super) struct Picker {
    items: Vec<Target>,
    page: usize,
    selected: Vec<Target>,
    had_selection: bool,
}
impl Picker {
    #[cfg(test)]
    pub fn sample() -> Self {
        Self {
            items: vec![
                Target::sample("msedge.exe", "窗口协作试用页 · 远控 MCP"),
                Target::sample("notepad.exe", "测试记录.txt"),
                Target::sample("viewer.exe", "样机预览"),
                Target::sample("editor.exe", "示例项目"),
            ],
            page: 0,
            selected: vec![],
            had_selection: false,
        }
    }
    fn position(&self, t: &Target) -> Option<usize> {
        self.selected.iter().position(|s| s.same_window(t))
    }
    fn toggle(&mut self, index: usize) -> Result<(), String> {
        let Some(t) = self.items.get(index) else {
            return Ok(());
        };
        if let Some(i) = self.position(t) {
            self.selected.remove(i);
        } else {
            if self.selected.len() >= WINDOW_LIMIT {
                return Err("一次最多选择 6 个窗口，请先取消其中一个。".into());
            }
            let mut item = t.clone();
            item.allow_interaction(item.supports_inspection())?;
            self.selected.push(item);
        }
        Ok(())
    }
    pub fn draw(&self, w: &mut Window) {
        w.titlebar();
        w.button(ui::BACK, "返回共享页", [297, 23, 138, 36], ACTIVE, I::Left);
        w.label(PAGE_TITLE, "选择共享窗口", [70, 110, 325, 38], Hero, NORMAL);
        w.button(
            WINDOWS,
            "刷新窗口",
            [528, 109, 134, 37],
            SOFTBUTTON,
            I::Refresh,
        );
        let n = self.selected.len();
        let hint = if n == 0 {
            "可以跨页多选。只想打开计算器或记事本，点下方「仅启动应用」。".to_owned()
        } else {
            format!("已选 {n} / {WINDOW_LIMIT} 个窗口。序号按选择顺序排列，配对时统一勾选权限。")
        };
        w.label(STATUS, &hint, [71, 149, 591, 36], Small, ui::STATUS);
        w.card([70, 193, 592, 240], false);
        if self.items.is_empty() {
            w.icon(I::Monitor, 366, 229, 30, GOOD);
            w.centered(0, "暂无可选窗口", [88, 254, 556, 37], Heading, NORMAL);
            w.centered(
                0,
                "打开普通应用后刷新，或选择仅启动应用。",
                [88, 298, 556, 48],
                Text,
                NOTE,
            );
        }
        for (i, t) in self
            .items
            .iter()
            .skip(self.page * ROWS)
            .take(ROWS)
            .enumerate()
        {
            let y = 205 + 55 * i as i32;
            let index = self.position(t);
            let label = match index {
                Some(k) => format!("已选  {}", k + 1),
                None => "选择".into(),
            };
            w.icon(I::Monitor, 105, y + 21, 19, GOOD);
            w.label(0, &t.label(), [127, y + 1, 371, 41], Small, ui::PATH);
            w.button(
                PICK + i as i32,
                &label,
                [515, y + 4, 123, 37],
                if index.is_some() { MAIN } else { SOFTBUTTON },
                if index.is_some() { I::Check } else { I::Plus },
            );
            w.enabled(PICK + i as i32, index.is_some() || n < WINDOW_LIMIT);
            if i + 1 < ROWS {
                w.rule(94, y + 50, 544)
            }
        }
        w.rule(94, 373, 544);
        w.icon(I::Shield, 105, 401, 19, GOOD);
        w.label(
            0,
            "只发送已选应用名和编号。新开的窗口不会自动加入。",
            [127, 379, 378, 43],
            Small,
            BODY,
        );
        w.button(CLEAR, "清空选择", [516, 383, 121, 36], SOFTBUTTON, I::Close);
        w.enabled(CLEAR, n > 0);
        let pages = self.items.len().div_ceil(ROWS).max(1);
        w.button(PREV, "上页", [70, 458, 81, 44], SOFTBUTTON, I::Left);
        w.centered(
            0,
            &format!("{} / {pages}", self.page + 1),
            [151, 458, 72, 44],
            SmallBold,
            BODY,
        );
        w.button(NEXT, "下页", [223, 458, 81, 44], SOFTBUTTON, I::Right);
        w.enabled(PREV, self.page > 0);
        w.enabled(NEXT, self.page + 1 < pages);
        w.button(
            REMOVE_TARGET,
            "取消共享",
            [316, 458, 130, 44],
            DANGER,
            I::Close,
        );
        w.enabled(REMOVE_TARGET, self.had_selection);
        let save = if n == 0 {
            "仅启动应用".into()
        } else {
            format!("使用这 {n} 个窗口")
        };
        w.button(SAVE, &save, [458, 457, 204, 46], MAIN, I::Check);
    }
}
impl App {
    pub(super) fn window_action(&mut self, id: i32) -> Result<bool, String> {
        if self.page == Page::Host && id == WINDOWS {
            let items = desktop::choices();
            let mut selected = match &self.panel {
                Some(Panel::Windows(p)) => p.selected.clone(),
                _ => self
                    .window
                    .as_ref()
                    .map_or_else(Vec::new, |selection| selection.items().to_vec()),
            };
            selected.retain(|t| items.iter().any(|found| t.same_window(found)));
            self.panel = Some(Panel::Windows(Picker {
                items,
                page: 0,
                selected,
                had_selection: self.window.is_some(),
            }));
            self.draw();
            self.w.focus(ui::BACK);
            return Ok(true);
        }
        let Some(Panel::Windows(p)) = self.panel.as_mut() else {
            return Ok(false);
        };
        match id {
            PREV if p.page > 0 => p.page -= 1,
            NEXT if (p.page + 1) * ROWS < p.items.len() => p.page += 1,
            CLEAR => p.selected.clear(),
            REMOVE_TARGET => {
                self.window = None;
                self.status("已取消应用共享。", false);
                self.close_panel();
                return Ok(true);
            }
            SAVE => {
                let selection = Selection::new(p.selected.clone())?;
                selection.validate()?;
                let count = selection.items().len();
                self.window = Some(selection);
                self.status(
                    if count == 0 {
                        "只允许配对时勾选的系统应用启动，不授权窗口。".into()
                    } else {
                        format!("已选 {count} 个窗口。连接时勾选权限，只对这些窗口生效。")
                    },
                    false,
                );
                self.close_panel();
                return Ok(true);
            }
            key if (PICK..PICK + ROWS as i32).contains(&key) => {
                p.toggle(p.page * ROWS + (key - PICK) as usize)?;
            }
            _ => return Ok(false),
        }
        self.draw();
        self.w.focus(id);
        Ok(true)
    }
}
