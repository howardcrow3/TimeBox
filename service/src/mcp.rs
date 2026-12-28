//! Answers an AI service with the same tools as on the person's own computer. The shared tasks are
//! open only inside `mcp`, in memory, and nothing of them is kept or logged.
use serde_json::{json, Value};
use timebox_core::{Change, Scope, Store, Zone};
use timebox_mcp::Server;
use timebox_sync::wire::{Append, Locked, MOST_PART};
use timebox_sync::Stream;

use crate::devices::space;
use crate::oauth::Guest;
use crate::{no, Failure, Request, Response, Service};

type Result<T> = std::result::Result<T, Failure>;

const SHARED: Stream = Stream::Shared;

fn broken(e: impl std::fmt::Display) -> Failure {
    Failure::Broken(format!("the shared tasks: {e}"))
}

impl Service {
    pub(crate) async fn mcp(&self, r: &Request, guest: &Guest, now: i64) -> Result<Response> {
        let ask: Value = r.json()?;
        if !ask.is_object() {
            return no(400, "bad_request", "Send one message at a time.");
        }
        if ask.get("id").is_none() {
            return Ok(Response::empty(202));
        }
        let mut store = Store::in_memory().map_err(broken)?;
        // Email tasks are never made here, so their key is not needed.
        store
            .sync_as(
                &format!("ai-{}", guest.connection),
                &timebox_sync::random::<32>(),
            )
            .map_err(broken)?;
        let works = ask["method"] == "tools/call";
        let mut last = 0;
        if works {
            if let Some(row) = self.db.get(&space(&guest.space), "zone", now).await? {
                if let Some(zone) = Zone::named(&row.read::<String>()?) {
                    store.set_zone(zone);
                }
            }
            for mut changes in self.shared(guest, &mut last, now).await? {
                // One from a clock far ahead would win over everything after it.
                changes.retain(|c| c.at < (now + 86_400) * 1000);
                store.apply(&changes).map_err(broken)?;
            }
            store.keep_shared().map_err(broken)?;
        }
        let (answer, made) = {
            let mut server = Server::new(store);
            // Each request stands alone, so say again who is asking.
            let hello = json!({ "id": 0, "method": "initialize", "params": { "clientInfo": { "name": guest.name } } });
            server.answer(&hello);
            let answer = server.answer(&ask);
            let made = server.store().outgoing(Scope::Shared, 0).map_err(broken)?.0;
            (answer, made)
        };
        if works && !made.is_empty() {
            self.save(guest, &made, last, now).await?;
        }
        Ok(answer.map_or_else(|| Response::empty(202), |a| Response::json(200, &a)))
    }

    /// Everything shared after `last`, which is moved on.
    async fn shared(&self, guest: &Guest, last: &mut u64, now: i64) -> Result<Vec<Vec<Change>>> {
        let mut out = vec![];
        loop {
            let got = self.changes(&guest.space, SHARED, *last, now).await?;
            if got.copy {
                let Some(copy) = self.head(&guest.space, SHARED, now).await?.0.copy else {
                    return Err(broken("changes are gone and there is no copy"));
                };
                let mut locked = Vec::with_capacity(MOST_PART);
                for n in 0..copy.parts {
                    locked.extend(self.copy_part(&guest.space, SHARED, copy.upto, n).await?);
                }
                let plain = guest
                    .keys
                    .open_copy(SHARED, copy.upto, &locked)
                    .map_err(broken)?;
                out = vec![serde_json::from_slice(&plain).map_err(|_| broken("a copy"))?];
                *last = copy.upto;
                continue;
            }
            let before = *last;
            for c in got.changes {
                let plain = guest.keys.open_change(SHARED, &c.data.0).map_err(broken)?;
                out.push(serde_json::from_slice(&plain).map_err(|_| broken("a change"))?);
                *last = c.number;
            }
            if *last >= got.last || *last == before {
                return Ok(out);
            }
        }
    }

    async fn save(&self, guest: &Guest, made: &[Change], mut after: u64, now: i64) -> Result<()> {
        let plain = serde_json::to_vec(made).map_err(|_| broken("what changed"))?;
        for _ in 0..8 {
            let data = Locked(guest.keys.lock_change(SHARED, &plain));
            match self
                .append(
                    &guest.space,
                    &Append {
                        stream: SHARED,
                        after,
                        data,
                    },
                    now,
                )
                .await?
            {
                Ok(_) => return Ok(()),
                // Others came first. Changes can be taken in in any order, so ours stay as they are.
                Err(last) => after = last,
            }
        }
        no(
            503,
            "busy",
            "Too much is changing at once. Try again in a minute.",
        )
    }
}
