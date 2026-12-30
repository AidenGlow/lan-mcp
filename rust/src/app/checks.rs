//! 只读检查。只在用户主动打开或刷新时取样，不发送探测包，也不代替真实配对。
use super::*;
use config::Registration;
use ui::{ACTIVE, BODY, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, SOFTBUTTON, WARNING};

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    Ready,
    Optional,
    NeedsWork,
}
use State::*;

struct Row {
    icon: I,
    title: &'static str,
    detail: String,
    state: State,
}
impl Row {
    fn new(icon: I, title: &'static str, detail: impl Into<String>, state: State) -> Self {
        Self {
            icon,
            title,
            detail: detail.into(),
            state,
        }
    }
}
pub(super) struct Report {
    rows: [Row; 4],
    registration: Option<Registration>,
    refreshed: bool,
}
impl Report {
    pub(super) fn draw(&self, w: &mut Window) {
        let client = self.registration.is_some();
        w.titlebar();
        w.button(
            ui::BACK,
            if client {
                "返回配对页"
            } else {
                "返回共享页"
            },
            [297, 23, 138, 36],
            ACTIVE,
            I::Left,
        );
        w.label(PAGE_TITLE, "连接检查", [70, 110, 284, 38], Hero, NORMAL);
        let version = format!(
            "{}  ·  v{}",
            if client { "主控端" } else { "被控端" },
            env!("CARGO_PKG_VERSION")
        );
        w.centered(0, &version, [436, 113, 226, 33], SmallBold, NOTE);
        let issues = self.rows.iter().filter(|r| r.state == NeedsWork).count();
        let count = if issues == 0 {
            "本机检查通过".to_owned()
        } else {
            format!("{issues} 项需处理")
        };
        let info = format!(
            "{}  ·  {count}。尚未验证两台电脑能否连通。",
            if self.refreshed {
                "已重新检查"
            } else {
                "检查结果"
            }
        );
        w.label(PANEL_INFO, &info, [71, 149, 591, 34], Small, ui::STATUS);
        w.card([70, 187, 592, 247], false);
        for (n, row) in self.rows.iter().enumerate() {
            let y = 192 + 59 * n as i32;
            if n > 0 {
                w.rule(117, y, 520);
            }
            let (label, ink) = match row.state {
                Ready => ("已就绪", GOOD),
                Optional => ("按需使用", NOTE),
                NeedsWork => ("待处理", WARNING),
            };
            w.icon(row.icon, 96, y + 19, 19, ink);
            w.label(0, row.title, [117, y + 5, 366, 24], Strong, BODY);
            w.centered(0, label, [535, y + 5, 100, 24], SmallBold, ink);
            w.label(0, &row.detail, [117, y + 29, 522, 25], Small, NOTE);
        }
        w.button(
            RECHECK,
            "重新检查",
            [70, 457, 210, 47],
            SOFTBUTTON,
            I::Refresh,
        );
        let (id, action, icon) = match self.registration {
            None => (SETUP, "查看 OpenSSH 设置", I::Terminal),
            Some(Registration::Absent) => (REGISTER, "接入本机 Codex", I::Braces),
            Some(_) => (RETURN_FORM, "返回配对页", I::Arrow),
        };
        w.button(id, action, [298, 457, 364, 47], MAIN, icon);
    }
}
impl App {
    pub(super) fn check_local(&mut self, refreshed: bool) -> Report {
        let ips = discovery::interfaces();
        if self.page == Page::Client {
            self.client_report(&ips, config::probe(), system::client_ready(), refreshed)
        } else {
            self.service = system::service();
            self.host_report(&ips, self.service, refreshed)
        }
    }

    pub(super) fn host_report(
        &self,
        ips: &[Ipv4Addr],
        service: Service,
        refreshed: bool,
    ) -> Report {
        let network = if self
            .local
            .parse::<Ipv4Addr>()
            .is_ok_and(|ip| ips.contains(&ip))
        {
            Row::new(
                I::Wifi,
                "本机地址",
                format!("已选择 {}，请让主控端使用这个地址。", self.local),
                Ready,
            )
        } else {
            Row::new(
                I::Wifi,
                "本机地址",
                "当前地址不可用，请返回共享页刷新并重新选择。",
                NeedsWork,
            )
        };
        let scope = if self
            .folder
            .as_ref()
            .is_some_and(|dir| Workspace::with_access(dir.clone(), self.access).is_err())
        {
            Row::new(
                I::Folder,
                "基础共享范围",
                "文件夹已不可用或不符合共享范围，请重新选择。",
                NeedsWork,
            )
        } else if self.access.powershell && crate::powershell::executable().is_err() {
            Row::new(
                I::Terminal,
                "项目权限",
                "本机未找到 Windows PowerShell，请在项目权限中关闭检查。",
                NeedsWork,
            )
        } else if self.window.as_ref().is_some_and(|t| t.validate().is_err()) {
            Row::new(
                I::Monitor,
                "窗口协作",
                "窗口已经变化，请重新选择。",
                NeedsWork,
            )
        } else if self.window.is_some() {
            Row::new(
                I::Shield,
                "本次共享范围",
                format!("{} · 应用协作", self.scope_label().replace('\n', " · ")),
                Ready,
            )
        } else if self.folder.is_some() || self.hostname {
            Row::new(
                I::Shield,
                "本次共享范围",
                if self.hostname && self.folder.is_some() && self.access.powershell {
                    format!("{}  ·  电脑名", self.scope_label().replace('\n', "  ·  "))
                } else {
                    self.scope_label().replace('\n', "  ·  ")
                },
                Ready,
            )
        } else if service == Service::Running {
            Row::new(
                I::Shield,
                "基础共享范围",
                "尚未选择电脑名、窗口或文件夹。仅使用系统账号可跳过。",
                Optional,
            )
        } else {
            Row::new(
                I::Shield,
                "基础共享范围",
                "请选择应用、文件夹或允许读取电脑名。",
                NeedsWork,
            )
        };
        let discovery = if self.announce {
            Row::new(
                I::Radio,
                "局域网发现",
                "配对期间允许局域网发现。找不到设备时可手填 IP。",
                Ready,
            )
        } else {
            Row::new(
                I::Radio,
                "局域网发现",
                "已关闭自动发现。请在主控端手动输入本机 IP。",
                Optional,
            )
        };
        let ssh = if service == Service::Running {
            Row::new(
                I::Terminal,
                "OpenSSH 服务",
                "服务正在运行，账号权限仍需在主控端验证。",
                Ready,
            )
        } else {
            Row::new(
                I::Terminal,
                "OpenSSH 服务",
                format!("{}。源码编辑和项目检查无需 SSH。", service.summary()),
                Optional,
            )
        };
        Report {
            rows: [network, discovery, scope, ssh],
            registration: None,
            refreshed,
        }
    }

    pub(super) fn client_report(
        &self,
        ips: &[Ipv4Addr],
        registration: Registration,
        client_ready: bool,
        refreshed: bool,
    ) -> Report {
        let network = if ips.is_empty() {
            Row::new(
                I::Wifi,
                "本机网络",
                "未找到局域网 IPv4 地址，请连接网络后重试。",
                NeedsWork,
            )
        } else if self.scan_error {
            Row::new(
                I::Wifi,
                "本机网络",
                "自动发现暂时不可用，可手动填写对方的 IP。",
                Optional,
            )
        } else {
            Row::new(
                I::Wifi,
                "本机网络",
                format!(
                    "本机有 {} 个局域网地址，当前发现 {} 台待配对电脑。",
                    ips.len(),
                    self.found.len()
                ),
                Ready,
            )
        };
        let (state, hint) = match registration {
            Registration::Ready => (Ready, "配置指向当前程序。刚刚接入时请重启 Codex。"),
            Registration::Absent => (NeedsWork, "没有找到 lan_desktop_rust，可点下方按钮接入。"),
            Registration::Disabled => (NeedsWork, "该服务已停用，请在 Codex 的 MCP 设置中核对。"),
            Registration::Conflict => (NeedsWork, "同名配置的路径或参数不符，请检查旧版程序配置。"),
            Registration::Unreadable => (NeedsWork, "无法读取或解析本机配置，请检查文件和权限。"),
        };
        let codex = Row::new(I::Braces, "Codex 配置", hint, state);
        let target = self.target.trim().parse::<Ipv4Addr>().ok();
        let (state, hint) = match target {
            None if self.target.trim().is_empty() => {
                (NeedsWork, "请选择或填写被控端 IP，并输入四位配对码。")
            }
            Some(ip) if ips.contains(&ip) => {
                (NeedsWork, "填写的是本机地址，请改用被控电脑上显示的 IP。")
            }
            Some(ip) if discovery::valid_peer(ip, ips) => {
                if wire::valid_pin(&self.code) {
                    (Ready, "地址与四位码格式正确，有效性将在配对时确认。")
                } else {
                    (NeedsWork, "请填写四位数字，保留开头的 0。")
                }
            }
            _ => (NeedsWork, "请使用另一台电脑显示的局域网 IPv4 地址。"),
        };
        let pairing = Row::new(I::Key, "配对信息", hint, state);
        let (state, hint) = if !self.precheck {
            (
                Optional,
                if client_ready {
                    "客户端已安装。本次没有勾选配对时验证 SSH。"
                } else {
                    "未安装客户端。源码编辑和项目检查无需 SSH。"
                },
            )
        } else if !client_ready {
            (NeedsWork, "缺少 OpenSSH 客户端，请检查 Windows 可选功能。")
        } else if self.user.trim().is_empty() && Account::port_number(&self.port).is_ok() {
            (
                Ready,
                "账号留空时会先询问是否使用同名账号，仍需已有登录授权。",
            )
        } else if Account::fields(&self.user, &self.port).is_err() {
            (NeedsWork, "检查远端账号格式和端口范围（1–65535）。")
        } else {
            (Ready, "客户端及填写格式正常。尚未验证远端登录权限。")
        };
        let ssh = Row::new(I::Terminal, "SSH 验证准备", hint, state);
        Report {
            rows: [network, codex, pairing, ssh],
            registration: Some(registration),
            refreshed,
        }
    }
}
