#requires -Version 7.0
# 由 ..\build.ps1 -SshTest 调用，使用旧项目已有的 Paramiko 测试端，发布程序不包含 Python。
param([switch]$CodexSession)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$project=(Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$python="$project/build/venv/Scripts/python.exe"
if (!(Test-Path -LiteralPath $python)){throw '未找到旧项目的 Python 回环测试环境。此测试与发布程序运行无关。'}
$testName='lan-mcp'
$targetKind='--bin'
if ($CodexSession) {
    if ($env:MCP_LOCAL_INTEGRATION -ne '1' -or !$env:MCP_TEST_EXE) {throw '需要从打包入口启动 Codex 联调。'}
    $testName='local_codex'
    $targetKind='--test'
}
$artifacts=& cargo.exe test --locked $targetKind $testName --no-run --message-format=json
$testExe=$artifacts | ForEach-Object {$_|ConvertFrom-Json} | Where-Object {$_.target.name -eq $testName -and $_.executable -and $_.profile.test} | Select-Object -Last 1 -ExpandProperty executable
if (!$testExe){throw '找不到单元测试程序。'}
$code=@'
import os,sys,subprocess,tempfile
from unittest.mock import patch
from pathlib import Path
root=Path(sys.argv[1]).resolve()
test=Path(sys.argv[2]).resolve()
assert test.is_relative_to(root/'build'/'rust'/'target')
assert Path(os.environ['TEMP']).resolve()==root/'build'/'rust'/'tmp'
sys.path.insert(0,str(root/'tests'))
from openssh_fixture import fixture, _Server
with fixture() as ep:
    key=next(opt.split('"')[1] for opt in ep.options if opt.startswith("-oIdentityFile="))
    env=dict(os.environ,MCP_FIXTURE_PORT=str(ep.port),MCP_FIXTURE_DIR=str(Path(key).parent))
    hosts=Path(key).parent/"known_hosts"
    original=hosts.read_bytes()
    def check(name, count, settings):
        result=subprocess.run([test,"--ignored","--test-threads=1",name],env=settings,capture_output=True,timeout=95)
        print(result.stdout.decode(errors='replace')[-1300:])
        if result.returncode!=0: print(result.stderr.decode(errors='replace')[-650:])
        assert result.returncode==0 and f"test result: ok. {count} passed;".encode() in result.stdout
        assert hosts.read_bytes()==original
    if sys.argv[3]=="local_codex":
        assert Path(env["MCP_TEST_EXE"]).resolve()==root/"build"/"rust"/"target"/"release"/"lan-mcp.exe"
        # 用本项目临时文件收集结果，避免子进程持有管道句柄导致退出后仍在等 EOF。
        with tempfile.TemporaryFile(dir=root/"build"/"rust"/"tmp") as log:
            result=subprocess.run([test],env=dict(env,MCP_TEST_SSH_REVIEW="1",MCP_FIXTURE_FIRST_TRUST="1"),
                                  stdout=log,stderr=subprocess.STDOUT,timeout=115)
            log.seek(0)
            transcript=log.read().decode(errors="replace")
        print(transcript[-2600:])
        assert result.returncode==0 and "SSH 分步验证联调通过" in transcript
        assert hosts.read_bytes()==original
        assert (hosts.parent/".ssh"/"known_hosts").read_bytes()==original.replace(b"\r\n", b"\n")
    else:
        check("openssh",3,env)
        # 只改变测试服务器返回的权限。即便 SSH 已通过，SFTP 被拒绝时也不能提供账号。
        with patch.object(_Server, "check_channel_subsystem_request", return_value=False):
            check("wizard_denied_sftp",1,dict(env,MCP_FIXTURE_NO_SFTP="1"))
        # 测试主控端使用全新的临时 .ssh 目录，不改动初始测试记录。
        first=hosts.parent/".ssh"/"known_hosts"
        assert not first.exists()
        check("wizard_first_trust",1,dict(env,MCP_FIXTURE_FIRST_TRUST="1"))
        # 旧夹具由 Windows Python 写入 CRLF，新建的 OpenSSH 记录按约定使用 LF。
        assert first.read_bytes()==original.replace(b"\r\n", b"\n")
        # 独立的只登记主机入口。全新目录仅放测试公钥，不提供任何登录身份。
        with tempfile.TemporaryDirectory(prefix="回环 SSH ",dir=hosts.parent.parent) as blank:
            (Path(blank)/"known_hosts").write_bytes(original)
            with patch.object(_Server, "check_auth_publickey", return_value=2) as login:
                check("wizard_host_only",1,dict(env,MCP_FIXTURE_FIRST_TRUST="1",MCP_FIXTURE_DIR=blank))
                assert not login.called
            assert (Path(blank)/".ssh"/"known_hosts").read_bytes()==original.replace(b"\r\n", b"\n")
'@
& $python -B -X utf8 -c $code $project $testExe $testName
