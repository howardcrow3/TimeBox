//! What a person's own devices ask for.
use serde::{Deserialize, Serialize};
use timebox_sync::wire::{
    Append, Appended, Approve, Asking, Change, Changes, Connection, Copy, Link, Locked, Members,
    NewCopy, NewSpace, Problem, Remove, Zone, MOST_CHANGE, MOST_PART,
};
use timebox_sync::{text, Public, Stream};

use crate::db::{Op, Row, When};
use crate::{no, Failure, Request, Response, Service};

type Result<T> = std::result::Result<T, Failure>;

const LINK_SECONDS: i64 = 600;
const MOST_DEVICES: usize = 20;
const MOST_CONNECTIONS: usize = 10;
const MOST_PARTS: u32 = 40;
/// Changes since the last full copy. The apps make one long before this.
const MOST_CHANGES: u64 = 5_000;
const WAIT: u32 = 30;
const NOT_SYNCING: &str = "This device is not in your TimeBox sync any more. Link it again.";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Member {
    pub space: String,
    pub public: Public,
    /// The recovery code, which can only read the keyring and let a new device in.
    pub recovery: bool,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Head {
    pub last: u64,
    pub cleared: u64,
    pub copy: Option<Copy>,
    /// Until when a signed-in device waits to be let in. Only for private changes.
    #[serde(default)]
    pub asked: i64,
}

pub(crate) fn space(id: &str) -> String {
    format!("S#{id}")
}

fn stream(space: &str, s: Stream) -> String {
    format!("T#{space}#{s}")
}

fn number(n: u64) -> String {
    format!("n{n:020}")
}

fn part(space: &str, s: Stream, upto: u64, part: u32) -> String {
    format!("{space}/{s}/{upto}/{part}")
}

fn which(s: &str) -> Result<Stream> {
    match s {
        "private" => Ok(Stream::Private),
        "shared" => Ok(Stream::Shared),
        _ => no(404, "not_found", "There is no such list."),
    }
}

fn count<T: std::str::FromStr>(s: &str) -> Result<T> {
    s.parse().or_else(|_| {
        no(
            400,
            "bad_request",
            "That is not a number TimeBox sync knows.",
        )
    })
}

fn tidy(code: &str) -> Result<String> {
    text::tidy(code).or_else(|_| no(404, "no_code", NO_CODE))
}

const NO_CODE: &str = "That code is not right, or it is more than 10 minutes old.";

impl Service {
    pub(crate) async fn device(&self, r: &Request, now: i64) -> Result<Response> {
        let id = r.header("x-tb-device");
        let time: i64 = r.header("x-tb-time").parse().unwrap_or_default();
        let path = match r.query.as_str() {
            "" => r.path.clone(),
            q => format!("{}?{q}", r.path),
        };
        if !timebox_sync::verify(id, &r.method, &path, time, &r.body, r.header("x-tb-sign")) {
            return no(401, "not_signed", NOT_SYNCING);
        }
        if (now - time).abs() > 300 {
            return no(
                401,
                "wrong_time",
                "The clock on this device is wrong. Set it, then sync again.",
            );
        }
        let parts: Vec<&str> = r.path.split('/').skip(2).collect();
        let known = self.db.get(&format!("D#{id}"), "-", now).await?;
        let known = known.map(|k| k.read::<Member>()).transpose()?;
        match (r.method.as_str(), parts.as_slice()) {
            ("POST", ["space"]) if known.is_none() => return self.start(r, id, now).await,
            ("POST", ["links"]) if known.is_none() => return self.ask_link(r, id, now).await,
            ("POST", ["space" | "links"]) => {
                return no(409, "exists", "Sync is already on for this device.")
            }
            _ => {}
        }
        match (r.method.as_str(), parts.as_slice()) {
            ("POST", ["signin"]) => return self.signed_in(r, id, known.as_ref(), now).await,
            ("POST", ["ask"]) if known.is_none() => return self.ask(r, id, now).await,
            ("GET", ["ask"]) if known.is_none() => return self.see_own(id, now).await,
            ("POST", ["ask", "told"]) if known.is_none() => return self.tell(r, id, now).await,
            _ => {}
        }
        let Some(me) = known else {
            return no(403, "not_linked", NOT_SYNCING);
        };
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", ["keyring"]) => return self.keyring(&me, id, now).await,
            ("GET", ["members"]) => {
                return Ok(Response::json(200, &self.members(&me.space).await?.1))
            }
            ("GET", ["links", find]) => return self.see_link(find, now).await,
            ("POST", ["links", find]) => return self.approve_link(r, &me, find, now).await,
            ("DELETE", ["space"]) => return self.forget(&me.space, id, now).await,
            _ if me.recovery => {
                return no(
                    403,
                    "recovery_only",
                    "The recovery code can only add a device.",
                )
            }
            _ => {}
        }
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", ["changes"]) => {
                let s = which(&r.asked("stream").unwrap_or_default())?;
                let after = count(&r.asked("after").unwrap_or_default())?;
                Ok(Response::json(
                    200,
                    &self.changes(&me.space, s, after, now).await?,
                ))
            }
            ("POST", ["changes"]) => {
                let a: Append = r.json()?;
                match self.append(&me.space, &a, now).await? {
                    Ok(last) => Ok(Response::json(200, &Appended { last })),
                    Err(last) => Ok(Response::json(
                        409,
                        &Problem {
                            error: "behind".into(),
                            message: "Another device came first.".into(),
                            last: Some(last),
                        },
                    )),
                }
            }
            ("PUT", ["copy", s, upto, n]) => {
                let (s, upto, n) = (which(s)?, count(upto)?, count(n)?);
                if r.body.is_empty() || r.body.len() > MOST_PART || n >= MOST_PARTS {
                    return no(413, "too_big", "There is too much to sync.");
                }
                self.db
                    .put_file(&part(&me.space, s, upto, n), r.body.clone())
                    .await?;
                Ok(Response::empty(204))
            }
            ("POST", ["copy"]) => self.use_copy(&me.space, &r.json()?, now).await,
            ("GET", ["copy", s]) => match self.head(&me.space, which(s)?, now).await?.0.copy {
                Some(c) => Ok(Response::json(200, &c)),
                None => no(404, "no_copy", "There is no full copy yet."),
            },
            ("GET", ["copy", s, upto, n]) => {
                let file = self
                    .copy_part(&me.space, which(s)?, count(upto)?, count(n)?)
                    .await?;
                Ok(Response {
                    status: 200,
                    headers: vec![],
                    body: file,
                }
                .with("content-type", "application/octet-stream".into()))
            }
            ("GET", ["asks"]) => self.see_asks(&me.space, now).await,
            ("POST", ["asks", device]) => self.allow(r, &me, device, now).await,
            ("DELETE", ["asks", device]) => self.refuse(&me.space, device).await,
            ("POST", ["asks", device, "answer"]) => {
                self.answer_ask(r, &me.space, device, now).await
            }
            ("POST", ["devices", "remove"]) => self.remove(r, &me.space).await,
            ("PUT", ["zone"]) => self.set_zone(r, &me.space).await,
            ("DELETE", ["connections", ai]) => self.disconnect(&me.space, ai).await,
            ("GET", ["asking", code]) => {
                let (_, a) = self.asking(&tidy(code)?, now).await?;
                Ok(Response::json(
                    200,
                    &Asking {
                        name: a.name,
                        site: a.site,
                        lockbox: a.lockbox,
                    },
                ))
            }
            ("POST", ["asking", code]) => self.let_in(r, &me.space, &tidy(code)?, now).await,
            _ => no(
                404,
                "not_found",
                "This TimeBox is newer or older than its sync service.",
            ),
        }
    }

    async fn start(&self, r: &Request, id: &str, now: i64) -> Result<Response> {
        let new: NewSpace = r.json()?;
        if new.device.id() != id || new.recovery.id() == id {
            return no(400, "bad_request", "TimeBox sync did not understand that.");
        }
        self.few("space", r, 20, now).await?;
        let space_id = text::encode(&timebox_sync::random::<16>());
        let mut ops = self.start_signed_in(id, &space_id, new.over, now).await?;
        ops.push(Op::Put(Row::new(space(&space_id), "meta", &now), When::New));
        ops.extend(join(&space_id, new.device, new.keyring.0, false));
        ops.push(proof(&space_id, &new.recovery, &new.proof));
        ops.extend(join(&space_id, new.recovery, new.recovery_keyring.0, true));
        for s in [Stream::Private, Stream::Shared] {
            ops.push(Op::Put(
                Row::new(stream(&space_id, s), "head", &Head::default()),
                When::New,
            ));
        }
        if !self.db.write(ops).await? {
            return no(409, "exists", "Sync is already on for this device.");
        }
        Ok(Response::empty(201))
    }

    async fn ask_link(&self, r: &Request, id: &str, now: i64) -> Result<Response> {
        let link: Link = r.json()?;
        if link.device.id() != id || link.find.len() != 43 {
            return no(400, "bad_request", "TimeBox sync did not understand that.");
        }
        self.few("link", r, 100, now).await?;
        let row = Row::new(format!("L#{}", link.find), "-", &link);
        self.db
            .write(vec![Op::Put(row.until(now + LINK_SECONDS), When::Always)])
            .await?;
        Ok(Response::empty(201))
    }

    async fn see_link(&self, find: &str, now: i64) -> Result<Response> {
        match self.db.get(&format!("L#{find}"), "-", now).await? {
            Some(row) => Ok(Response::json(200, &row.read::<Link>()?)),
            None => no(404, "no_code", NO_CODE),
        }
    }

    async fn approve_link(
        &self,
        r: &Request,
        me: &Member,
        find: &str,
        now: i64,
    ) -> Result<Response> {
        let kind = format!("L#{find}");
        let Some(row) = self.db.get(&kind, "-", now).await? else {
            return no(404, "no_code", NO_CODE);
        };
        let link: Link = row.read()?;
        let ops = vec![Op::Delete(kind, "-".into())];
        self.add(&r.json()?, me, link.device, ops, now).await
    }

    /// Puts a device in, along with `ops`.
    pub(crate) async fn add(
        &self,
        approve: &Approve,
        me: &Member,
        device: Public,
        mut ops: Vec<Op>,
        now: i64,
    ) -> Result<Response> {
        let (meta, members) = self.members(&me.space).await?;
        if members.devices.len() >= MOST_DEVICES {
            return no(
                409,
                "too_many",
                "You have 20 devices in sync. Remove one first.",
            );
        }
        ops.push(meta.next(&now));
        if let Some(p) = &approve.proof {
            ops.push(proof(&me.space, &device, p));
        }
        ops.extend(join(&me.space, device, approve.keyring.0.clone(), false));
        self.all(ops).await?;
        Ok(Response::empty(201))
    }

    async fn keyring(&self, me: &Member, id: &str, now: i64) -> Result<Response> {
        let get = |what| {
            let key = format!("{what}#{id}");
            async move { self.db.get(&space(&me.space), &key, now).await }
        };
        match get("keyring").await? {
            Some(row) => {
                let keyring = Locked(row.raw);
                let proof = get("proof").await?.map(|row| Locked(row.raw));
                Ok(Response::json(200, &Approve { keyring, proof }))
            }
            None => no(403, "not_linked", NOT_SYNCING),
        }
    }

    /// Everyone who is in, with the row that has to be changed along with them.
    pub(crate) async fn members(&self, id: &str) -> Result<(Row, Members)> {
        let mut meta = None;
        let (mut devices, mut recovery, mut connections) = (vec![], None, vec![]);
        for row in self.db.list(&space(id), "", "~").await? {
            match row.key.split('#').next() {
                Some("meta") => meta = Some(row),
                Some("ai") => connections.push(row.read()?),
                Some("device") => {
                    let m: Member = row.read()?;
                    if m.recovery {
                        recovery = Some(m.public);
                    } else {
                        devices.push(m.public);
                    }
                }
                _ => {}
            }
        }
        match (meta, recovery) {
            (Some(meta), Some(recovery)) => Ok((
                meta,
                Members {
                    devices,
                    recovery,
                    connections,
                },
            )),
            _ => no(403, "not_linked", NOT_SYNCING),
        }
    }

    pub(crate) async fn all(&self, ops: Vec<Op>) -> Result<()> {
        if self.db.write(ops).await? {
            return Ok(());
        }
        no(
            409,
            "changed",
            "Something else changed at the same moment. Try again.",
        )
    }

    async fn remove(&self, r: &Request, id: &str) -> Result<Response> {
        let remove: Remove = r.json()?;
        let (meta, members) = self.members(id).await?;
        if !members.devices.iter().any(|d| d.id() == remove.device) {
            return no(404, "not_found", "That device is already gone.");
        }
        let mut stay: Vec<String> = members.devices.iter().map(Public::id).collect();
        stay.retain(|d| *d != remove.device);
        stay.push(members.recovery.id());
        stay.extend(members.connections.into_iter().map(|c| c.id));
        let mut given: Vec<&String> = remove.keyrings.iter().map(|k| &k.id).collect();
        stay.sort();
        given.sort();
        // Anyone left out would be locked out by the next change.
        if stay.iter().collect::<Vec<_>>() != given {
            return no(
                409,
                "changed",
                "Your devices changed at the same moment. Try again.",
            );
        }
        let mut ops = vec![
            meta.next(&0),
            Op::Delete(format!("D#{}", remove.device), "-".into()),
            Op::Delete(space(id), format!("device#{}", remove.device)),
            Op::Delete(space(id), format!("keyring#{}", remove.device)),
        ];
        ops.extend(
            remove
                .keyrings
                .into_iter()
                .map(|k| Op::Put(keyring_row(id, &k.id, k.keyring.0), When::Always)),
        );
        self.all(ops).await?;
        Ok(Response::empty(204))
    }

    async fn set_zone(&self, r: &Request, id: &str) -> Result<Response> {
        let zone: Zone = r.json()?;
        if timebox_core::Zone::named(&zone.zone).is_none() {
            return no(
                400,
                "bad_request",
                "TimeBox sync does not know that time zone.",
            );
        }
        let row = Row::new(space(id), "zone", &zone.zone);
        self.db.write(vec![Op::Put(row, When::Always)]).await?;
        Ok(Response::empty(204))
    }

    async fn disconnect(&self, id: &str, ai: &str) -> Result<Response> {
        let (meta, _) = self.members(id).await?;
        let gone = |key| Op::Delete(space(id), format!("{key}#{ai}"));
        if !self
            .db
            .write(vec![meta.next(&0), gone("ai"), gone("keyring")])
            .await?
        {
            return no(404, "not_found", "That connection is already gone.");
        }
        Ok(Response::empty(204))
    }

    async fn let_in(&self, r: &Request, id: &str, code: &str, now: i64) -> Result<Response> {
        let (row, mut asking) = self.asking(code, now).await?;
        let approve: Approve = r.json()?;
        let (meta, members) = self.members(id).await?;
        if members.connections.len() >= MOST_CONNECTIONS {
            return no(
                409,
                "too_many",
                "You have 10 AI connections. Remove one first.",
            );
        }
        let ai = text::encode(&timebox_sync::random::<16>());
        let connection = Connection {
            id: ai.clone(),
            name: asking.name.clone(),
            lockbox: asking.lockbox,
            since: now,
        };
        asking.approved = Some((id.into(), ai.clone()));
        self.all(vec![
            meta.next(&now),
            row.next(&asking),
            Op::Put(
                Row::new(space(id), format!("ai#{ai}"), &connection),
                When::New,
            ),
            Op::Put(keyring_row(id, &ai, approve.keyring.0), When::New),
        ])
        .await?;
        Ok(Response::json(201, &connection))
    }

    /// Ends sync for everyone. The device that asked goes last, so it can ask again if this stops halfway.
    async fn forget(&self, id: &str, asked: &str, now: i64) -> Result<Response> {
        for s in [Stream::Private, Stream::Shared] {
            self.db.clear(&stream(id, s), "", "~").await?;
        }
        self.db.clear_files(&format!("{id}/")).await?;
        self.forget_accounts(id, now).await?;
        for row in self.db.list(&space(id), "device#", "device#~").await? {
            let device = &row.key["device#".len()..];
            if device != asked {
                self.db.clear(&format!("D#{device}"), "-", "-").await?;
            }
        }
        self.db.clear(&space(id), "", "~").await?;
        self.db.clear(&format!("D#{asked}"), "-", "-").await?;
        Ok(Response::empty(204))
    }

    pub(crate) async fn head(&self, id: &str, s: Stream, now: i64) -> Result<(Head, Row)> {
        match self.db.get(&stream(id, s), "head", now).await? {
            Some(row) => Ok((row.read()?, row)),
            None => no(403, "not_linked", NOT_SYNCING),
        }
    }

    pub(crate) async fn changes(
        &self,
        id: &str,
        s: Stream,
        after: u64,
        now: i64,
    ) -> Result<Changes> {
        let (head, _) = self.head(id, s, now).await?;
        let mut out = Changes {
            changes: vec![],
            last: head.last,
            copy: after < head.cleared,
            wait: WAIT,
            asking: head.asking(now),
        };
        if !out.copy && after < head.last {
            let rows = self
                .db
                .list(&stream(id, s), &number(after + 1), &number(head.last))
                .await?;
            for row in rows {
                out.changes.push(Change {
                    number: count(&row.key[1..])?,
                    data: Locked(row.raw),
                });
            }
            // They were cleared between the two reads.
            if out.changes.first().is_none_or(|c| c.number != after + 1) {
                out.changes.clear();
                out.copy = true;
            }
        }
        Ok(out)
    }

    /// The new last number, or the real one when `after` is not it.
    pub(crate) async fn append(
        &self,
        id: &str,
        a: &Append,
        now: i64,
    ) -> Result<std::result::Result<u64, u64>> {
        if a.data.0.is_empty() || a.data.0.len() > MOST_CHANGE {
            return no(413, "too_big", "That change is too big to sync.");
        }
        let (mut head, row) = self.head(id, a.stream, now).await?;
        if head.last != a.after {
            return Ok(Err(head.last));
        }
        if head.last - head.cleared >= MOST_CHANGES {
            return no(
                413,
                "copy_needed",
                "Too many changes are waiting. Update TimeBox on this device.",
            );
        }
        head.last += 1;
        let change = Row::new(stream(id, a.stream), number(head.last), &()).raw(a.data.0.clone());
        if self
            .db
            .write(vec![row.next(&head), Op::Put(change, When::New)])
            .await?
        {
            return Ok(Ok(head.last));
        }
        Ok(Err(self.head(id, a.stream, now).await?.0.last))
    }

    pub(crate) async fn copy_part(
        &self,
        id: &str,
        s: Stream,
        upto: u64,
        n: u32,
    ) -> Result<Vec<u8>> {
        match self.db.get_file(&part(id, s, upto, n)).await? {
            Some(file) => Ok(file),
            None => no(404, "no_copy", "That copy was replaced by a newer one."),
        }
    }

    async fn use_copy(&self, id: &str, new: &NewCopy, now: i64) -> Result<Response> {
        let (s, copy) = (new.stream, new.copy);
        let (mut head, row) = self.head(id, s, now).await?;
        let old = head.copy;
        if copy.upto > head.last
            || old.is_some_and(|c| c.upto >= copy.upto)
            || !(1..=MOST_PARTS).contains(&copy.parts)
        {
            return no(409, "old_copy", "There is a newer copy.");
        }
        // Changes are cleared on the strength of this copy, so it has to be all there.
        for n in 0..copy.parts {
            self.copy_part(id, s, copy.upto, n).await?;
        }
        head.copy = Some(copy);
        head.cleared = copy.upto;
        self.all(vec![row.next(&head)]).await?;
        self.db
            .clear(&stream(id, s), &number(0), &number(copy.upto))
            .await?;
        if let Some(old) = old {
            self.db
                .clear_files(&format!("{id}/{s}/{}/", old.upto))
                .await?;
        }
        Ok(Response::empty(204))
    }
}

fn keyring_row(id: &str, who: &str, keyring: Vec<u8>) -> Row {
    Row::new(space(id), format!("keyring#{who}"), &()).raw(keyring)
}

fn proof(id: &str, who: &Public, proof: &Locked) -> Op {
    let row = Row::new(space(id), format!("proof#{}", who.id()), &());
    Op::Put(row.raw(proof.0.clone()), When::Always)
}

/// A device, or the recovery code, becomes part of a space.
fn join(id: &str, public: Public, keyring: Vec<u8>, recovery: bool) -> [Op; 3] {
    let who = public.id();
    let member = Member {
        space: id.into(),
        public,
        recovery,
    };
    [
        Op::Put(Row::new(format!("D#{who}"), "-", &member), When::New),
        Op::Put(
            Row::new(space(id), format!("device#{who}"), &member),
            When::New,
        ),
        Op::Put(keyring_row(id, &who, keyring), When::New),
    ]
}
