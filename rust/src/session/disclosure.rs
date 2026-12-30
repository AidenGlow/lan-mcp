//! 配对完成后的主机身份核对。只有双方都选用 SSH 时支持，独立于 MCP 工具。
//! 服务端最多展示一次询问。回应只含一条本机用户同意公开的主机公钥。
use super::*;
use crate::system::HostKey;
use std::sync::mpsc::TrySendError;

const TTL: Duration = Duration::from_secs(90);
const DENIED: &str = "被控端未提供主机公钥或请求已过期。没有保存记录，如需重新申请请重新配对。";
const STOPPED: &str = "已取消请求或连接已结束。";
pub(super) type Reply = Result<Option<HostKey>, String>;

#[derive(Default)]
pub(super) enum Disclosure {
    #[default]
    Idle,
    Pending {
        port: u16,
        until: Instant,
        shown: bool,
    },
    Ready {
        port: u16,
        until: Instant,
        key: HostKey,
    },
    Closed,
}
impl Disclosure {
    pub(super) fn poll(&mut self, port: u16) -> Value {
        let now = Instant::now();
        if matches!(self, Self::Idle) {
            *self = Self::Pending {
                port,
                until: now + TTL,
                shown: false,
            }
        }
        match self {
            Self::Pending { port: p, until, .. } if *p == port && now < *until => {
                json!({"public_host":"waiting"})
            }
            Self::Ready {
                port: p,
                until,
                key,
            } if *p == port && now < *until => {
                let response = json!({"public_host":"shared","key":key.line()});
                *self = Self::Closed;
                response
            }
            _ => json!({"public_host":"declined"}),
        }
    }
    fn take(&mut self) -> Option<u16> {
        if let Self::Pending { port, until, shown } = self
            && !*shown
            && Instant::now() < *until
        {
            *shown = true;
            return Some(*port);
        }
        None
    }
    fn decide(&mut self, requested: u16, result: Option<HostKey>) -> bool {
        let Self::Pending {
            port,
            until,
            shown: true,
        } = self
        else {
            return false;
        };
        if *port != requested || Instant::now() >= *until {
            return false;
        }
        *self = match result {
            Some(key) => Self::Ready {
                port: requested,
                until: *until,
                key,
            },
            None => Self::Closed,
        };
        true
    }
}

impl Session {
    pub fn pending_host_identity(&self) -> Option<u16> {
        if self.life.stopped() {
            return None;
        }
        self.life.disclosure.lock().unwrap().take()
    }
    pub fn answer_host_identity(&self, port: u16, key: Option<HostKey>) -> bool {
        if self.life.stopped() {
            return false;
        }
        let outcome = if key.is_some() {
            Outcome::Success
        } else {
            Outcome::Blocked
        };
        let accepted = self.life.disclosure.lock().unwrap().decide(port, key);
        if accepted {
            self.life.journal.record("提供主机公钥", outcome);
        }
        accepted
    }
}

/// 严格的独立帧。没有地址、任意字符串、工具调用或登录信息字段。
pub(super) fn requested_port(msg: &Value) -> Option<u16> {
    let obj = msg.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    u16::try_from(obj.get("public_host")?.as_u64()?)
        .ok()
        .filter(|p| *p > 0)
}
pub(super) fn request(tls: &mut GuestStream, port: u16) -> Result<Reply, String> {
    send(tls, &json!({"public_host":port}), 128).map_err(|_| NETWORK)?;
    let value = recv(tls, 2048).map_err(|_| NETWORK)?;
    if value == json!({"public_host":"waiting"}) {
        return Ok(Ok(None));
    }
    if value == json!({"public_host":"declined"}) {
        return Ok(Err(DENIED.into()));
    }
    if value["public_host"] != "shared" || value.as_object().is_none_or(|o| o.len() != 2) {
        return Err(NETWORK.into());
    }
    Ok(HostKey::parse(value["key"].as_str().ok_or(NETWORK)?).map(Some))
}

impl Peer {
    pub(super) fn ask_for_public_host(
        &self,
        port: u16,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<HostKey, String> {
        if !self.grant.ssh || !self.public_host || port == 0 {
            return Err(DENIED.into());
        }
        let until = Instant::now() + TTL;
        while Instant::now() < until {
            if cancelled() || self.life.stopped() {
                return Err(STOPPED.into());
            }
            let (tx, rx) = mpsc::sync_channel(1);
            match self.tx.try_send(Request::PublicHost(port, tx)) {
                Ok(()) => {
                    let answer = loop {
                        if cancelled() || self.life.stopped() {
                            return Err(STOPPED.into());
                        }
                        if Instant::now() >= until {
                            return Err(DENIED.into());
                        }
                        match rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(v) => break v?,
                            Err(RecvTimeoutError::Timeout) => continue,
                            Err(_) => return Err(NETWORK.into()),
                        }
                    };
                    if let Some(key) = answer {
                        key.verify_format(cancelled)?;
                        return Ok(key);
                    }
                }
                Err(TrySendError::Full(_)) => {}
                Err(_) => return Err(CLOSED.into()),
            }
            thread::sleep(Duration::from_millis(230))
        }
        Err(DENIED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::host_key::DEMO;
    #[test]
    fn never_returns_a_key_before_local_choice_or_on_another_port() {
        let mut offer = Disclosure::default();
        let key = || Some(HostKey::parse(DEMO).unwrap());
        assert!(!offer.decide(22, key()));
        assert_eq!(offer.poll(22)["public_host"], "waiting");
        assert!(!offer.decide(22, key()));
        assert_eq!(offer.take(), Some(22));
        assert!(offer.take().is_none());
        assert!(!offer.decide(2222, key()));
        assert!(offer.decide(22, key()));
        assert_eq!(offer.poll(2222)["public_host"], "declined");
        assert_eq!(offer.poll(22), json!({"public_host":"shared","key":DEMO}));
        assert_eq!(offer.poll(22)["public_host"], "declined");
        let mut expired = Disclosure::Pending {
            port: 22,
            until: Instant::now(),
            shown: true,
        };
        assert!(!expired.decide(22, key()));
        assert_eq!(expired.poll(22)["public_host"], "declined");
    }
    #[test]
    fn public_host_is_not_an_mcp_tool_or_general_request() {
        assert_eq!(requested_port(&json!({"public_host":22})), Some(22));
        for msg in [
            json!({"public_host":0}),
            json!({"public_host":65536}),
            json!({"public_host":"22"}),
            json!({"public_host":22,"user":"sample"}),
            json!({"public_host":22,"key":DEMO}),
        ] {
            assert_eq!(requested_port(&msg), None)
        }
        assert!(Call::parse(json!({"name":"PublicHost","arguments":{"port":22}})).is_err());
        assert!(Call::parse(json!({"public_host":22})).is_err());
    }
}
