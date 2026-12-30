//! 各开关只由被控端的配对页决定。对端收到的副本仅用于展示。
use super::*;
use crate::desktop::{Binding, Builtin, Selection, WindowAction};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowRights {
    pub inspect: bool,
    pub locate: bool,
    pub document_scroll: bool,
    pub screenshot: bool,
    pub manage_window: bool,
    pub controls: bool,
    pub pointer: bool,
    pub text: bool,
    pub calculator: bool,
    pub notepad: bool,
}
// 旧协议只认可单窗口，不能将其解释成多个应用的授权。
pub(crate) const WINDOW_POLICY: u8 = 3;

impl WindowRights {
    pub(crate) fn any(self) -> bool {
        self != Self::default()
    }
    pub(crate) fn normalized(mut self, interactive: bool) -> Self {
        if !self.inspect || !interactive {
            self.locate = false;
            self.document_scroll = false;
            self.controls = false;
            self.pointer = false;
            self.text = false;
        }
        self
    }
    pub(crate) fn has_windows(self) -> bool {
        self.inspect || self.manage_window || self.screenshot
    }
    pub(crate) fn for_selection(mut self, group: &Selection) -> Self {
        self.inspect &= group.supports_inspection();
        if group.items().is_empty() {
            self.screenshot = false;
            self.manage_window = false;
        }
        self.normalized(group.interactive())
    }
    pub(crate) fn can_open(self, app: Builtin) -> bool {
        match app {
            Builtin::Calculator => self.calculator,
            Builtin::Notepad => self.notepad,
        }
    }
    pub(crate) fn for_target(mut self, target: &Target) -> Self {
        self.inspect &= target.supports_inspection();
        self.normalized(target.interactive())
    }
    /// 被控端只认可本机配对页绑定的选择；不接受请求附带的授权或控件类型。
    pub(super) fn permission(
        self,
        action: Action,
        selected: Option<&Binding>,
        web: bool,
    ) -> Result<(), String> {
        let allowed = match action {
            Action::Snapshot | Action::Window(WindowAction::Info) => self.inspect,
            Action::Locate => self.inspect && self.locate && selected.is_some(),
            Action::MovePointer => self.inspect && self.pointer && selected.is_some(),
            Action::FillText(_) => self.inspect && self.text && selected.is_some(),
            Action::Scroll(_) => {
                self.inspect
                    && self.document_scroll
                    && selected.is_some_and(|b| b.document_turn(action) || self.controls)
            }
            Action::Screenshot => self.screenshot,
            Action::Window(
                WindowAction::Minimize
                | WindowAction::Maximize
                | WindowAction::Restore
                | WindowAction::Activate
                | WindowAction::Left
                | WindowAction::Right,
            ) => self.manage_window,
            Action::Click | Action::AdjustSlider(_) | Action::DragSlider(_) => {
                self.controls && self.inspect && selected.is_some()
            }
            Action::FillSearch(_) => self.controls && self.inspect && web && selected.is_some(),
        };
        if allowed {
            Ok(())
        } else {
            Err("本次配对未开启此项窗口权限。".into())
        }
    }
    pub(crate) fn publish(self, view: &mut Value, web: bool) {
        let mut direct = vec![];
        let mut actions = vec![];
        if self.inspect {
            direct.extend(["Snapshot", "Window.info"]);
        }
        if self.document_scroll {
            direct.push("Scroll.document");
        }
        if self.locate {
            direct.push("Locate");
        }
        if self.screenshot {
            direct.push("Screenshot");
        }
        if self.manage_window {
            direct.extend([
                "Window.minimize",
                "Window.maximize",
                "Window.restore",
                "Window.activate",
                "Window.left",
                "Window.right",
            ]);
        }
        if self.controls {
            actions.push("Click");
            direct.push("Click");
        }
        if self.document_scroll {
            actions.push("Scroll");
            if self.controls {
                direct.push("Scroll.region");
            }
        }
        if self.controls {
            actions.extend(["AdjustSlider", "DragSlider"]);
            direct.extend(["AdjustSlider", "DragSlider"]);
            if web {
                actions.push("FillSearch");
                direct.push("FillSearch");
            }
        }
        if self.locate {
            actions.push("Locate");
        }
        if self.pointer {
            actions.push("MovePointer");
            direct.push("MovePointer");
        }
        if self.text {
            actions.push("FillText");
            direct.push("FillText");
        }
        if self.has_windows() {
            direct.push("SharedWindows");
        }
        if self.calculator {
            direct.push("OpenApp.calculator");
        }
        if self.notepad {
            direct.push("OpenApp.notepad");
        }
        view["desktop"] = json!(self.any());
        view["window_approval"] = json!(self.any());
        view["window_actions"] = json!(actions);
        view["window_direct"] = json!(direct);
        // 对读取旧版字段的客户端明确返回空列表，所有有效权限均列在 window_direct。
        view["window_requests"] = json!([]);
        view["window_permissions"] = json!(self);
    }
    pub(super) fn filter_snapshot(self, data: &mut Value) {
        let Some(rows) = data["controls"].as_array_mut() else {
            return;
        };
        let mut count = 0;
        for row in rows {
            let Some(item) = row.as_object_mut() else {
                continue;
            };
            if !item.contains_key("control_id") {
                continue;
            }
            let document = item.get("type").is_some_and(|v| v == "document");
            let mut actions = item
                .remove("actions")
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            actions.retain(|v| match v.as_str() {
                Some("up" | "down") => self.document_scroll && (document || self.controls),
                Some("click" | "adjust" | "drag_slider" | "fill_search") => self.controls,
                Some("fill_text") => self.text,
                _ => false,
            });
            if self.locate {
                actions.push(json!("locate"));
            }
            if self.pointer {
                actions.push(json!("move_pointer"));
            }
            if actions.is_empty() {
                item.remove("control_id");
            } else {
                count += 1;
                item.insert("actions".into(), Value::Array(actions));
            }
        }
        if data.get("actionable_count").is_some() {
            data["actionable_count"] = json!(count);
            if count == 0 {
                data["expires_in_ms"] = json!(0);
            }
        }
    }
    #[cfg(test)]
    pub(crate) const SAMPLE: Self = Self {
        inspect: true,
        locate: true,
        document_scroll: true,
        screenshot: true,
        manage_window: true,
        controls: true,
        pointer: false,
        text: false,
        calculator: false,
        notepad: false,
    };
    #[cfg(test)]
    pub(crate) const ALL: Self = Self {
        pointer: true,
        text: true,
        calculator: true,
        notepad: true,
        ..Self::SAMPLE
    };
}
