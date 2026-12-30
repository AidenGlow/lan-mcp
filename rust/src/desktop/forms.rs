//! 使用 Windows UI Automation 的 Value 与 RangeValue 接口，不发送按键、粘贴或提交。
use crate::desktop::Target;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationRangeValuePattern, IUIAutomationValuePattern,
    UIA_RangeValuePatternId, UIA_ValuePatternId,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SearchText([u16; 24]);
impl std::fmt::Debug for SearchText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SearchText(..)")
    }
}
impl SearchText {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.is_empty()
            || s.trim() != s
            || s.chars().count() > 24
            || !s.chars().all(|ch| {
                ch.is_ascii_alphanumeric() || ch == ' ' || ('\u{4e00}'..='\u{9fff}').contains(&ch)
            })
        {
            return Err("搜索词限 1 到 24 个汉字、英文字母、数字或中间空格。".into());
        }
        let mut bytes = [0; 24];
        for (dest, ch) in bytes.iter_mut().zip(s.encode_utf16()) {
            *dest = ch
        }
        Ok(Self(bytes))
    }
    pub(crate) fn display_text(self) -> String {
        String::from_utf16_lossy(&self.0[..self.0.iter().position(|c| *c == 0).unwrap_or(24)])
    }
}
pub(super) fn web_search(app: &str) -> bool {
    matches!(app, "msedge.exe" | "chrome.exe")
}
/// 只接受单行项目名或备注，不能用作按键序列。日志和操作记录不保留原文。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FormText([u16; 64]);
impl std::fmt::Debug for FormText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FormText(..)")
    }
}
impl FormText {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.is_empty()
            || s.trim() != s
            || s.encode_utf16().count() > 64
            || !s.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || ('一'..='鿿').contains(&c)
                    || " _-().,!?，。！？、（）".contains(c)
            })
        {
            return Err(
                "请输入 1 到 64 个中英文、数字、空格或常用标点，不支持换行和按键指令。".into(),
            );
        }
        let mut raw = [0; 64];
        for (dest, unit) in raw.iter_mut().zip(s.encode_utf16()) {
            *dest = unit;
        }
        Ok(Self(raw))
    }
    pub(super) fn value(self) -> String {
        String::from_utf16_lossy(&self.0[..self.0.iter().position(|c| *c == 0).unwrap_or(64)])
    }
}
fn field_label(s: &str) -> bool {
    matches!(
        s.trim()
            .trim_end_matches([':', '：'])
            .trim_end()
            .to_ascii_lowercase()
            .as_str(),
        "备注"
            | "说明"
            | "描述"
            | "标题"
            | "项目名称"
            | "项目名"
            | "任务名称"
            | "标签名称"
            | "notes"
            | "note"
            | "description"
            | "title"
            | "project name"
            | "task name"
            | "label"
    )
}
pub(super) fn form(
    node: &IUIAutomationElement,
    target: &Target,
    web: bool,
) -> Option<IUIAutomationValuePattern> {
    // 仅识别有明确可访问名称的 Edit。识别时不读输入框的原值。浏览器还须是网页正文内的文本框。
    unsafe {
        if !field_label(&node.CurrentName().ok()?.to_string())
            || node.CurrentIsPassword().ok()?.as_bool()
        {
            return None;
        }
        if web
            && (!web_search(&target.app)
                || !node
                    .CurrentAriaRole()
                    .ok()?
                    .to_string()
                    .eq_ignore_ascii_case("textbox"))
        {
            return None;
        }
        let op: IUIAutomationValuePattern = node.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
        if op.CurrentIsReadOnly().ok()?.as_bool() {
            return None;
        }
        Some(op)
    }
}
fn search_label(name: &str) -> bool {
    let label = name.to_lowercase();
    [
        "搜索", "查找", "检索", "查询", "筛选", "search", "filter", "find",
    ]
    .iter()
    .any(|s| label.contains(s))
        && ![
            "密码",
            "验证码",
            "口令",
            "密钥",
            "账号",
            "终端",
            "控制台",
            "脚本",
            "命令",
            "password",
            "secret",
            "terminal",
            "console",
            "command",
            "token",
        ]
        .iter()
        .any(|s| label.contains(s))
}
pub(super) fn search(
    node: &IUIAutomationElement,
    target: &Target,
    web: bool,
) -> Option<IUIAutomationValuePattern> {
    if !web || !web_search(&target.app) {
        return None;
    }
    // SAFETY: 在当前 UIA 线程检查类型和名称。识别时不访问 Value。
    unsafe {
        if !node
            .CurrentAriaRole()
            .ok()?
            .to_string()
            .eq_ignore_ascii_case("searchbox")
            || !search_label(&node.CurrentName().ok()?.to_string())
        {
            return None;
        }
        let op: IUIAutomationValuePattern = node.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
        if op.CurrentIsReadOnly().ok()?.as_bool() {
            return None;
        }
        Some(op)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Range {
    pub min: i32,
    pub max: i32,
    pub current: i32,
}
fn integer(n: f64) -> Option<i32> {
    (n.is_finite() && n.fract() == 0. && (-1_000_000.0..=1_000_000.0).contains(&n))
        .then_some(n as i32)
}
impl Range {
    pub(super) fn read(op: &IUIAutomationRangeValuePattern) -> Option<Self> {
        // SAFETY: 仅查询同一线程的标准范围接口。
        unsafe {
            if op.CurrentIsReadOnly().ok()?.as_bool() {
                return None;
            }
            let min = integer(op.CurrentMinimum().ok()?)?;
            let max = integer(op.CurrentMaximum().ok()?)?;
            let current = integer(op.CurrentValue().ok()?)?;
            (min < max && (min..=max).contains(&current)).then_some(Self { min, max, current })
        }
    }
    pub(super) fn at_percent(self, percent: u8) -> Option<i32> {
        if percent > 100 || self.max <= self.min {
            return None;
        }
        let span = i64::from(self.max) - i64::from(self.min);
        let n = i64::from(self.min) + (span * i64::from(percent) + 50) / 100;
        i32::try_from(n).ok().filter(|n| self.can_change(*n))
    }
    pub(super) fn can_change(self, n: i32) -> bool {
        n != self.current && (self.min..=self.max).contains(&n)
    }
}
pub(super) fn slider(
    node: &IUIAutomationElement,
) -> Option<(Range, IUIAutomationRangeValuePattern)> {
    // SAFETY: 仅在已识别为 Slider 后调用。
    let op = unsafe { node.GetCurrentPatternAs(UIA_RangeValuePatternId) }.ok()?;
    Some((Range::read(&op)?, op))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn form_fields_and_percent_are_bounded() {
        for label in ["项目名称", "备注：", "Description", "TASK NAME"] {
            assert!(field_label(label))
        }
        for label in [
            "",
            "密码",
            "账号",
            "标题与口令",
            "Address",
            "Command",
            "terminal",
            "Script",
            "API key",
        ] {
            assert!(!field_label(label))
        }
        for sample in [
            "",
            "a\nb",
            "a\tb",
            "<script>",
            " a",
            "{Enter}",
            "a;b",
            &"字".repeat(65),
        ] {
            assert!(FormText::parse(sample).is_err())
        }
        let text = "演示项目 A-1.2（检查）";
        let field = FormText::parse(text).unwrap();
        assert_eq!(field.value(), text);
        assert!(!format!("{field:?}").contains(text));
        let r = Range {
            min: -30,
            max: 70,
            current: 0,
        };
        assert_eq!(r.at_percent(0), Some(-30));
        assert_eq!(r.at_percent(75), Some(45));
        assert_eq!(r.at_percent(100), Some(70));
        assert_eq!(r.at_percent(30), None);
        assert_eq!(r.at_percent(101), None);
    }
    #[test]
    fn short_search_terms_and_review_are_exact() {
        for good in ["Lan MCP 2026", "输入法", "项目 A", &"中".repeat(24)] {
            let t = SearchText::parse(good).unwrap();
            assert_eq!(t.display_text(), good);
            assert!(!format!("{t:?}").contains(good));
        }
        for bad in [
            "",
            " ",
            " A",
            "中 ",
            "\u{202e}go",
            "aa\n",
            "提交\r下一条",
            "\0",
            "a=b",
            "A|B",
            "www.local",
            "{ENTER}",
            "<tag>",
            "a;b",
            "x\tz",
            &"a".repeat(25),
        ] {
            assert!(SearchText::parse(bad).is_err());
        }
        assert!(search_label("搜索试用项目") && search_label("Search index"));
        assert!(
            !search_label("密码搜索") && !search_label("Command search") && !search_label("账号")
        );
        assert!(!web_search("cmd.exe") && !web_search("notepad.exe"));
    }
    #[test]
    fn sliders_reject_wrong_types_or_stale_values() {
        let scale = Range {
            min: 0,
            max: 100,
            current: 40,
        };
        assert!(scale.can_change(80));
        assert!(!scale.can_change(40) && !scale.can_change(-1) && !scale.can_change(110));
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.5, 1_000_001.] {
            assert_eq!(integer(n), None)
        }
    }
}
