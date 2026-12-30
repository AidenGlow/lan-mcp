//! 项目授权只在本次配对生效。编辑中的开关保持独立，Esc 返回时丢弃草稿。
use super::*;
use ui::{ACTIVE, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, PATH, SOFTBUTTON, WARNING};

pub(super) struct Settings {
    folder: PathBuf,
    draft: Access,
    available: bool,
}
impl Settings {
    #[cfg(test)]
    pub(super) fn simulate_missing(&mut self) {
        self.available = false;
        self.draft.powershell = false;
    }
    pub(super) fn capture(&mut self, w: &Window) {
        self.draft = Access {
            documents: w.checked(WRITE),
            sources: w.checked(SOURCE),
            powershell: self.available && w.checked(POWERSHELL),
        };
    }
    pub(super) fn scope(&self) -> &'static str {
        match self.draft {
            Access {
                documents: true,
                sources: true,
                powershell: true,
            } => "文档与源码读写和检查",
            Access {
                documents: true,
                sources: true,
                ..
            } => "文档和源码读写",
            Access {
                documents: true,
                powershell: true,
                ..
            } => "文档读写和检查",
            Access {
                sources: true,
                powershell: true,
                ..
            } => "源码读写和检查",
            Access {
                documents: true, ..
            } => "文档读写",
            Access { sources: true, .. } => "源码读写",
            Access {
                powershell: true, ..
            } => "只读和检查",
            _ => "仅查看和搜索",
        }
    }
    pub(super) fn draw(&self, w: &mut Window) {
        w.titlebar();
        w.button(ui::BACK, "返回共享页", [297, 23, 138, 36], ACTIVE, I::Left);
        w.label(PAGE_TITLE, "项目权限", [70, 110, 288, 38], Hero, NORMAL);
        w.centered(
            PANEL_INFO,
            self.scope(),
            [440, 112, 222, 34],
            SmallBold,
            GOOD,
        );
        w.icon(I::Folder, 81, 165, 18, NOTE);
        w.label(
            0,
            &self.folder.display().to_string(),
            [102, 148, 558, 34],
            Small,
            PATH,
        );
        w.card([70, 188, 592, 250], false);
        let checks = [
            (
                WRITE,
                "写入文档",
                "可新建、更新、复制或移动 TXT、Markdown、CSV 等文档。",
                self.draft.documents,
                I::Pen,
            ),
            (
                SOURCE,
                "编辑源码",
                "可改动 Rust、Python、TS 等源码。请先停用自动运行或热更新。",
                self.draft.sources,
                I::Braces,
            ),
            (
                POWERSHELL,
                "PowerShell 后台检查",
                if self.available {
                    "可查版本、时间、文件摘要，搜索和比较文本。无需 SSH，不运行脚本。"
                } else {
                    "本机未找到 Windows PowerShell。文件读写和搜索仍可使用。"
                },
                self.draft.powershell && self.available,
                I::Terminal,
            ),
        ];
        for (n, (id, title, detail, on, icon)) in checks.into_iter().enumerate() {
            let y = 195 + 80 * (n as i32);
            if n != 0 {
                w.rule(117, y, 519);
            }
            w.check(id, title, [81, y + 1, 568, 44], on, icon);
            w.label(
                0,
                detail,
                [116, y + 45, 530, 27],
                Small,
                if id == POWERSHELL && !self.available {
                    WARNING
                } else {
                    NOTE
                },
            );
        }
        w.enabled(POWERSHELL, self.available);
        w.button(
            READ_ONLY,
            "仅查看和搜索",
            [70, 457, 211, 47],
            SOFTBUTTON,
            I::Lock,
        );
        w.button(
            APPLY_PROJECT,
            "应用本次权限",
            [299, 457, 363, 47],
            MAIN,
            I::Check,
        );
    }
}

impl App {
    pub(super) fn select_folder(&mut self, folder: PathBuf) {
        if self.folder.as_ref() != Some(&folder) {
            self.version_space = None;
        }
        self.folder = Some(folder);
        self.access = Access::default();
        self.status(
            "已选择文件夹。默认只能查看和搜索，权限仅在本次共享有效。",
            false,
        );
        self.open_project();
    }
    pub(super) fn open_project(&mut self) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let available = crate::powershell::executable().is_ok();
        let mut draft = self.access;
        draft.powershell &= available;
        self.panel = Some(Panel::Project(Settings {
            folder,
            draft,
            available,
        }));
        self.draw();
        self.w.focus(WRITE);
    }
    pub(super) fn apply_project(&mut self, read_only: bool) -> Result<(), String> {
        let Some(Panel::Project(settings)) = &self.panel else {
            return Ok(());
        };
        if self.page != Page::Host || self.folder.as_ref() != Some(&settings.folder) {
            self.close_panel();
            return Err("项目已变更，请重新选择文件夹。".into());
        }
        let draft = if read_only {
            Access::default()
        } else {
            settings.draft
        };
        let scope = if read_only {
            "仅查看和搜索"
        } else {
            settings.scope()
        };
        self.access = draft;
        self.status(
            format!("已选择{scope}。点「开始共享」生成四位配对码。"),
            false,
        );
        self.close_panel();
        Ok(())
    }
}
