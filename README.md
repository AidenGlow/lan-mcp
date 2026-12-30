# 远控 MCP

在主控电脑上用 Codex 处理另一台 Windows 电脑里共享的项目和应用。两端运行同一个 Rust EXE，只有主控电脑需要 Codex。

Remote collaboration for Windows over a LAN. Codex on one computer can work with the project folder and application windows that a person shares on the other.

**Windows 10 / 11 x64 · 便携单文件 · v2.0.0-alpha.13 预发布版** · [MIT 许可证](LICENSE) · [Code signing policy](CODE_SIGNING.md) · [隐私与移除](PRIVACY.md)

[下载 EXE](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/lan-mcp.exe) · [下载含离线试用页的 ZIP](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/lan-mcp-windows-x64.zip) · [SHA-256 校验](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/SHA256SUMS.txt) · [发布说明](https://github.com/AidenGlow/lan-mcp/releases/tag/v2.0.0-alpha.13) · [完整文档](rust/README.md)

![左侧为被控端共享页，右侧为主控端配对页。图中使用示例数据](rust/docs/alpha13-overview.png)

## 第一次连接

1. **主控端**把 EXE 放在固定位置，双击并切换到「主控端」。点「接入 Codex」，确认后完全退出并重新打开 Codex。保持主控端程序运行。
2. **被控端**运行同一版本。可以选择项目文件夹，或者点「选窗口」，选择 1 到 6 个窗口，点「开始共享」。
3. **主控端**选择自动发现的设备或填入 IP，输入对方显示的四位码。首次试用可保持「配对时验证 SSH」关闭。
4. **两端核对指纹**。被控端勾选本次需要的权限并同意连接。已勾选的操作在本次连接内直接执行，未勾选的直接拒绝。Codex 自身的工具审批设置照常生效。

只想验证连接时，可以对主控端 Codex 说下面这句话。

> 用 lan_desktop_rust 的 CommandList 检查这次配对。告诉我哪些功能可以使用，不要读取文件、截图或修改任何内容。

## 能做什么

| 场景 | 功能 |
| --- | --- |
| 处理项目 | 在指定文件夹内搜索、查看、编辑支持的文本与源码，预览差异并恢复会话内的版本 |
| 后台检查 | 使用内置 PowerShell 检查、异步项目统计和文件搜索。无需移动鼠标 |
| 操作窗口 | 按编号选择已共享的目标，识别控件、截图、翻页、最小化、还原、左右分屏或请求切换到前台 |
| 填写表单 | 点击、勾选、调节标准滑块，并向支持的空白备注或项目名等字段填入文字 |
| 连接管理 | 支持设备发现、配对、延迟检查、暂停、撤销及本次会话的操作记录 |

![窗口选择和配对授权。右图展示全部开关，实际默认关闭](rust/docs/alpha13-rights-overview.png)

**不想占用鼠标时，保持「移动指针」关闭。** 窗口操作依赖应用提供的标准控件。移动指针只适用于前台窗口内的可用控件，启动应用仅限分别授权的计算器和记事本。新窗口不会自动加入共享。没有整桌面接管、通用按键注入或任意拖放。

基础协作不需要 OpenSSH。编译、自定义命令和脚本需要独立的 Windows SSH 账号登录授权。配对码不会授予系统登录权限，应用断开也不会终止另行建立的 SSH 会话。

## 试用与构建

下载 ZIP 并解压，按[试用说明](rust/docs/first-run.txt)在 Chrome 或 Edge 打开包内的 `离线试用页.html`。只共享这个测试窗口即可体验滑块、空白备注和截图。当前预发布版尚未签名，可用发布页随附的校验表核对文件。[签名说明](rust/docs/signing.md)介绍如何检查 EXE、预检证书及打包签名版。

从源码构建需要 Windows x64、PowerShell 7、Visual Studio 的 C++ x64 构建工具和 Windows SDK。在仓库根目录运行以下命令。

```powershell
Set-Location -LiteralPath ".\rust"
.\build.ps1 -Test
.\bundle.ps1
```

首次构建会下载固定版本的 Rust 工具链和 Cargo 依赖。缓存保存在仓库的 `build/rust`，成品在 `dist`。详见[构建和验收](rust/README.md#构建和验收)及[本版测试范围](rust/docs/alpha13.md)。

## 使用范围、许可与致谢

仅在可信局域网中用于双方同意的协作。请确认选中的文件夹和窗口，留意截图可能包含的内容。无需向公网转发端口。

本项目采用 [MIT 许可证](LICENSE)，版权归 AidenGlow 及相应权利人所有。可使用、修改、分发和商用。分发本软件或其中实质部分时，请保留版权与许可声明。

本项目参考了 [CursorTouch/Windows-MCP](https://github.com/CursorTouch/Windows-MCP) 的桌面工具设计。当前版本为独立的 Rust 实现。[Windows-MCP 许可](Windows-MCP-LICENSE.md)与[第三方声明](rust/THIRD-PARTY-NOTICES.txt)适用于相应的上游材料和依赖。
