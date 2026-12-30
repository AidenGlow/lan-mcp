"""Windows OpenSSH 回环测试。调用方须传 -F none 并指定 127.0.0.1。"""
import os
import socketserver
import subprocess
import sys
import tempfile
import threading
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

import win32security as security

BUILD = Path(__file__).resolve().parents[1] / "build"
sys.path.insert(0, str(BUILD / "ssh-testdeps"))
try:
    import paramiko
finally:
    sys.path.pop(0)

HOST = "127.0.0.1"
USER = "fixture"


@dataclass
class Endpoint:
    port: int
    username: str
    options: list[str]


class _Server(paramiko.ServerInterface):
    def __init__(self, key):
        self.key = key
        self.hostname = threading.Event()

    def get_allowed_auths(self, username):
        return "publickey"

    def check_auth_publickey(self, username, key):
        if username == USER and key == self.key:
            return paramiko.AUTH_SUCCESSFUL
        return paramiko.AUTH_FAILED

    def check_channel_request(self, kind, chanid):
        if kind == "session" and chanid == 0:
            return paramiko.OPEN_SUCCEEDED
        return paramiko.OPEN_FAILED_ADMINISTRATIVELY_PROHIBITED

    def check_channel_exec_request(self, channel, command):
        if command != b"hostname":
            return False
        self.hostname.set()
        return True


class _VirtualDirectory(paramiko.SFTPServerInterface):
    # 除固定规范路径外，沿用基类拒绝文件操作的默认行为。
    def canonicalize(self, path):
        return "/fixture"


class _Loopback(socketserver.TCPServer):
    def verify_request(self, request, client_address):
        return client_address[0] == HOST


class _Connection(socketserver.BaseRequestHandler):
    def handle(self):
        auth = _Server(self.server.client_key)
        with paramiko.Transport(self.request) as session:
            session.add_server_key(self.server.host_key)
            session.set_subsystem_handler("sftp", paramiko.SFTPServer, _VirtualDirectory)
            try:
                session.start_server(server=auth)
                channel = session.accept(5)
                if channel is None:
                    return
                while session.is_active() and not channel.closed:
                    if auth.hostname.wait(0.05):
                        channel.sendall(b"loopback-fixture\n")
                        channel.send_exit_status(0)
                        channel.close()
                        break
                # 让 Windows 客户端读完退出码并正常断开，再释放回环套接字。
                # 立刻退出 Transport 会在尚有未读数据时造成 TCP 连接重置。
                session.join(timeout=1.0)
            except (EOFError, OSError, paramiko.SSHException):
                # 客户端拒绝主机密钥、认证失败或提前断开。
                return


@contextmanager
def fixture():
    tmp = BUILD / "tmp"
    tmp.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="回环 SSH ", dir=tmp) as folder, \
            _Loopback((HOST, 0), _Connection) as server:
        port = server.server_address[1]
        server.client_key = paramiko.ECDSAKey.generate()
        server.host_key = key = paramiko.ECDSAKey.generate()
        identity = Path(folder) / "identity"
        known = Path(folder) / "known_hosts"
        # 在写入密钥之前限制临时文件的读取权限，满足 Windows OpenSSH 检查。
        identity.touch(exist_ok=False)
        owner = security.GetFileSecurity(str(identity), security.OWNER_SECURITY_INFORMATION)
        acl = security.ACL()
        acl.AddAccessAllowedAce(security.ACL_REVISION, 0x1F01FF, owner.GetSecurityDescriptorOwner())
        security.SetNamedSecurityInfo(
            str(identity), security.SE_FILE_OBJECT,
            security.DACL_SECURITY_INFORMATION | security.PROTECTED_DACL_SECURITY_INFORMATION,
            None, None, acl, None,
        )
        server.client_key.write_private_key_file(str(identity))
        known.write_text(f"[{HOST}]:{port} {key.get_name()} {key.get_base64()}\n", encoding="ascii")
        options = [
            "-oBatchMode=yes", "-oIdentitiesOnly=yes", "-oIdentityAgent=none",
            "-oPreferredAuthentications=publickey", "-oStrictHostKeyChecking=yes",
            "-oGlobalKnownHostsFile=none", "-oUpdateHostKeys=no",
            f'-oIdentityFile="{identity.as_posix()}"',
            f'-oUserKnownHostsFile="{known.as_posix()}"',
        ]
        thread = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
        thread.start()
        try:
            yield Endpoint(port, USER, options)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    binaries = Path(os.environ["SystemRoot"]) / "System32" / "OpenSSH"
    with fixture() as endpoint:
        target = f"{endpoint.username}@{HOST}"
        args = ["-F", "none", *endpoint.options, f"-oPort={endpoint.port}"]
        for program, extra, data, expected in [
            ("ssh.exe", [target, "hostname"], b"", b"loopback-fixture"),
            ("sftp.exe", ["-b", "-", target], b"pwd\n", b"/fixture"),
        ]:
            result = subprocess.run([binaries / program, *args, *extra], input=data,
                                    capture_output=True, timeout=10)
            if result.returncode or expected not in result.stdout:
                raise RuntimeError((result.returncode, result.stdout, result.stderr))
            print(program, result.stdout.decode().strip())
