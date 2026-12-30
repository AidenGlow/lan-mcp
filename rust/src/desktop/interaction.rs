//! 用户选定的窗口中，只暴露可复核的可见控件。
//! 控件编号是本次队列中的一次性引用。窗口句柄、运行时 ID、自动化 ID 均不出本机。
use super::*;
use crate::common::random_u64;
use windows::Win32::{
    Foundation::HWND as Wnd,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Accessibility::*,
};
use windows_sys::Win32::{
    Foundation::POINT,
    System::{Com::SAFEARRAY, Ole::*, Variant::VT_I4},
    UI::Input::KeyboardAndMouse::IsWindowEnabled,
};

const STALE: &str = "该控件已过期、移动或状态有变化。没有执行操作，请重新核对窗口。";
const MISSING: &str = "没有可用的控件或动作不匹配。请核对最新一次识别结果。";
const UNCONFIRMED: &str = "应用未确认本次操作，结果未知。请在被控端核对，不要自动重试。";

pub(super) fn eligible(app: &str, class: &str) -> bool {
    !matches!(
        app,
        "cmd.exe"
            | "powershell.exe"
            | "powershell_ise.exe"
            | "pwsh.exe"
            | "windowsterminal.exe"
            | "windowsterminalpreview.exe"
            | "openconsole.exe"
            | "conhost.exe"
            | "explorer.exe"
            | "mmc.exe"
            | "control.exe"
            | "regedit.exe"
            | "systemsettings.exe"
            | "applicationframehost.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "mshta.exe"
            | "rundll32.exe"
            | "securityhealthsystray.exe"
            | "sechealthui.exe"
            | "msiexec.exe"
            | "credentialuibroker.exe"
            | "consent.exe"
            | "logonui.exe"
            | "taskmgr.exe"
            | "mstsc.exe"
            | "useroobebroker.exe"
            | "远控mcp-rust.exe"
            | "远控mcp.exe"
            | "lan-mcp.exe"
    ) && !matches!(
        class,
        "#32770" | "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS" | "CabinetWClass"
    )
}
fn browser(app: &str) -> bool {
    matches!(
        app,
        "msedge.exe"
            | "chrome.exe"
            | "firefox.exe"
            | "brave.exe"
            | "vivaldi.exe"
            | "opera.exe"
            | "chromium.exe"
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Behavior {
    Invoke,
    Toggle(bool),
    Select,
    Vertical(u16),
    Slider(forms::Range),
    Search,
    Text,
}
impl Behavior {
    fn actions(&self) -> &'static [&'static str] {
        match self {
            Self::Slider(_) => &["adjust", "drag_slider"],
            Self::Text => &["fill_text"],
            Self::Search => &["fill_search"],
            Self::Vertical(0) => &["down"],
            Self::Vertical(10000) => &["up"],
            Self::Vertical(_) => &["up", "down"],
            _ => &["click"],
        }
    }
    fn supports(&self, action: Action) -> bool {
        match action {
            Action::Locate | Action::MovePointer => true,
            Action::FillText(_) => matches!(self, Self::Text),
            Action::DragSlider(percent) => {
                matches!(self,Self::Slider(range) if range.at_percent(percent).is_some())
            }
            Action::AdjustSlider(value) => {
                matches!(self, Self::Slider(range) if range.can_change(value))
            }
            Action::FillSearch(_) => matches!(self, Self::Search),
            Action::Click => self.actions().contains(&"click"),
            Action::Scroll(Direction::Up) => self.actions().contains(&"up"),
            Action::Scroll(Direction::Down) => self.actions().contains(&"down"),
            _ => false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    runtime: Vec<i32>,
    role: &'static str,
    name: String,
    bounds: [i32; 4],
    behavior: Behavior,
}
#[derive(Clone)]
pub(crate) struct Binding {
    id: String,
    stamp: Stamp,
    expires: Instant,
}
impl Binding {
    /// 以本机识别的控件模式和类型判断，不能由请求方声明目标是文档。
    pub(crate) fn document_turn(&self, action: Action) -> bool {
        self.stamp.role == "document"
            && matches!(self.stamp.behavior, Behavior::Vertical(_))
            && matches!(action, Action::Scroll(_))
            && self.stamp.behavior.supports(action)
    }
}
pub(crate) struct Catalog {
    target: Target,
    expires: Instant,
    entries: Vec<Binding>,
}
impl Catalog {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn remaining_ms(&self) -> u128 {
        self.expires
            .saturating_duration_since(Instant::now())
            .as_millis()
    }
    pub(crate) fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }
    pub(crate) fn find(
        &self,
        target: &Target,
        id: &str,
        action: Action,
    ) -> Result<Binding, String> {
        if self.expired() || target != &self.target || !target.interactive() {
            return Err(STALE.into());
        }
        self.entries
            .iter()
            .find(|b| b.id == id && b.stamp.behavior.supports(action))
            .cloned()
            .ok_or_else(|| MISSING.into())
    }
    fn offer(&mut self, item: &mut Value, stamp: Stamp) -> Result<(), String> {
        let id = format!("{:016x}", random_u64().map_err(|_| "无法生成控件编号。")?);
        if self
            .entries
            .iter()
            .any(|b| b.id == id || b.stamp.runtime == stamp.runtime)
        {
            return Err("应用返回了重复的控件标识。请核对窗口。".into());
        }
        item["control_id"] = json!(id);
        item["actions"] = json!(stamp.behavior.actions());
        match stamp.behavior {
            Behavior::Slider(range) => {
                item["min"] = json!(range.min);
                item["max"] = json!(range.max);
                item["current"] = json!(range.current);
            }
            Behavior::Text => {
                item["type"] = json!("textbox");
                item["empty_required"] = json!(true);
            }
            Behavior::Search => {
                item["type"] = json!("searchbox");
                item["empty_required"] = json!(true);
            }
            Behavior::Toggle(v) => item["checked"] = json!(v),
            Behavior::Select => item["selected"] = json!(false),
            Behavior::Vertical(pos) => item["vertical_percent"] = json!(f64::from(pos) / 100.0),
            _ => {}
        }
        self.entries.push(Binding {
            id,
            stamp,
            expires: self.expires,
        });
        Ok(())
    }
}

struct IdArray(*mut SAFEARRAY);
impl Drop for IdArray {
    fn drop(&mut self) {
        // SAFETY: GetRuntimeId 返回的 SAFEARRAY 归调用方，仅析构一次。
        unsafe {
            SafeArrayDestroy(self.0);
        }
    }
}
fn runtime_id(node: &IUIAutomationElement) -> Option<Vec<i32>> {
    // SAFETY: 只读取一维 VT_I4，先核对元素大小、下标和长度。每个数组均在本线程释放。
    unsafe {
        let raw = node.GetRuntimeId().ok()?;
        if raw.is_null() {
            return None;
        }
        let a = IdArray(raw.cast());
        let (mut lo, mut hi, mut vt) = (0, 0, 0);
        if SafeArrayGetDim(a.0) != 1
            || SafeArrayGetElemsize(a.0) != 4
            || SafeArrayGetVartype(a.0, &mut vt) < 0
            || vt != VT_I4
            || SafeArrayGetLBound(a.0, 1, &mut lo) < 0
            || SafeArrayGetUBound(a.0, 1, &mut hi) < 0
            || !(1..=64).contains(&hi.checked_sub(lo)?.checked_add(1)?)
        {
            return None;
        }
        let mut out = Vec::new();
        for i in lo..=hi {
            let mut v = 0i32;
            if SafeArrayGetElement(a.0, &i, (&mut v as *mut i32).cast()) < 0 {
                return None;
            }
            out.push(v)
        }
        Some(out)
    }
}
pub(super) fn client(target: &Target) -> Option<RECT> {
    let hwnd = target.hwnd as HWND;
    let mut box_ = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: 仅查询原窗口，排除禁用窗口及弹出的模式对话框。
    unsafe {
        if IsWindowEnabled(hwnd) == 0
            || IsIconic(hwnd) != 0
            || GetLastActivePopup(hwnd) != hwnd
            || GetClientRect(hwnd, &mut box_) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return None;
        }
    }
    Some(RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x.checked_add(box_.right)?,
        bottom: origin.y.checked_add(box_.bottom)?,
    })
}
fn allowed_name(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= 26
        && s == clean(s, 26)
        && !s.chars().any(|c|matches!(c, '「' | '」' | '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{2029}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
}

enum Pattern {
    Slider(IUIAutomationRangeValuePattern),
    Search(IUIAutomationValuePattern),
    Text(IUIAutomationValuePattern),
    Push(IUIAutomationInvokePattern),
    Toggle(IUIAutomationTogglePattern),
    Select(IUIAutomationSelectionItemPattern),
    Vertical(IUIAutomationScrollPattern),
}
fn pattern(node: &IUIAutomationElement, role: &str) -> Option<(Behavior, Pattern)> {
    // SAFETY: 使用同一 MTA 内的类型化 UIA 接口，只查询声明支持的标准模式。
    unsafe {
        Some(match role {
            "button" | "link" => {
                let op = node.GetCurrentPatternAs(UIA_InvokePatternId).ok()?;
                (Behavior::Invoke, Pattern::Push(op))
            }
            "checkbox" => {
                let op: IUIAutomationTogglePattern =
                    node.GetCurrentPatternAs(UIA_TogglePatternId).ok()?;
                let state = op.CurrentToggleState().ok()?;
                if state != ToggleState_On && state != ToggleState_Off {
                    return None;
                }
                let checked = state == ToggleState_On;
                (Behavior::Toggle(checked), Pattern::Toggle(op))
            }
            "radio" | "tab" => {
                let op: IUIAutomationSelectionItemPattern =
                    node.GetCurrentPatternAs(UIA_SelectionItemPatternId).ok()?;
                if op.CurrentIsSelected().ok()?.as_bool() {
                    return None;
                }
                (Behavior::Select, Pattern::Select(op))
            }
            "list" | "tree" | "pane" | "document" => {
                let op: IUIAutomationScrollPattern =
                    node.GetCurrentPatternAs(UIA_ScrollPatternId).ok()?;
                if !op.CurrentVerticallyScrollable().ok()?.as_bool() {
                    return None;
                }
                let n = op.CurrentVerticalScrollPercent().ok()?;
                if !(0.0..=100.0).contains(&n) {
                    return None;
                }
                (
                    Behavior::Vertical((n * 100.0).round() as u16),
                    Pattern::Vertical(op),
                )
            }
            _ => return None,
        })
    }
}

fn bounds(node: &IUIAutomationElement, rect: &RECT) -> Option<[i32; 4]> {
    // SAFETY: 仅由拥有该 UIA 接口的线程调用。
    let r = unsafe { node.CurrentBoundingRectangle() }.ok()?;
    if r.left < rect.left
        || r.top < rect.top
        || r.right > rect.right
        || r.bottom > rect.bottom
        || r.right <= r.left
        || r.bottom <= r.top
    {
        return None;
    }
    Some([
        r.left.checked_sub(rect.left)?,
        r.top.checked_sub(rect.top)?,
        r.right.checked_sub(r.left)?,
        r.bottom.checked_sub(r.top)?,
    ])
}

fn inside_client(loc: [i32; 4], rect: &RECT, client: RECT, web_doc: bool) -> Option<()> {
    let [x, y, width, height] = loc;
    let left = rect.left.checked_add(x)?;
    let top = rect.top.checked_add(y)?;
    let right = left.checked_add(width)?;
    let bottom = top.checked_add(height)?;
    // Chrome 的网页区可能因 DPI 取整而比 Win32 客户区多出一个物理像素。
    // 只允许大块网页文档的右/下边界有该偏差。仍须完整落在原窗口内。
    let rounding = i32::from(web_doc && width >= 32 && height >= 32);
    (left >= client.left
        && top >= client.top
        && right <= rect.right
        && bottom <= rect.bottom
        && right <= client.right.saturating_add(rounding)
        && bottom <= client.bottom.saturating_add(rounding))
    .then_some(())
}
fn identify(
    node: &IUIAutomationElement,
    target: &Target,
    rect: &RECT,
    web: bool,
) -> Option<(Stamp, Pattern)> {
    if !target.interactive() || (browser(&target.app) && !web) {
        return None;
    }
    // SAFETY: 复核当前对象归属及可见状态，密码、不可用或不明的状态不提供动作。
    unsafe {
        if node.CurrentProcessId().ok()? != target.pid as i32
            || node.CurrentIsPassword().ok()?.as_bool()
            || node.CurrentIsOffscreen().ok()?.as_bool()
            || !node.CurrentIsEnabled().ok()?.as_bool()
        {
            return None;
        }
        let (role, named, _) = role(node.CurrentControlType().ok()?.0)?;
        let (behavior, pattern) = match role {
            "edit" => {
                if let Some(p) = forms::search(node, target, web) {
                    (Behavior::Search, Pattern::Search(p))
                } else {
                    (
                        Behavior::Text,
                        Pattern::Text(forms::form(node, target, web)?),
                    )
                }
            }
            "slider" => {
                let (range, op) = forms::slider(node)?;
                (Behavior::Slider(range), Pattern::Slider(op))
            }
            _ => pattern(node, role)?,
        };
        let name = if named || matches!(role, "edit" | "slider") {
            let raw = node.CurrentName().ok()?.to_string();
            if !allowed_name(&raw) {
                return None;
            }
            raw
        } else {
            String::new()
        };
        let loc = bounds(node, rect)?;
        inside_client(
            loc,
            rect,
            client(target)?,
            web && role == "document" && browser(&target.app),
        )?;
        let stamp = Stamp {
            runtime: runtime_id(node)?,
            role,
            name,
            bounds: loc,
            behavior,
        };
        Some((stamp, pattern))
    }
}
// 控件操作返回时，应用的可访问性树可能尚未完成异步更新。
// 仅复查同一控件的结果，不对写入动作进行重试。
fn verify_change(stop: &dyn Fn() -> bool, read: impl Fn() -> Option<bool>) -> Option<bool> {
    if stop() {
        return None;
    }
    let mut verified = read();
    for delay in [50, 100, 200, 400] {
        if verified != Some(false) || stop() {
            break;
        }
        thread::sleep(Duration::from_millis(delay));
        if stop() {
            break;
        }
        verified = read();
    }
    verified
}
impl Pattern {
    fn apply(
        &self,
        action: Action,
        stamp: &Stamp,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, String> {
        if !stamp.behavior.supports(action) || stop() {
            return Err(STALE.into());
        }
        // SAFETY: 只对原始控件调用一次经批准的类型化操作。无键鼠事件、任意消息或脚本。
        let (kind, verified) = unsafe {
            match (self, action, &stamp.behavior) {
                (
                    Self::Slider(p),
                    op @ (Action::AdjustSlider(_) | Action::DragSlider(_)),
                    Behavior::Slider(before),
                ) => {
                    let n = match op {
                        Action::AdjustSlider(n) => n,
                        Action::DragSlider(percent) => before.at_percent(percent).ok_or(STALE)?,
                        _ => unreachable!(),
                    };
                    if forms::Range::read(p).as_ref() != Some(before) || stop() {
                        return Err(STALE.into());
                    }
                    p.SetValue(f64::from(n)).map_err(|_| UNCONFIRMED)?;
                    (
                        "range",
                        verify_change(stop, || forms::Range::read(p).map(|r| r.current == n)),
                    )
                }
                (Self::Search(p), Action::FillSearch(_), Behavior::Search)
                | (Self::Text(p), Action::FillText(_), Behavior::Text) => {
                    let (kind, value) = match action {
                        Action::FillSearch(term) => ("search", term.display_text()),
                        Action::FillText(term) => ("text", term.value()),
                        _ => unreachable!(),
                    };
                    // 写前检查原值为空。原文与填入值均不回传。
                    let text = windows::core::BSTR::from(value.as_str());
                    if !p.CurrentIsReadOnly().is_ok_and(|b| !b.as_bool())
                        || !p.CurrentValue().is_ok_and(|s| s.is_empty())
                        || stop()
                    {
                        return Err("输入框可能已有内容或不可编辑，未执行填写。".into());
                    }
                    p.SetValue(&text).map_err(|_| UNCONFIRMED)?;
                    (
                        kind,
                        verify_change(stop, || p.CurrentValue().ok().map(|v| v == text)),
                    )
                }
                (Self::Push(p), Action::Click, Behavior::Invoke) => {
                    p.Invoke().map_err(|_| UNCONFIRMED)?;
                    ("invoke", None)
                }
                (Self::Toggle(p), Action::Click, Behavior::Toggle(previous)) => {
                    p.Toggle().map_err(|_| UNCONFIRMED)?;
                    let expected = if *previous {
                        ToggleState_Off
                    } else {
                        ToggleState_On
                    };
                    (
                        "toggle",
                        verify_change(stop, || p.CurrentToggleState().ok().map(|v| v == expected)),
                    )
                }
                (Self::Select(p), Action::Click, Behavior::Select) => {
                    p.Select().map_err(|_| UNCONFIRMED)?;
                    (
                        "select",
                        verify_change(stop, || p.CurrentIsSelected().ok().map(|v| v.as_bool())),
                    )
                }
                (Self::Vertical(p), Action::Scroll(dir), Behavior::Vertical(before)) => {
                    let amount = match dir {
                        Direction::Up => ScrollAmount_LargeDecrement,
                        Direction::Down => ScrollAmount_LargeIncrement,
                    };
                    p.Scroll(ScrollAmount_NoAmount, amount)
                        .map_err(|_| UNCONFIRMED)?;
                    let moved = verify_change(stop, || {
                        p.CurrentVerticalScrollPercent()
                            .ok()
                            .filter(|v| (0.0..=100.0).contains(v))
                            .map(|pos| {
                                let pos = (pos * 100.0).round() as u16;
                                if dir == Direction::Down {
                                    pos > *before
                                } else {
                                    pos < *before
                                }
                            })
                    });
                    ("scroll", moved)
                }
                _ => return Err(STALE.into()),
            }
        };
        Ok(
            json!({"accepted":true,"method":kind,"state_change_verified":verified,"snapshot_consumed":true,
            "note":if verified==Some(true){"已核对控件状态变化。"}else if kind=="scroll"{"尚未确认翻页。页面可能仍未移动，请稍后查看滚动位置，勿自动重试。"}else{"应用已接收操作，实际效果尚未确认。请核实结果，勿自动重试。"}}),
        )
    }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: 仅在本线程初始化成功后创建。
        unsafe { CoUninitialize() }
    }
}

pub(super) fn controls(
    target: &Target,
    rect: RECT,
    intent: Option<(&Binding, Action)>,
    stop: &dyn Fn() -> bool,
) -> Result<(Value, Option<Catalog>), String> {
    // Chromium 开启辅助功能后可能稍晚才发布当前页面。仅对同一次获准的只读
    // 只重读尚未就绪的控件树，不重试改变窗口的动作。
    let mut found = scan(target, rect, intent, stop)?;
    if intent.is_none() && target.interactive() && browser(&target.app) {
        for delay in [150, 400, 800] {
            if stop()
                || found.0["partial"] == true
                || found.0["controls"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty())
            {
                break;
            }
            thread::sleep(Duration::from_millis(delay));
            if stop() {
                return Err(CANCEL.into());
            }
            target.validate()?;
            found = scan(target, target.rect()?, None, stop)?;
        }
        if found.0["actionable_count"] == 0 {
            found.0["note"] =
                json!("未发现支持操作的网页控件。请确认网页可见且已加载，部分页面不提供辅助功能。");
        }
    }
    Ok(found)
}
fn scan(
    target: &Target,
    rect: RECT,
    intent: Option<(&Binding, Action)>,
    stop: &dyn Fn() -> bool,
) -> Result<(Value, Option<Catalog>), String> {
    if intent.is_some() && !target.interactive() {
        return Err(MISSING.into());
    }
    let normal_expiry = Instant::now() + crate::jobs::WINDOW_LIFETIME;
    let mut offered = Catalog {
        target: target.clone(),
        expires: normal_expiry,
        entries: vec![],
    };
    // SAFETY: 独立的 MTA 线程，每个 UIA 对象仅在创建线程使用且先于 Apartment 释放。
    unsafe {
        if CoInitializeEx(null(), COINIT_MULTITHREADED as u32) < 0 {
            return Err(UIA.into());
        }
        let _apt = Apartment;
        let api: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|_| UIA)?;
        let root = api
            .ElementFromHandle(Wnd(target.hwnd as HWND))
            .map_err(|_| UIA)?;
        if root.CurrentProcessId().ok() != Some(target.pid as i32) {
            return Err(GONE.into());
        }
        let walker = api.ControlViewWalker().map_err(|_| UIA)?;
        let mut items = vec![];
        let mut todo = vec![];
        if let Ok(first) = walker.GetFirstChildElement(&root) {
            todo.push((first, 1usize, false))
        }
        let limit = if target.interactive() { 32 } else { 10 };
        let mut count = 0;
        let mut partial = false;
        while let Some((node, depth, in_doc)) = todo.pop() {
            if stop() {
                return Err(CANCEL.into());
            }
            count += 1;
            if count > 512 || items.len() >= 128 {
                partial = true;
                break;
            }
            if let Ok(next) = walker.GetNextSiblingElement(&node) {
                todo.push((next, depth, in_doc))
            }
            if node.CurrentProcessId().ok() != Some(target.pid as i32)
                || !node.CurrentIsPassword().is_ok_and(|v| !v.as_bool())
                || !node.CurrentIsOffscreen().is_ok_and(|v| !v.as_bool())
            {
                continue;
            }
            let Ok(ty) = node.CurrentControlType() else {
                continue;
            };
            let Some((role, named, descend)) = role(ty.0) else {
                continue;
            };
            // 浏览器只允许页面内部的动作，不允许地址栏、设置或浏览器工具栏。
            let is_doc = role == "document";
            let web = in_doc || is_doc;
            let enter = descend || (is_doc && target.interactive() && browser(&target.app));
            if depth < limit
                && enter
                && let Ok(child) = walker.GetFirstChildElement(&node)
            {
                todo.push((child, depth + 1, web))
            }
            if depth == limit && enter {
                partial = true
            }
            if target.interactive() && browser(&target.app) && !web {
                continue;
            }
            let Some(loc) = bounds(&node, &rect) else {
                continue;
            };
            if let Some((binding, action)) = intent {
                if loc != binding.stamp.bounds || role != binding.stamp.role {
                    continue;
                }
                let Some((stamp, op)) = identify(&node, target, &rect, web) else {
                    continue;
                };
                if stamp != binding.stamp {
                    continue;
                }
                target.validate()?;
                if binding.expires <= Instant::now() || stop() {
                    return Err(STALE.into());
                }
                let current = target.rect()?;
                if rect.left != current.left
                    || rect.top != current.top
                    || rect.right != current.right
                    || rect.bottom != current.bottom
                    || root.CurrentProcessId().ok() != Some(target.pid as i32)
                    || runtime_id(&node).as_ref() != Some(&stamp.runtime)
                {
                    return Err(STALE.into());
                }
                if action == Action::MovePointer {
                    let moved = marker::move_to_control(target, current, stamp.bounds, &|| {
                        stop() || Instant::now() >= binding.expires
                    })?;
                    return Ok((
                        json!({"method":"pointer","mouse_moved":moved,"snapshot_consumed":true,"clicked":false}),
                        None,
                    ));
                }
                if action == Action::Locate {
                    marker::indicate(target, current, stamp.bounds, &|| {
                        stop() || Instant::now() >= binding.expires
                    })?;
                    return Ok((
                        json!({"method":"locate","shown":true,"snapshot_consumed":false,"mouse_moved":false}),
                        None,
                    ));
                }
                let mut outcome = op.apply(action, &stamp, &|| {
                    stop() || Instant::now() >= binding.expires
                })?;
                outcome["needs_reselect"] = json!(target.validate().is_err());
                return Ok((outcome, None));
            }
            let enabled = node.CurrentIsEnabled().is_ok_and(|v| v.as_bool());
            let label = if named {
                node.CurrentName().ok().map(|n| clean(&n.to_string(), 80))
            } else {
                None
            };
            let mut item =
                json!({"type":role,"label":label,"depth":depth,"enabled":enabled,"bounds":loc});
            if enabled
                && target.interactive()
                && let Some((stamp, _)) = identify(&node, target, &rect, web)
                && stamp.role == role
                && stamp.bounds == loc
                && (!named || label.as_ref() == Some(&stamp.name))
            {
                if matches!(
                    stamp.behavior,
                    Behavior::Search | Behavior::Text | Behavior::Slider(_)
                ) {
                    item["label"] = json!(stamp.name);
                }
                offered.offer(&mut item, stamp)?;
            }
            if web && !is_doc && item.get("control_id").is_none() {
                continue;
            }
            items.push(item);
        }
        if intent.is_some() {
            return Err(STALE.into());
        }
        let slider_values = items.iter().any(|entry| entry.get("current").is_some());
        let mut data = json!({"controls":items,"partial":partial,"coordinates":"window relative",
            "values_included":slider_values,"slider_values_included":slider_values,"text_values_included":false});
        if target.interactive() {
            data["actionable_count"] = json!(offered.entries.len());
            data["single_use"] = json!(true);
            data["expires_in_ms"] = json!(offered.remaining_ms());
        }
        Ok((data, (!offered.entries.is_empty()).then_some(offered)))
    }
}

#[cfg(test)]
#[path = "interaction_tests.rs"]
mod tests;
