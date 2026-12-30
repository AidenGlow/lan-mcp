//! 本地用户决定选择范围。每次配对另分配索引，窗口句柄和其他候选项不出本机。
use super::Target;

pub const LIMIT: usize = 6;

#[derive(Clone, Default)]
pub struct Selection(Vec<Target>);
impl From<Target> for Selection {
    fn from(target: Target) -> Self {
        Self(vec![target])
    }
}
impl Selection {
    pub fn new(items: Vec<Target>) -> Result<Self, String> {
        if items.len() > LIMIT
            || items
                .iter()
                .enumerate()
                .any(|(i, t)| items[..i].iter().any(|other| t.same_window(other)))
        {
            return Err("请选择最多六个不同窗口。".into());
        }
        Ok(Self(items))
    }
    pub fn items(&self) -> &[Target] {
        &self.0
    }
    pub fn validate(&self) -> Result<(), String> {
        for t in &self.0 {
            t.validate()?;
        }
        Ok(())
    }
    pub fn interactive(&self) -> bool {
        self.0.iter().any(Target::interactive)
    }
    pub fn supports_inspection(&self) -> bool {
        self.0.iter().any(Target::supports_inspection)
    }
    pub fn browser_search(&self) -> bool {
        self.0.iter().any(Target::browser_search)
    }
    pub fn label(&self) -> String {
        match self.0.as_slice() {
            [] => "仅允许打开勾选的系统应用".to_owned(),
            [one] => one.label(),
            all => format!(
                "已选 {} 个窗口 · {}",
                all.len(),
                all.iter()
                    .map(Target::app_name)
                    .collect::<Vec<_>>()
                    .join("、")
            ),
        }
    }
}
impl Target {
    pub(crate) fn app_name(&self) -> String {
        let short = super::clean(&self.app, 32);
        if short
            .chars()
            .all(|v| v.is_alphanumeric() || matches!(v, '-' | '_' | '.' | ' '))
        {
            short
        } else {
            "应用".into()
        }
    }
}
