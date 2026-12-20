use crate::{
    error::{Error, Result, rpc_hint},
    task::ApprovalKind,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};
use tokio::time::timeout;

/// A single outstanding client RPC. Notifications may precede its reply.
pub struct Rpc {
    reader: Lines<BufReader<Box<dyn AsyncRead + Unpin>>>,
    writer: Box<dyn AsyncWrite + Unpin>,
    pending: VecDeque<Event>,
    next_id: u64,
    deadline: Duration,
}

pub enum Event {
    Message(Value),
    Approval(Approval),
}

pub struct Approval {
    pub thread: String,
    pub turn: String,
    pub kind: ApprovalKind,
}

impl Rpc {
    pub fn new(
        reader: impl AsyncRead + Unpin + 'static,
        writer: impl AsyncWrite + Unpin + 'static,
        deadline: Duration,
    ) -> Self {
        Self {
            reader: BufReader::new(Box::new(reader) as Box<dyn AsyncRead + Unpin>).lines(),
            writer: Box::new(writer),
            pending: VecDeque::new(),
            next_id: 0,
            deadline,
        }
    }

    pub async fn write(&mut self, message: Value) -> Result<()> {
        let mut bytes = message.to_string().into_bytes();
        bytes.push(b'\n');
        self.writer.write_all(&bytes).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn read(&mut self) -> Result<Value> {
        let line = self.reader.next_line().await?.ok_or(Error::Disconnected)?;
        let msg: Value =
            serde_json::from_str(&line).map_err(|_| Error::Protocol("JSON decoding"))?;
        if !msg.is_object() || (msg.get("id").is_none() && msg["method"].as_str().is_none()) {
            return Err(Error::Protocol("message envelope"));
        }
        Ok(msg)
    }

    pub async fn call(&mut self, method: &'static str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        timeout(self.deadline, async {
            self.write(json!({"id": id, "method": method, "params": params}))
                .await?;
            loop {
                let msg = self.read().await?;
                if msg.get("id").is_some() {
                    if msg["method"].is_string() {
                        if let Some(approval) = self.decline_request(&msg).await? {
                            self.queue(Event::Approval(approval))?;
                        }
                        continue;
                    }
                    if msg["id"].as_u64() != Some(id) {
                        return Err(Error::Protocol("response ID"));
                    }
                    if let Some(err) = msg.get("error") {
                        let code = err["code"].as_i64().ok_or(Error::Protocol("error code"))?;
                        return Err(Error::Rpc {
                            method,
                            code,
                            hint: rpc_hint(code, err["message"].as_str().unwrap_or("")),
                        });
                    }
                    return msg
                        .get("result")
                        .cloned()
                        .ok_or(Error::Protocol("response result"));
                }
                if matches!(
                    msg["method"].as_str(),
                    Some(
                        "item/agentMessage/delta"
                            | "item/started"
                            | "item/completed"
                            | "turn/completed"
                    )
                ) {
                    self.queue(Event::Message(msg))?;
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout(method))?
    }

    fn queue(&mut self, event: Event) -> Result<()> {
        if self.pending.len() >= 4096 {
            return Err(Error::Protocol("early notification backlog"));
        }
        self.pending.push_back(event);
        Ok(())
    }

    pub async fn event(&mut self) -> Result<Event> {
        if let Some(msg) = self.pending.pop_front() {
            return Ok(msg);
        }
        self.read().await.map(Event::Message)
    }

    pub async fn decline_request(&mut self, msg: &Value) -> Result<Option<Approval>> {
        let id = msg.get("id").ok_or(Error::Protocol("server request ID"))?;
        let method = msg["method"]
            .as_str()
            .ok_or(Error::Protocol("unexpected response"))?;
        self.write(server_reply(id, method)).await?;
        Ok(approval(msg, method))
    }

    pub fn discard_thread_events(&mut self, thread: &str) {
        self.pending.retain(|event| match event {
            Event::Message(msg) => msg["params"]["threadId"] != thread,
            Event::Approval(approval) => approval.thread != thread,
        });
    }
}

fn approval(msg: &Value, method: &str) -> Option<Approval> {
    let kind = match method {
        "item/commandExecution/requestApproval" => ApprovalKind::Command,
        "item/fileChange/requestApproval" => ApprovalKind::FileChange,
        "item/permissions/requestApproval" => ApprovalKind::Permissions,
        "mcpServer/elicitation/request" | "item/tool/requestUserInput" => {
            ApprovalKind::ExternalInput
        }
        _ => return None,
    };
    let params = &msg["params"];
    Some(Approval {
        thread: params["threadId"].as_str()?.into(),
        turn: params["turnId"].as_str()?.into(),
        kind,
    })
}

fn server_reply(id: &Value, method: &str) -> Value {
    let result = match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"decision":"decline"})
        }
        "item/permissions/requestApproval" => json!({"permissions":{}, "scope":"turn"}),
        "mcpServer/elicitation/request" => json!({"action":"decline","content":null}),
        _ => {
            return json!({"id":id,"error":{"code":-32601,"message":"Unsupported in terminal chat"}});
        }
    };
    json!({"id":id,"result":result})
}

#[cfg(test)]
pub(crate) fn fixture(frames: &[Value]) -> Rpc {
    let mut bytes = Vec::new();
    for f in frames {
        bytes.extend_from_slice(f.to_string().as_bytes());
        bytes.push(b'\n');
    }
    Rpc::new(
        std::io::Cursor::new(bytes),
        tokio::io::sink(),
        Duration::from_secs(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn queues_early_notifications_and_declines_approvals() {
        let (client, wire) = tokio::io::duplex(4096);
        let (r, w) = tokio::io::split(client);
        let (sr, mut sw) = tokio::io::split(wire);
        let mut mock = BufReader::new(sr).lines();
        let mut rpc = Rpc::new(r, w, Duration::from_secs(1));
        let peer = async {
            let request: Value =
                serde_json::from_str(&mock.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["method"], "turn/start");
            sw.write_all(b"{\"method\":\"item/agentMessage/delta\",\"params\":{}}\n{\"id\":\"a\",\"method\":\"item/fileChange/requestApproval\"}\n").await.unwrap();
            let reply: Value =
                serde_json::from_str(&mock.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(reply, json!({"id":"a","result":{"decision":"decline"}}));
            sw.write_all(b"{\"id\":1,\"result\":{}}\n").await.unwrap();
        };
        let (result, ()) = tokio::join!(rpc.call("turn/start", json!({})), peer);
        result.unwrap();
        let Event::Message(msg) = rpc.event().await.unwrap() else {
            panic!("expected notification")
        };
        assert_eq!(msg["method"], "item/agentMessage/delta");
    }

    #[tokio::test]
    async fn rejects_malformed_missing_and_mismatched_responses() {
        for bytes in [
            b"bad\n".as_slice(),
            b"{}\n",
            b"{\"id\":2,\"result\":{}}\n",
            b"{\"id\":1}\n",
        ] {
            let mut rpc = Rpc::new(bytes, tokio::io::sink(), Duration::from_secs(1));
            assert!(matches!(
                rpc.call("initialize", json!({})).await,
                Err(Error::Protocol(_))
            ));
        }
        assert!(matches!(
            fixture(&[]).event().await,
            Err(Error::Disconnected)
        ));
    }

    #[tokio::test]
    async fn provider_error_does_not_expose_payload() {
        let mut rpc =
            fixture(&[json!({"id":1,"error":{"code":429,"message":"limit private-value"}})]);
        let e = rpc
            .call("turn/start", json!({}))
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("usage limit"));
        assert!(!e.contains("private-value"));
    }
}
