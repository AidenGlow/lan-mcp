# 隐私政策与移除步骤 · Privacy policy

适用于远控 MCP（`AidenGlow/lan-mcp`）Windows 便携版。使用前请确认对方身份、共享范围，以及主控端所用 AI 服务的数据处理方式。

## 哪些信息会离开电脑

| 操作 | 接收方和内容 | 如何控制 |
| --- | --- | --- |
| 局域网发现 | 被控端在等待配对期间通过 UDP 43762 多播固定的等待消息。同一网络的接收者可看到来源 IP。消息不含配对码、文件或账号 | 关闭自动发现，改为手动输入 IP |
| 配对和协作 | 两端使用 TCP 43761 建立 TLS 连接。配对后，根据选定范围和权限，另一端可以收到项目内的文件名、正文、差异、检查结果、窗口标题、控件信息或截图。截图可能包含私人消息 | 两端核对指纹。只选必要的目录和窗口，关闭不需要的权限，随时暂停或断开 |
| 使用 Codex | 主控端的 MCP 客户端接收工具结果。根据客户端和模型设置，结果可能成为模型请求和对话记录的一部分，发送到所选服务商 | 启用前检查客户端、模型服务及其保留设置。使用 OpenAI 服务时参阅 [OpenAI 隐私政策](https://openai.com/policies/privacy-policy/) |
| 可选 SSH 功能 | 确认对应操作后，两端可能交换主机公钥、指纹、地址、端口及授权提供的账号信息。独立 SSH 连接使用 Windows 账号权限，可能超出项目或窗口范围 | 不需要时关闭 SSH 验证和账号共享。另行终止 SSH 会话并管理系统登录授权 |

项目没有自建的流量中转或使用统计服务。下载使用 [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)。选择安装 Windows 可选功能时，系统可能连接 Windows 更新，参阅 [Microsoft 隐私声明](https://privacy.microsoft.com/zh-cn/privacystatement)。对方已经收到的信息、客户端的历史记录和已保存的文件不会因断开而自动消失。

## 本机保存什么

- 本次协作的简短操作记录保存在内存，最多 60 条，包含操作类别、时间和结果。项目版本可能包含完整原文。手动保存设备簿或版本时，程序在 EXE 旁生成 `远控MCP.设备.dat` 或 `远控MCP.版本-*.dat`，由当前 Windows 用户的 DPAPI 保护。分享程序时请勿附带这些文件。
- 确认「接入 Codex」会在主控端的 `CODEX_HOME` 目录或默认的 `%USERPROFILE%\.codex` 中更新 `config.toml`，记录程序路径。确认登记主机信任会在当前用户的 `%USERPROFILE%\.ssh\known_hosts` 追加对应记录。
- 可选的 OpenSSH 向导每步说明操作，可能安装系统组件、调整或启动 `sshd` 服务，并将现有的标准入站规则限制到专用网络的本地子网。这些系统变更可在关闭程序后继续生效。

## 停用和移除

1. 在两端结束共享并退出程序。另行建立的 SSH、SFTP 连接需要单独关闭。停用系统登录权限请联系被控端管理员。
2. 在主控端 Codex 的 MCP 设置中移除 `lan_desktop_rust` 并重启。若手动处理，先备份配置文件，只移除本程序的 `[mcp_servers.lan_desktop_rust]` 配置段。
3. 确认无需恢复的版本已备份后，删除程序、解压出的资料和不再需要的上述数据文件。项目源码和实际文件修改会保留。
4. 如果曾登记 SSH 主机，核对地址、端口和指纹后按需移除对应信任记录，保留其他条目。若曾专为本工具安装 OpenSSH，在 Windows「可选功能」里移除相应组件。与管理员核对原有服务和防火墙设置，避免影响其他连接。参阅 [Microsoft OpenSSH 说明](https://learn.microsoft.com/zh-cn/windows-server/administration/openssh/openssh_install_firstuse)。

## English summary

While waiting for pairing, optional LAN multicast makes the host IP visible to nearby listeners. A paired peer can receive data from selected folders and windows according to session permissions. This may include source text, screenshots, application controls and diagnostic results. The controller's MCP client and its configured AI provider may process or retain tool output. The project operates no telemetry or relay service. The service providers' privacy policies are linked above.

Local activity history is held in memory. Saving devices or project versions writes files protected by Windows DPAPI beside the executable. Optional Codex registration, SSH trust entries and Windows OpenSSH setup can persist. To remove the app, end sharing, close independent SSH connections, remove the Codex MCP entry and restart Codex. Back up any required versions before deleting the portable files. Review SSH trust, login authorization, services and firewall changes separately. Ending a session does not reverse edits or erase information already shared.

请勿在公开讨论中粘贴配对码、账号、截图或项目源码。
