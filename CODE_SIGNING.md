# Code signing policy

**Current status** · [v2.0.0-alpha.13](https://github.com/AidenGlow/lan-mcp/releases/tag/v2.0.0-alpha.13) is unsigned. The SHA-256 checksums on that page let you compare the files you downloaded with the published files. They do not authenticate a publisher.

远控 MCP 正在为后续 Windows 版本准备 SignPath Foundation 开源签名申请。目前尚未获批，已有版本没有基金会签名。可按[验证说明](rust/docs/signing.md)查看程序的数字签名与校验值。

## Proposed signing process

The following credit applies **only to future releases signed through the program**, subject to acceptance.

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

| Responsibility | Proposed team member |
| --- | --- |
| Committer and maintainer | [AidenGlow](https://github.com/AidenGlow) |
| Reviewer of external contributions, including changes to build scripts | [AidenGlow](https://github.com/AidenGlow) |
| Approver for each individual signing request | [AidenGlow](https://github.com/AidenGlow) |

1. Each team member must use multi-factor authentication for GitHub and SignPath. Changes from outside the team require review before inclusion.
2. A signing candidate must come from a traceable build of the project's public source on a supported hosted build system. The review must cover the source revision, build instructions, dependency lockfile and resulting executable. The current preview was built locally using the [Windows build script](rust/build.ps1).
3. Only the project's own Windows executable is in scope. Its product name must be `远控MCP`. Product and file versions must agree with the release. Third-party executables, including OpenSSH and system components, are excluded.
4. The approver must check the build origin and manually approve each signing request. A release may be described as signed only after checking the Authenticode signature, expected publisher and timestamp on the exact distributed file. Checksums must be computed after signing.

签名范围仅限本项目从公开源码构建的程序。外部贡献须经审阅，每次签名须由负责人手动批准。签名前需核对构建来源、产品名和版本，发布前再核验签名、发布者和时间戳，最后生成分发文件的校验表。

## Privacy policy

See the [privacy policy and removal instructions](PRIVACY.md) for LAN discovery, sharing, local storage, Codex, Windows OpenSSH and how to stop using the program.

[隐私政策与移除步骤](PRIVACY.md) · [SignPath Foundation Code of Conduct](https://signpath.org/terms)
