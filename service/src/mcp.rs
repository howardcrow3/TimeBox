//! Answers an AI service. The shared tasks are open only inside `mcp`, and nothing of them is kept.
use serde_json::{json, Value};
use timebox_sync::wire::Append;
use timebox_sync::Stream;

use crate::oauth::Guest;
use crate::{no, Failure, Request, Response, Service};

impl Service {
    pub(crate) async fn mcp(
        &self,
        r: &Request,
        guest: &Guest,
        now: i64,
    ) -> Result<Response, Failure> {
        let _ = (guest, now, Stream::Shared, None::<Append>);
        let ask: Value = r.json()?;
        if ask.get("id").is_none() {
            return Ok(Response::empty(202));
        }
        Ok(Response::json(
            200,
            &json!({ "jsonrpc": "2.0", "id": ask["id"], "result": {} }),
        ))
    }
}
