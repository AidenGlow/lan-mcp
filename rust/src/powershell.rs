//! PowerShell 只执行编译进程序的项目检查。路径留在 Rust 内，文件和查询词只走标准输入。
use crate::{system::system_dir, workspace::Workspace};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[cfg(test)]
#[path = "powershell/tests.rs"]
mod tests;

const OUTPUT_LIMIT: u64 = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6);
const MAX_LINES: usize = 32000;
const FAILURE: &str = "Windows PowerShell 检查未完成，请核对系统组件和本机运行策略。";
pub const COMMANDS: &[&str] = &[
    "Get-Host",
    "Get-Date",
    "Get-FileHash",
    "Measure-Object",
    "Select-String",
    "Select-Object",
    "Compare-Object",
];

#[derive(Debug, Serialize, Deserialize, Clone, Copy, Eq, PartialEq)]
pub enum Check {
    #[serde(rename = "Get-Host")]
    Host,
    #[serde(rename = "Get-Date")]
    Date,
    #[serde(rename = "Get-FileHash")]
    Hash,
    #[serde(rename = "Measure-Object")]
    Measure,
    #[serde(rename = "Select-String")]
    Find,
    #[serde(rename = "Select-Object")]
    Lines,
    #[serde(rename = "Compare-Object")]
    Compare,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub command: Check,
    pub path: Option<String>,
    pub other_path: Option<String>,
    pub pattern: Option<String>,
    pub limit: Option<usize>,
    pub tail: Option<bool>,
}

pub fn executable() -> Result<PathBuf, String> {
    let exe = system_dir()?.join(r"WindowsPowerShell\v1.0\powershell.exe");
    if !exe.is_file() {
        return Err("未找到 Windows PowerShell，仍可使用文件工具。".into());
    }
    Ok(exe)
}
impl Request {
    pub fn valid(&self) -> bool {
        use Check::*;
        if [&self.path, &self.other_path]
            .into_iter()
            .flatten()
            .any(|p| !(1..=1024).contains(&p.chars().count()))
        {
            return false;
        }
        let file = !matches!(self.command, Host | Date);
        let subset = matches!(self.command, Find | Lines | Compare);
        file == self.path.is_some()
            && (self.command == Compare) == self.other_path.is_some()
            && (self.command == Find) == self.pattern.is_some()
            && self.pattern.as_deref().is_none_or(|s| {
                (1..=256).contains(&s.chars().count()) && !s.contains(['\r', '\n', '\0'])
            })
            && self.limit.is_none_or(|n| subset && (1..=50).contains(&n))
            && (self.tail.is_none() || self.command == Lines)
    }
    pub fn run(&self, ws: &Workspace, cancelled: &impl Fn() -> bool) -> Result<Value, String> {
        if !ws.access.powershell {
            return Err("本次未授权 PowerShell 检查。".into());
        }
        if !self.valid() {
            return Err("PowerShell 检查参数无效。".into());
        }
        let mut data = self
            .path
            .as_deref()
            .map(|p| ws.contents(p))
            .transpose()?
            .unwrap_or_default();
        let mut identical_bytes = None;
        if let Some(other_path) = &self.other_path {
            let other = ws.contents(other_path)?;
            identical_bytes = Some(data == other);
            // 普通文本入口已拒绝 NUL，因此它只可能来自这里的两文件分隔符。
            data.push(0);
            data.extend_from_slice(&other);
        }
        if matches!(self.command, Check::Lines | Check::Find | Check::Compare) {
            let max_lines = if self.command == Check::Compare {
                8192
            } else {
                MAX_LINES
            };
            if count_breaks(&data) > max_lines {
                return Err("行数过多，请改用 FileSearch 或分页 FileRead。".into());
            }
            let mut payload = format!(
                "{}\n{}\n",
                self.limit.unwrap_or(20),
                self.pattern.as_deref().unwrap_or("")
            )
            .into_bytes();
            payload.append(&mut data);
            data = payload;
        }
        let start = Instant::now();
        let mut result = execute(self.command, self.tail.unwrap_or(false), data, cancelled)?;
        if let Some(equal) = identical_bytes {
            result["identical_bytes"] = json!(equal)
        }
        Ok(
            json!({"command":self.command,"state":"completed","exit_code":0,
            "duration_ms":start.elapsed().as_millis(),"result":result}),
        )
    }
}
fn count_breaks(data: &[u8]) -> usize {
    data.iter()
        .enumerate()
        .filter(|(i, b)| **b == b'\r' || (**b == b'\n' && (*i == 0 || data[*i - 1] != b'\r')))
        .count()
}
impl Check {
    pub fn label(self) -> &'static str {
        match self {
            Self::Host => "PowerShell 版本",
            Self::Date => "PowerShell 时间",
            Self::Hash => "校验文件摘要",
            Self::Measure => "统计文本",
            Self::Find => "查找文本行",
            Self::Lines => "提取文本行",
            Self::Compare => "比较文件",
        }
    }
    // 命令行只由静态常量组成。绝不将请求、相对路径、环境变量或文件内容拼接进脚本。
    fn script(self, tail: bool) -> String {
        let body = match self {
            Self::Host => {
                r#"
                $v = Microsoft.PowerShell.Utility\Get-Host
                $result = @{version=$v.Version.ToString(); edition=$PSVersionTable.PSEdition}
            "#
            }
            Self::Date => {
                r#"
                $v = Microsoft.PowerShell.Utility\Get-Date
                $result = @{iso8601=$v.ToString('o')}
            "#
            }
            Self::Hash => {
                r#"
                $s = [IO.MemoryStream]::new()
                [Console]::OpenStandardInput().CopyTo($s)
                $s.Position = 0
                $v = Microsoft.PowerShell.Utility\Get-FileHash -Algorithm SHA256 -InputStream $s
                $result = @{sha256=$v.Hash.ToLowerInvariant(); bytes=$s.Length}
            "#
            }
            Self::Measure => {
                r#"
                $reader = [IO.StreamReader]::new([Console]::OpenStandardInput(), [Text.Encoding]::UTF8)
                $v = $reader.ReadToEnd() | Microsoft.PowerShell.Utility\Measure-Object -Line -Word -Character
                $result = @{lines=$v.Lines; words=$v.Words; characters=$v.Characters}
            "#
            }
            Self::Find => {
                r#"
                $matchesFound = @($lines | Microsoft.PowerShell.Utility\Select-String -Pattern $needle -SimpleMatch -CaseSensitive |
                    Microsoft.PowerShell.Utility\Select-Object -First ($n + 1))
                $items = @(foreach ($m in $matchesFound | Microsoft.PowerShell.Utility\Select-Object -First $n) {
                    @{line=$m.LineNumber; text=(ClipLine $m.Line); clipped=$m.Line.Length -gt 512}
                })
                $result = @{matches=$items; more=$matchesFound.Count -gt $n}
            "#
            }
            Self::Compare => {
                r#"
                $pair = $text.Split([char]0)
                $left = @(ReadLines $pair[0])
                $right = @(ReadLines $pair[1])
                $changes = @(Microsoft.PowerShell.Utility\Compare-Object -ReferenceObject $left -DifferenceObject $right -CaseSensitive -SyncWindow 32 |
                    Microsoft.PowerShell.Utility\Select-Object -First ($n + 1))
                $items = @(foreach ($m in $changes | Microsoft.PowerShell.Utility\Select-Object -First $n) {
                    $side = if ($m.SideIndicator -eq '<=') {'path'} else {'other_path'}
                    @{side=$side; text=(ClipLine $m.InputObject); clipped=$m.InputObject.Length -gt 512}
                })
                $result = @{differences=$items; more=$changes.Count -gt $n; left_lines=$left.Count; right_lines=$right.Count}
            "#
            }
            Self::Lines if tail => {
                r#"
                $items = @($lines | Microsoft.PowerShell.Utility\Select-Object -Last $n)
                $result = @{firstLine=($lines.Count - $items.Count + 1); totalLines=$lines.Count; lines=@(foreach ($v in $items){ClipLine $v}); clipped=@($items | Where-Object {$_.Length -gt 512}).Count -gt 0}
            "#
            }
            Self::Lines => {
                r#"
                $items = @($lines | Microsoft.PowerShell.Utility\Select-Object -First $n)
                $result = @{firstLine=1; totalLines=$lines.Count; lines=@(foreach ($v in $items){ClipLine $v}); clipped=@($items | Where-Object {$_.Length -gt 512}).Count -gt 0}
            "#
            }
        };
        let reader = if matches!(self, Self::Lines | Self::Find | Self::Compare) {
            r#"
            $reader = [IO.StreamReader]::new([Console]::OpenStandardInput(), [Text.Encoding]::UTF8)
            $n = [int]$reader.ReadLine()
            $needle = $reader.ReadLine()
            $text = $reader.ReadToEnd()
            function ReadLines([string] $source) {
                if ($source.Length -gt 0 -and $source[0] -eq [char]0xFEFF) {$source = $source.Substring(1)}
                if ($source.Length -gt 0) {
                    $source = $source -replace '(?:\r\n|\n|\r)\z',''
                    $source -split '\r\n|\n|\r'
                }
            }
            if (!$text.Contains([char]0)) {$lines = @(ReadLines $text)}
            function ClipLine([string] $s) {
                if ($s.Length -le 512) {return $s}
                $count = 512
                if ([char]::IsHighSurrogate($s[511])) {$count = 511}
                return $s.Substring(0,$count)
            }
        "#
        } else {
            ""
        };
        [
            "$ErrorActionPreference='Stop'\n$ProgressPreference='SilentlyContinue'\n[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)",
            reader,body,
            "[Console]::Out.Write((Microsoft.PowerShell.Utility\\ConvertTo-Json -InputObject $result -Depth 5 -Compress))",
        ].join("\n")
    }
}

fn execute(
    check: Check,
    tail: bool,
    data: Vec<u8>,
    cancelled: &impl Fn() -> bool,
) -> Result<Value, String> {
    let exe = executable()?;
    let dir = exe.parent().ok_or(FAILURE)?;
    if cancelled() {
        return Err("本次检查已取消。".into());
    }
    let mut child = Command::new(&exe)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        .arg(check.script(tail))
        .current_dir(dir)
        .env("PSModulePath", dir.join("Modules"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILURE)?;
    let mut input = child.stdin.take().ok_or(FAILURE)?;
    let output = child.stdout.take().ok_or(FAILURE)?;
    let writer = thread::spawn(move || input.write_all(&data));
    let reader = thread::spawn(move || {
        let mut bytes = vec![];
        output
            .take(OUTPUT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let start = Instant::now();
    let state = loop {
        if cancelled() {
            break Err("检查已停止。");
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.success()),
            Err(_) => break Err(FAILURE),
            Ok(None) if start.elapsed() >= TIMEOUT => break Err("PowerShell 检查超时，已停止。"),
            Ok(None) => thread::sleep(Duration::from_millis(20)),
        }
    };
    if state.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let sent = writer.join();
    let out = reader.join().map_err(|_| FAILURE)?.map_err(|_| FAILURE)?;
    if !state? || !matches!(sent, Ok(Ok(()))) || out.len() > OUTPUT_LIMIT as usize {
        return Err(FAILURE.into());
    }
    serde_json::from_slice::<Value>(&out)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| FAILURE.to_string())
}
