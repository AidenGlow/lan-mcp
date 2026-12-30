//! 统一的悬浮导航、主面板与设备卡片。坐标为 96 DPI 下的逻辑像素。
use super::*;
use ui::{
    ACCENT, ACTION_ICON, ACTIVE, BODY, CREAM, DANGER, DIGITS, ERROR, Font::*, GOOD, Icon as I,
    MAIN, MINT, NAV, NORMAL, NOTE, PATH, QUIET, SHELL_ICON, SOFTBUTTON,
};

const DEVICE: ui::Box4 = [70, 199, 179, 218];
const OPTIONS: ui::Box4 = [267, 199, 395, 218];
const PRIMARY: ui::Box4 = [70, 447, 179, 46];
const SYSTEM: ui::Box4 = [267, 435, 189, 70];
const DETAIL: ui::Box4 = [473, 435, 189, 70];

impl App {
    pub(super) fn candidates(&self) -> String {
        if self.scan_error {
            "发现不可用".into()
        } else if self.found.is_empty() {
            "正在发现设备".into()
        } else {
            format!("发现 {} 台电脑", self.found.len())
        }
    }
    pub(super) fn scope_label(&self) -> &'static str {
        if self.folder.is_none() && self.window.is_some() {
            return if self.hostname {
                "电脑名和窗口\n配对时选权限"
            } else {
                if self.window.as_ref().is_some_and(|s| s.items().is_empty()) {
                    "仅启动应用\n配对时选权限"
                } else {
                    "应用协作\n配对时选权限"
                }
            };
        }
        if self.folder.is_some() && self.access.powershell {
            return match (self.access.documents, self.access.sources) {
                (true, true) => "文档和源码读写\n含 PowerShell 检查",
                (true, false) => "文档读写\n含 PowerShell 检查",
                (false, true) => "源码读写\n含 PowerShell 检查",
                _ => "文件夹只读\n含 PowerShell 检查",
            };
        }
        if self.folder.is_some() && self.access.sources {
            return match (self.access.documents, self.hostname) {
                (true, true) => "文档和源码读写\n另含电脑名",
                (true, false) => "文档和源码读写\n项目共享权限",
                (false, true) => "源码读写\n另含电脑名",
                _ => "源码读写\n项目共享权限",
            };
        }
        match (self.hostname, self.folder.is_some(), self.access.documents) {
            (false, false, _) => "未选择\n基础共享权限",
            (true, false, _) => "仅电脑名\n基础共享权限",
            (true, true, true) => "文档读写\n另含电脑名",
            (true, true, false) => "文件夹只读\n另含电脑名",
            (false, true, true) => "文档读写\n基础共享权限",
            (false, true, false) => "文件夹只读\n基础共享权限",
        }
    }
    pub(super) fn countdown(&self) {
        if let Some(deadline) = self.deadline {
            let secs = deadline
                .saturating_duration_since(Instant::now())
                .as_secs_f32()
                .ceil() as u32;
            let (label, duration) = if self.page == Page::Waiting {
                ("配对码有效期", wire::PIN_LIFETIME)
            } else {
                ("等待授权", wire::DECISION)
            };
            self.w.set(
                CLOCK,
                &format!("{label}   {:02}:{:02}", secs / 60, secs % 60),
            );
            let percent = (u64::from(secs) * 100)
                .div_ceil(duration.as_secs())
                .min(100);
            self.w.set(TIME_LEFT, &format!("{percent}%"));
            if secs == 0 {
                self.w.enabled(ALLOW, false);
                if self.page == Page::Waiting {
                    self.w.set(PAGE_TITLE, "配对码已过期");
                    self.w.set(STATUS, "如需再次配对，请重新开始共享。");
                    self.w.set(PIN_HINT, "本次配对码已失效");
                    self.w.set(PIN, "----");
                } else if self.page == Page::Incoming && self.decision.is_some() {
                    self.w.set(PAGE_TITLE, "确认已超时");
                    self.w.set(STATUS, "本次请求已失效，请让对方重新配对。");
                }
            }
        }
    }
    fn header(&mut self) {
        let w = &mut self.w;
        w.titlebar();
        match self.page {
            Page::Host | Page::Client => {
                let (l, r) = if self.page == Page::Host {
                    (ACTIVE, NAV)
                } else {
                    (NAV, ACTIVE)
                };
                w.button(HOST, "被控端", [254, 23, 106, 36], l, I::Monitor);
                w.button(CLIENT, "主控端", [372, 23, 106, 36], r, I::Laptop);
                w.button(
                    HISTORY,
                    "操作记录",
                    [493, 23, 36, 36],
                    SHELL_ICON,
                    I::History,
                );
                if self.page == Page::Host {
                    let quick_ssh = self.service == Service::Running && self.folder.is_none();
                    let (x, width) = if quick_ssh {
                        (249, 96)
                    } else if self.folder.is_some() {
                        (249, 132)
                    } else {
                        (392, 132)
                    };
                    let icon = if self.window.is_some() {
                        I::Check
                    } else {
                        I::Monitor
                    };
                    let label = match (self.window.is_some(), quick_ssh) {
                        (true, _) if self.window.as_ref().is_some_and(|s| s.items().is_empty()) => {
                            "仅启动"
                        }
                        (true, _) if self.window.as_ref().is_some_and(|s| s.items().len() > 1) => {
                            "多窗口"
                        }
                        (true, true) => "已选窗",
                        (true, false) => "已选窗口",
                        (false, true) => "选窗口",
                        (false, false) => "窗口协作",
                    };
                    w.button(
                        WINDOWS,
                        label,
                        [x, 108, width, 38],
                        if self.window.is_some() {
                            MAIN
                        } else {
                            SOFTBUTTON
                        },
                        icon,
                    );
                    if self.folder.is_some() {
                        w.button(
                            VERSIONS,
                            "文件版本",
                            [392, 108, 132, 38],
                            SOFTBUTTON,
                            I::History,
                        )
                    }
                    let x = if quick_ssh { 352 } else { 535 };
                    w.button(CHECKS, "连接检查", [x, 108, 127, 38], SOFTBUTTON, I::Shield);
                } else {
                    w.button(
                        DEVICES,
                        "设备管理",
                        [392, 108, 132, 38],
                        SOFTBUTTON,
                        I::Monitor,
                    );
                    w.button(
                        CHECKS,
                        "连接检查",
                        [535, 108, 127, 38],
                        SOFTBUTTON,
                        I::Shield,
                    );
                }
            }
            Page::Setup => w.button(HOST, "返回共享页", [297, 23, 138, 36], ACTIVE, I::Left),
            _ => {
                let (side, glyph) = if self.page.client() {
                    ("主控端", I::Laptop)
                } else {
                    ("被控端", I::Monitor)
                };
                w.icon(glyph, 335, 41, 17, ACCENT);
                w.centered(0, side, [347, 25, 60, 32], SmallBold, ACCENT);
                if matches!(self.page, Page::Sharing | Page::Connected) {
                    if !self.grant.is_some_and(|g| g.ssh) {
                        w.button(TASKS, "任务", [236, 23, 80, 36], QUIET, I::Timer);
                    }
                    w.button(HISTORY, "操作记录", [414, 23, 114, 36], QUIET, I::History);
                }
            }
        }
        let title = match self.page {
            Page::Host => "共享这台电脑",
            Page::Client => "连接另一台电脑",
            Page::Setup => "OpenSSH 配置",
            Page::Starting => "正在准备共享",
            Page::Connecting => "正在连接",
            Page::Waiting => "等待配对",
            Page::Incoming => "收到连接请求",
            Page::Checking => "等待对方确认",
            Page::Sharing if self.paused => "已暂停协作",
            Page::Sharing => "正在共享",
            Page::Connected if self.paused => "对方已暂停",
            Page::Connected => "已连接",
        };
        let title_width = match self.page {
            Page::Host => 160,
            Page::Connected => 146,
            Page::Sharing => 185,
            _ => 276,
        };
        w.label(PAGE_TITLE, title, [70, 110, title_width, 38], Hero, NORMAL);
        w.label(
            STATUS,
            &self.status,
            [71, 149, 591, 39],
            Small,
            if self.problem { ERROR } else { ui::STATUS },
        );
        let (hint, icon) = match self.page {
            Page::Host | Page::Client | Page::Setup => return,
            Page::Starting | Page::Waiting => (&self.local, I::Wifi),
            Page::Incoming => (&self.address, I::User),
            Page::Sharing | Page::Connected => (&self.address, I::Check),
            _ => (&self.address, I::Monitor),
        };
        if matches!(self.page, Page::Connected | Page::Sharing) {
            let b = if self.page == Page::Sharing {
                [263, 109, 205, 36]
            } else {
                [70, 425, 592, 29]
            };
            let value = self
                .session
                .as_ref()
                .map_or_else(|| "测量延迟中".into(), Session::quality);
            w.centered(QUALITY, &value, b, SmallBold, GOOD);
        }
        w.icon(icon, 498, 127, 18, ACCENT);
        w.label(0, hint, [516, 109, 146, 36], Latin, ACCENT);
    }
    pub(super) fn draw(&mut self) {
        self.w.begin();
        if let Some(panel) = &self.panel {
            panel.draw(&mut self.w, self.page, self.log_is_client, self.paused);
            self.w.finish();
            return;
        }
        self.header();
        match self.page {
            Page::Host => self.host_page(),
            Page::Setup => self.setup_page(),
            Page::Client => self.client_page(),
            Page::Starting | Page::Connecting => self.progress_page(),
            Page::Waiting => self.wait_page(),
            Page::Incoming | Page::Checking => self.confirm_page(),
            Page::Sharing => self.sharing_page(),
            Page::Connected => self.connected_page(),
        }
        self.countdown();
        self.w.finish();
    }
    fn device_card(&mut self, client: bool) {
        let found = self.candidates();
        let w = &mut self.w;
        w.card(DEVICE, true);
        w.label(
            0,
            if client {
                "局域网发现"
            } else {
                "本机地址"
            },
            [89, 208, 108, 32],
            SmallBold,
            BODY,
        );
        w.button(
            REFRESH,
            if client {
                "重新发现设备"
            } else {
                "刷新本机地址"
            },
            [202, 208, 32, 32],
            ACTION_ICON,
            I::Refresh,
        );
        w.matrix(client);
        if client {
            w.centered(
                FOUND,
                &found,
                [79, 374, 161, 34],
                SmallBold,
                if self.scan_error { NOTE } else { ACCENT },
            );
        } else {
            let ips: Vec<_> = self.ips.iter().map(ToString::to_string).collect();
            w.combo(LOCAL, &self.local, [79, 374, 161, 34], &ips, false);
        }
    }
    fn host_page(&mut self) {
        self.device_card(false);
        let scope = self.scope_label();
        let w = &mut self.w;
        if self.service == Service::Running && self.folder.is_none() {
            w.button(
                HOST_SSH,
                "仅共享系统账号",
                [489, 108, 173, 38],
                SOFTBUTTON,
                I::Terminal,
            );
            w.enabled(HOST_SSH, !self.local.is_empty());
        }
        w.card(OPTIONS, false);
        w.check(
            ADVERTISE,
            "配对时允许局域网发现",
            [280, 207, 369, 47],
            self.announce,
            I::Radio,
        );
        w.rule(315, 256, 325);
        w.check(
            HOST_NAME,
            "允许读取电脑名",
            [280, 258, 369, 46],
            self.hostname,
            I::Monitor,
        );
        w.rule(315, 306, 325);
        w.icon(I::Folder, 296, 332, 20, NOTE);
        if let Some(dir) = &self.folder {
            w.label(0, "共享文件夹", [315, 307, 139, 25], Text, BODY);
            w.label(
                0,
                &dir.display().to_string(),
                [315, 335, 326, 22],
                Small,
                PATH,
            );
            w.button(FOLDER, "更换", [498, 307, 67, 28], QUIET, I::Blank);
            w.button(REMOVE, "移除", [568, 307, 75, 28], QUIET, I::Close);
        } else {
            w.label(0, "共享文件夹", [315, 309, 168, 46], Text, BODY);
            w.button(
                FOLDER,
                "选择文件夹",
                [521, 315, 121, 34],
                SOFTBUTTON,
                I::Plus,
            );
        }
        w.rule(315, 358, 325);
        w.icon(I::Braces, 296, 384, 20, NOTE);
        w.label(0, "源码和后台检查", [315, 361, 186, 45], Text, BODY);
        w.button(
            PROJECT,
            "项目权限",
            [521, 367, 121, 34],
            SOFTBUTTON,
            I::Right,
        );
        w.enabled(PROJECT, self.folder.is_some());
        w.button(HOST_BASIC, "开始共享", PRIMARY, MAIN, I::Arrow);
        w.enabled(
            HOST_BASIC,
            !self.local.is_empty()
                && (self.hostname || self.folder.is_some() || self.window.is_some()),
        );
        let service = match self.service {
            Service::Running => "已运行",
            Service::Missing => "未安装",
            Service::Unregistered => "服务未注册",
            Service::Stopped => "已停止",
            Service::Changing => "正在切换",
            Service::Disabled => "已禁用",
            Service::Unknown => "状态未知",
        };
        w.button(
            SETUP,
            &format!("可选 · SSH\n{service} · 分步配置"),
            SYSTEM,
            CREAM,
            I::Right,
        );
        w.label(SCOPE, scope, DETAIL, Metric, MINT);
    }
    fn client_page(&mut self) {
        self.device_card(true);
        let w = &mut self.w;
        w.card(OPTIONS, false);
        let y = if self.precheck { 212 } else { 222 };
        w.label(0, "被控端 IP 地址", [287, y, 200, 22], SmallBold, BODY);
        w.label(0, "四位配对码", [518, y, 124, 22], SmallBold, BODY);
        w.combo(
            DEST,
            &self.target,
            [287, y + 26, 217, 39],
            &self.found,
            true,
        );
        w.edit(
            PIN,
            &self.code,
            [518, y + 26, 124, 39],
            4,
            true,
            "输入配对码",
        );
        let toggle_y = if self.precheck { 285 } else { 311 };
        w.check(
            PRECHECK,
            "配对时验证 SSH（可选）",
            [280, toggle_y, 369, 42],
            self.precheck,
            I::Key,
        );
        if self.precheck {
            w.label(0, "远端账号", [287, 333, 98, 22], SmallBold, BODY);
            w.button(SAME_NAME, "填同名账号", [386, 328, 118, 29], QUIET, I::User);
            w.label(0, "SSH 端口", [518, 333, 124, 22], SmallBold, BODY);
            w.edit(
                USER,
                &self.user,
                [287, 359, 217, 40],
                64,
                false,
                "留空可确认使用同名账号",
            );
            w.edit(PORT, &self.port, [518, 359, 124, 40], 5, true, "22");
        } else {
            w.rule(287, 303, 355);
            w.label(
                0,
                "源码编辑和 PowerShell 检查无需 SSH。",
                [315, 356, 327, 30],
                Small,
                NOTE,
            );
        }
        w.button(
            PAIR,
            if self.precheck {
                "配对并验证"
            } else if self.target.parse().is_ok_and(|ip| self.devices.known(ip)) {
                "重新配对"
            } else {
                "开始配对"
            },
            PRIMARY,
            MAIN,
            I::Arrow,
        );
        if system::client_ready() {
            w.label(0, "已安装\nOpenSSH 客户端", SYSTEM, Metric, CREAM);
        } else {
            w.button(
                CLIENT_FEATURES,
                "可选 · SSH\n未安装 · 点击安装",
                SYSTEM,
                CREAM,
                I::Right,
            );
        }
        w.button(
            REGISTER,
            "接入 Codex\n本机只需配置一次",
            DETAIL,
            MINT,
            I::Right,
        );
    }
    fn setup_page(&mut self) {
        let w = &mut self.w;
        let ready = self.service == Service::Running;
        w.icon(I::Terminal, 82, 216, 20, ACCENT);
        w.label(0, "被控端服务", [104, 201, 184, 29], Strong, NORMAL);
        w.label(
            0,
            self.service.summary(),
            [341, 202, 321, 26],
            Small,
            if ready { GOOD } else { NOTE },
        );
        w.label(0, self.service.hint(), [104, 230, 558, 26], Small, NOTE);
        w.button(
            START_SETUP,
            if ready {
                "检查服务响应"
            } else {
                "分步配置"
            },
            [104, 263, 156, 36],
            MAIN,
            I::Shield,
        );
        w.enabled(
            START_SETUP,
            !matches!(self.service, Service::Unknown | Service::Changing),
        );
        if ready {
            w.button(
                SCOPE_SSH,
                "限制入站范围",
                [270, 263, 145, 36],
                SOFTBUTTON,
                I::Lock,
            );
            w.button(
                STOP_SSH,
                "停止服务",
                [424, 263, 124, 36],
                SOFTBUTTON,
                I::Stop,
            );
        } else {
            w.button(
                SETTINGS,
                &format!("Windows {}", self.service.settings_label()),
                [272, 263, 205, 36],
                SOFTBUTTON,
                I::Launch,
            );
        }
        w.button(REFRESH, "检查", [556, 263, 106, 36], QUIET, I::Refresh);
        w.rule(70, 311, 592);
        w.icon(I::Lock, 82, 334, 20, ACCENT);
        w.label(0, "登录授权", [104, 320, 295, 28], Strong, NORMAL);
        if ready {
            w.button(KEY_INFO, "查看主机指纹", [481, 315, 181, 33], QUIET, I::Key);
        }
        w.label(
            0,
            "安装和启动服务后，仍需核对主机密钥和账号公钥。配对码仅用于本次协作。关闭窗口不会自动停止系统服务。",
            [104, 350, 551, 43],
            Small,
            NOTE,
        );
        w.icon(I::Laptop, 82, 413, 20, ACCENT);
        w.label(0, "主控端验证", [104, 399, 357, 28], Strong, NORMAL);
        w.label(
            0,
            "首次登记主机身份时，两端分别确认。账号登录授权另行管理。",
            [104, 428, 558, 23],
            Small,
            NOTE,
        );
        w.button(
            HOST_SSH,
            "仅共享系统账号",
            [70, 462, 382, 46],
            MAIN,
            I::Arrow,
        );
        w.enabled(HOST_SSH, ready && !self.local.is_empty());
        w.button(
            GUIDE,
            "微软设置说明",
            [470, 462, 192, 46],
            SOFTBUTTON,
            I::Launch,
        );
    }
    fn summary(&self) -> String {
        let Some(mut grant) = self.grant else {
            return String::new();
        };
        if grant.window
            && matches!(self.page, Page::Sharing | Page::Connected)
            && !self.paused
            && !self.active_window_rights().any()
        {
            grant.window = false;
            if !grant.any() {
                return "当前没有开放操作权限".into();
            }
        }
        grant.summary()
    }
    pub(super) fn can_confirm_window(&self) -> bool {
        self.grant
            .is_some_and(|g| g.hostname || g.files != crate::tools::Files::Off)
            || self
                .window
                .as_ref()
                .is_some_and(|t| self.rights.for_selection(t).any())
    }
    fn permission_line(&self) -> String {
        if self.grant.is_some_and(|g| g.ssh) {
            "可单独登记主机。执行命令和读写文件需账号授权，断开不会撤销系统权限。".into()
        } else if let Some(folder) = &self.folder {
            if let Some(t) = &self.window {
                format!("{}  ·  {}", t.label(), folder.display())
            } else {
                folder.display().to_string()
            }
        } else {
            if self.grant.is_some_and(|g| g.window) {
                self.window
                    .as_ref()
                    .map_or_else(|| "窗口权限由被控端在配对时选择。".into(), |t| t.label())
            } else {
                "仅允许读取电脑名，不共享文件夹或桌面。".into()
            }
        }
    }
    fn grant_summary(&mut self, y: i32) {
        let (title, note) = (self.summary(), self.permission_line());
        let path =
            (self.folder.is_some() || self.window.is_some()) && !self.grant.is_some_and(|g| g.ssh);
        let w = &mut self.w;
        w.centered(
            0,
            &title,
            [77, y, 578, 27],
            if title.chars().count() > 31 {
                SmallBold
            } else {
                Strong
            },
            NORMAL,
        );
        w.centered(
            0,
            &note,
            [76, y + 28, 580, 34],
            Small,
            if path { PATH } else { NOTE },
        );
    }
    fn progress_page(&mut self) {
        let w = &mut self.w;
        w.card([70, 199, 592, 223], true);
        w.icon(I::Radio, 366, 264, 40, ACCENT);
        w.centered(
            0,
            if self.page == Page::Starting {
                "正在生成一次性配对码"
            } else {
                "正在建立局域网连接"
            },
            [76, 304, 580, 29],
            Heading,
            NORMAL,
        );
        w.centered(0, "请保持两端程序运行", [76, 343, 580, 26], Text, NOTE);
        w.button(STOP, "取消", [269, 457, 194, 47], SOFTBUTTON, I::Close);
    }
    fn wait_page(&mut self) {
        let w = &mut self.w;
        w.centered(
            PIN_HINT,
            "在主控端输入四位配对码",
            [78, 194, 576, 33],
            Heading,
            NORMAL,
        );
        w.centered(PIN, &self.code, [76, 230, 580, 93], Code, DIGITS);
        w.centered(CLOCK, "", [76, 328, 580, 27], Small, ui::COUNTDOWN);
        w.label(TIME_LEFT, "", [181, 360, 370, 6], Small, ui::TRACK);
        self.grant_summary(380);
        self.w
            .button(STOP, "停止共享", [219, 457, 294, 47], DANGER, I::Stop);
    }
    pub(super) fn active_window_rights(&self) -> WindowRights {
        match self.page {
            Page::Sharing => self
                .session
                .as_ref()
                .map(Session::window_rights)
                .unwrap_or_default(),
            Page::Connected => self
                .peer
                .as_ref()
                .map(Peer::window_rights)
                .unwrap_or_default(),
            _ => WindowRights::default(),
        }
    }
    fn window_items(rights: WindowRights) -> [(i32, &'static str, bool, I); 10] {
        [
            (INSPECT, "查看与识别", rights.inspect, I::Monitor),
            (PERMIT_LOCATE, "控件定位", rights.locate, I::Radio),
            (PERMIT_TURN, "文档翻页", rights.document_scroll, I::Down),
            (
                PERMIT_SCREENSHOT,
                "窗口截图",
                rights.screenshot,
                I::CopyText,
            ),
            (PERMIT_MANAGE, "调整窗口", rights.manage_window, I::Launch),
            (PERMIT_CONTROLS, "操作控件", rights.controls, I::Pen),
            (PERMIT_POINTER, "移动指针", rights.pointer, I::Arrow),
            (PERMIT_TEXT, "填写文本", rights.text, I::Braces),
            (PERMIT_CALC, "打开计算器", rights.calculator, I::Plus),
            (PERMIT_NOTE, "打开记事本", rights.notepad, I::Pen),
        ]
    }
    fn rights_summary(rights: WindowRights) -> (String, String) {
        let entries = Self::window_items(rights);
        let names = |selected: bool| {
            let count = entries
                .iter()
                .filter(|(_, _, on, _)| *on == selected)
                .count();
            let short = [
                "识别",
                "定位",
                "翻页",
                "截图",
                "窗口",
                "控件",
                "指针",
                "填表",
                "计算器",
                "记事本",
            ];
            entries
                .iter()
                .enumerate()
                .filter_map(|(index, (_, label, on, _))| {
                    (*on == selected).then_some(if count > 6 { short[index] } else { *label })
                })
                .collect::<Vec<_>>()
                .join("、")
        };
        let direct = names(true);
        let closed = names(false);
        (
            format!("已开启　{direct}"),
            if closed.is_empty() {
                "本次连接已开启全部十项权限".to_owned()
            } else {
                format!("已关闭　{closed}")
            },
        )
    }
    fn window_confirm(&mut self) {
        let Some(t) = self.window.as_ref() else {
            return;
        };
        let title = self.summary();
        let target = self.permission_line();
        let rights = self.rights.for_selection(t);
        let active =
            self.decision.is_some() && self.deadline.is_some_and(|until| Instant::now() < until);
        let can_allow = self.can_confirm_window();
        let w = &mut self.w;
        w.card([70, 187, 592, 75], true);
        w.label(0, "核对两端指纹", [96, 191, 270, 23], SmallBold, NORMAL);
        w.centered(CLOCK, "", [429, 191, 211, 23], Small, ui::COUNTDOWN);
        w.centered(0, &self.mark, [81, 214, 570, 36], Print, ACCENT);
        w.label(TIME_LEFT, "", [142, 251, 448, 4], Small, ui::TRACK);
        w.centered(
            0,
            &format!("{title}  ·  {target}"),
            [76, 264, 580, 22],
            Small,
            PATH,
        );
        let items = Self::window_items(rights);
        let count = items.iter().filter(|(_, _, on, _)| *on).count();
        let has_target = !t.items().is_empty();
        let interactive = t.interactive() && rights.inspect;
        for (i, (id, text, on, icon)) in items.into_iter().enumerate() {
            let enabled = match id {
                INSPECT => t.supports_inspection(),
                PERMIT_LOCATE | PERMIT_TURN | PERMIT_CONTROLS | PERMIT_POINTER | PERMIT_TEXT => {
                    interactive
                }
                PERMIT_CALC => crate::desktop::Builtin::Calculator.available(),
                PERMIT_NOTE => crate::desktop::Builtin::Notepad.available(),
                _ => has_target,
            };
            let index = if i < 8 { i } else { i + 1 } as i32;
            w.check(
                id,
                text,
                [70 + 199 * (index % 3), 288 + 35 * (index / 3), 193, 33],
                on,
                icon,
            );
            w.enabled(id, active && enabled);
        }
        w.centered(
            0,
            &format!("已开启  {count} / 10"),
            [470, 358, 192, 33],
            SmallBold,
            GOOD,
        );
        w.centered(0, "仅启动，不共享新窗口", [470, 393, 192, 33], Small, NOTE);
        let note = if !has_target {
            "本次未选窗口。只会启动勾选的应用，不会读取或操作它。"
        } else if !t.interactive() {
            "所选应用仅支持截图与窗口调整。截图会发送给主控端和 AI。"
        } else if !rights.inspect && !rights.screenshot {
            "先选「查看与识别」可开启定位、翻页、操作控件、指针和填写。"
        } else if rights.pointer {
            "移动指针会使用本机鼠标。截图会发送给 AI，填写只用于指定空白框。"
        } else if rights.manage_window {
            "调整窗口可切换前台和左右分屏。勾选截图会将窗口画面发给 AI。"
        } else {
            "截图会发送给 AI。操作控件可点击或调节滑块，填写仅限指定空白框。"
        };
        w.label(0, note, [79, 428, 580, 24], Small, NOTE);
        w.button(DENY, "拒绝", [476, 457, 186, 47], DANGER, I::Close);
        w.button(
            ALLOW,
            if rights.any() {
                "指纹一致，按所选权限连接"
            } else if can_allow {
                "按其他权限连接，不共享窗口"
            } else {
                "请先选择本次权限"
            },
            [70, 457, 388, 47],
            MAIN,
            I::Check,
        );
        w.enabled(DENY, active);
        w.enabled(ALLOW, active && can_allow);
    }
    fn confirm_page(&mut self) {
        let on_host = self.page == Page::Incoming;
        if on_host && self.grant.is_some_and(|g| g.window) && self.window.is_some() {
            self.window_confirm();
            return;
        }
        let w = &mut self.w;
        w.card([70, 195, 592, 143], true);
        w.centered(
            0,
            "请核对两台电脑的连接指纹",
            [85, 207, 562, 32],
            Strong,
            NORMAL,
        );
        w.centered(0, &self.mark, [78, 242, 576, 43], Print, ACCENT);
        w.centered(CLOCK, "", [85, 290, 562, 26], Small, ui::COUNTDOWN);
        w.label(TIME_LEFT, "", [142, 318, 448, 6], Small, ui::TRACK);
        if on_host {
            self.grant_summary(343);
            let w = &mut self.w;
            w.centered(
                0,
                if self.grant.is_some_and(|g| g.window) {
                    "窗口权限由被控端选择。未授权项目不可用。"
                } else if self.grant.is_some_and(|g| g.access().sources) {
                    "可直接修改上述项目的源码。文件和检查结果可能发送给 AI 模型。"
                } else {
                    "授权后的文件和工具输出可能会发送给 AI 模型。"
                },
                [76, 410, 580, 27],
                Small,
                NOTE,
            );
            w.button(DENY, "拒绝", [476, 457, 186, 47], DANGER, I::Close);
            w.button(
                ALLOW,
                "指纹一致，允许本次连接",
                [70, 457, 388, 47],
                MAIN,
                I::Check,
            );
            w.enabled(DENY, self.decision.is_some());
            w.enabled(ALLOW, self.decision.is_some());
        } else {
            w.centered(0, "等待对方授权", [77, 353, 578, 30], Strong, NORMAL);
            w.centered(
                0,
                "如已选择 SSH，配对后将分步核对主机和账号。",
                [76, 388, 580, 30],
                Text,
                NOTE,
            );
            w.button(STOP, "断开连接", [219, 457, 294, 47], DANGER, I::Stop);
        }
    }
    fn sharing_page(&mut self) {
        self.rights = self.active_window_rights();
        let rights = if self.paused {
            self.session
                .as_ref()
                .map(|s| s.local_queue().window_rights())
                .unwrap_or_default()
        } else {
            self.rights
        };
        let basic = self.grant.is_some_and(|g| !g.ssh);
        let w = &mut self.w;
        w.card([70, 199, 592, 223], false);
        w.icon(
            if self.paused { I::Pause } else { I::Shield },
            366,
            240,
            33,
            GOOD,
        );
        w.centered(
            0,
            if self.paused {
                "继续后恢复以下权限"
            } else {
                "本次共享权限"
            },
            [76, 267, 580, 33],
            Heading,
            NORMAL,
        );
        if rights.any() {
            w.button(
                END_WINDOW,
                "撤销应用授权",
                [459, 219, 186, 38],
                SOFTBUTTON,
                I::Close,
            );
        }
        self.grant_summary(301);
        if rights.any() {
            let (direct, closed) = Self::rights_summary(rights);
            self.w.centered(
                PERMISSION_SUMMARY,
                &direct,
                [76, 363, 580, 25],
                SmallBold,
                GOOD,
            );
            self.w.centered(0, &closed, [76, 389, 580, 25], Small, NOTE);
        } else {
            self.w.centered(
                0,
                if self.paused {
                    "新的读取、写入和检查均已暂停，连接仍然保留"
                } else if self.grant.is_some_and(|g| g.window) {
                    "窗口权限已关闭。需要时请重新配对并选择权限。"
                } else {
                    "屏幕、键盘和鼠标均未共享"
                },
                [76, 380, 580, 26],
                Small,
                GOOD,
            );
        }
        if basic {
            let versions = self
                .grant
                .is_some_and(|g| g.access().documents || g.access().sources);
            if versions {
                self.w.button(
                    VERSIONS,
                    "文件版本",
                    [70, 457, 163, 47],
                    SOFTBUTTON,
                    I::History,
                );
            }
            self.w.button(
                PAUSE,
                if self.paused {
                    "继续协作"
                } else {
                    "暂停协作"
                },
                if versions {
                    [246, 457, 194, 47]
                } else {
                    [70, 457, 284, 47]
                },
                MAIN,
                if self.paused { I::Play } else { I::Pause },
            );
            self.w.button(
                STOP,
                "停止共享",
                if versions {
                    [452, 457, 210, 47]
                } else {
                    [368, 457, 294, 47]
                },
                DANGER,
                I::Stop,
            );
        } else {
            self.w
                .button(KEY_INFO, "核对 SSH 指纹", [70, 457, 284, 47], MAIN, I::Key);
            self.w
                .button(STOP, "停止共享", [368, 457, 294, 47], DANGER, I::Stop);
        }
    }
    fn connected_page(&mut self) {
        let label = self.summary();
        let ssh = self.grant.is_some_and(|g| g.ssh);
        let receipt = self.receipt();
        let rights = self.active_window_rights();
        self.rights = rights;
        let interactive = rights.any();
        let (direct, closed) = Self::rights_summary(rights);
        let w = &mut self.w;
        w.centered(
            RECEIPT,
            receipt,
            [220, 109, 100, 36],
            SmallBold,
            if self.queries > 0 && !self.waiting_for_query {
                GOOD
            } else {
                NOTE
            },
        );
        w.button(
            COPY_TEST,
            "复制测试提示词",
            [326, 108, 151, 38],
            SOFTBUTTON,
            I::CopyText,
        );
        w.card([70, 199, 592, 223], false);
        w.icon(I::Shield, 102, 234, 21, GOOD);
        w.label(
            0,
            &label,
            [125, 206, 373, 54],
            if label.chars().count() > 20 {
                SmallBold
            } else {
                Strong
            },
            NORMAL,
        );
        w.button(STOP, "断开连接", [510, 216, 130, 36], DANGER, I::Stop);
        w.rule(92, 268, 548);
        if ssh {
            w.label(0, "远端 Windows 账号", [92, 281, 209, 23], SmallBold, BODY);
            if !self.verified {
                w.button(
                    SAME_NAME,
                    "填入同名账号",
                    [305, 275, 160, 33],
                    QUIET,
                    I::User,
                );
            }
            w.label(0, "SSH 端口", [484, 281, 155, 23], SmallBold, BODY);
            w.edit(
                USER,
                &self.user,
                [92, 312, 375, 42],
                64,
                false,
                "留空可确认使用同名账号",
            );
            w.edit(PORT, &self.port, [484, 312, 156, 42], 5, true, "22");
            w.enabled(USER, !self.verified);
            w.enabled(PORT, !self.verified);
            if self.verified {
                w.button(
                    FORGET,
                    "停止提供账号信息",
                    [70, 457, 365, 47],
                    SOFTBUTTON,
                    I::Close,
                );
            } else {
                w.button(
                    TRUST_HOST,
                    "只登记主机",
                    [70, 457, 163, 47],
                    SOFTBUTTON,
                    I::Shield,
                );
                w.button(VERIFY, "分步验证 SSH", [245, 457, 190, 47], MAIN, I::Arrow);
            }
            let (msg, tone) = if self.verified {
                (
                    "账号已验证，Codex 可获取连接信息。独立 SSH 权限由系统管理。",
                    GOOD,
                )
            } else {
                (
                    "只登记主机无需账号。分步验证也可首次登记，登录需独立授权。",
                    NOTE,
                )
            };
            w.label(0, msg, [92, 362, 548, 43], Small, tone);
        } else {
            w.centered(
                0,
                if self.paused {
                    "等待被控端继续协作"
                } else if interactive {
                    "本次应用权限"
                } else if self.grant.is_some_and(|g| g.window) {
                    "窗口权限已关闭"
                } else if self.grant.is_some_and(Grant::project) {
                    "项目已连接"
                } else {
                    "按授权范围协作"
                },
                [90, 291, 552, 34],
                Heading,
                NORMAL,
            );
            if interactive && !self.paused {
                w.centered(
                    PERMISSION_SUMMARY,
                    &direct,
                    [85, 335, 562, 26],
                    SmallBold,
                    GOOD,
                );
                w.centered(0, &closed, [85, 363, 562, 26], Small, NOTE);
            } else {
                w.centered(
                    0,
                    if self.paused {
                        "连接已保留。暂停期间不能读取、写入或发起检查。"
                    } else if self.grant.is_some_and(|g| g.window) {
                        "没有开放窗口权限，其他权限按本次选择执行。"
                    } else if self.grant.is_some_and(Grant::project) {
                        "让 Codex 先查看授权，再处理项目。无需 SSH，不占用键鼠。"
                    } else {
                        "可使用已授权的电脑名或文档工具。本次未开放系统账号、键盘和鼠标。"
                    },
                    [90, 334, 552, 57],
                    Text,
                    NOTE,
                );
            }
            w.label(
                0,
                "在 Codex 中调用 CommandList 查看权限",
                [70, 457, 366, 47],
                Small,
                NOTE,
            );
        }
        w.button(
            REGISTER,
            "接入本机 Codex",
            [453, 457, 209, 47],
            SOFTBUTTON,
            I::Braces,
        );
    }
}
