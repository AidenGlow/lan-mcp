# 远控 MCP · v2.0.0-alpha.13

[下载 EXE](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/lan-mcp.exe) · [下载试用包](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/lan-mcp-windows-x64.zip) · [SHA-256](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/SHA256SUMS.txt) · [首次连接](first-run.txt) · [完整使用说明](../README.md#多窗口协作)

这是 Windows x64 预发布版。两端要使用同一版 EXE。主控端首次接入后重启 Codex，保留原有安装路径升级时无需重新注册。被控端双击运行即可，无需安装 Codex。

## 本版变化

- 一次选择最多 6 个窗口。Codex 可以按编号切换操作目标、请求切到前台，也能让普通窗口在当前显示器左右分屏。
- 配对时可选 10 项权限。勾选后在本次连接内直接生效，未勾选的操作直接拒绝。没有 10 分钟授权倒计时。控件编号有独立的有效期，过期或切换目标后要重新识别。
- 新增 `SharedWindows`、`MovePointer`、`DragSlider`、`FillText`、`OpenApp`，共 30 个 MCP 工具。
- 指针移动只面向前台窗口中的可用控件。填写限于指定空白字段，调节滑块使用标准控件接口。应用启动只支持分别授权的记事本和计算器，不会把新窗口自动加入共享。
- 便携 EXE 内置第三方声明。可通过主控端的 `--ui` 终端入口使用同一次配对。

![两个已选的样例窗口和十项配对权限，实际权限默认关闭](alpha13-rights-overview.png)

## 文件校验

文件还未进行代码签名。以下是本次发布文件的 SHA-256。单独下载的 EXE 与 ZIP 里的 `远控MCP-Rust.exe` 内容相同。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `lan-mcp.exe` | 2,524,672 | `195764d3c0434d9e4482a52fd75f6af1ac0633db8f7879a066e3228e8a6f2a2f` |
| `lan-mcp-windows-x64.zip` | 1,307,442 | `87ccb481ff5f5a86254a93c3674f7036fffa23af66939bcfcba2ed25b1818523` |

在下载目录中可以用 PowerShell 计算文件摘要，再与表格核对。

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath ".\lan-mcp.exe"
```

## 验证范围

- 116 项 Rust 测试通过，按不同用例计数。含 105 项常规测试、4 项本地窗口及进程测试、6 项 SSH 回环测试、1 项 617 秒长连接测试。常规测试覆盖 1,024 种权限组合。
- 两个带同名控件的样例窗口中，只改变目标窗口。关闭另一个窗口后，原编号保持有效。暂停或撤销后拒绝旧控件编号。
- 通过隔离的 Codex app-server 读取 30 个工具并验证未配对拒绝。已配对测试使用正式 Rust 模块、测试构建和回环连接，由测试模拟授权，不调用模型推理。
- Chrome 和 Edge 通过离线试用页测试，覆盖中文填写、拒绝覆盖、调节滑块、PNG 截图、还原和左右分屏。
- 单文件副本在名称包含中文和空格的空目录启动，通过自检、终端帮助、MCP 初始化、工具列表、界面导航和退出检查，程序目录没有新增文件。

SSH 测试使用本机临时模拟服务，记录了 17 次 `10054` 连接重置，相关断言均通过。未在两台物理电脑之间测试，也未验证 Workbench、真实 SSH 登录、远端编译、真实应用启动、前台切换成功或移动真实指针。不同应用可用的控件取决于 Windows UI Automation 支持情况。

更多细节见[测试与构建](../README.md#构建和验收)及[双机验收步骤](../README.md#两台电脑怎么验收)。
