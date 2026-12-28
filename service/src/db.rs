//! Rows and files, on AWS or in memory. Everything the service keeps goes through here.
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use aws_sdk_dynamodb::error::SdkError;
use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::primitives::Blob;
use aws_sdk_dynamodb::types::{
    AttributeValue as Attr, Delete, DeleteRequest, Put, TransactWriteItem, WriteRequest,
};
use serde::{de::DeserializeOwned, Serialize};

use crate::Failure;

type Result<T> = std::result::Result<T, Failure>;

/// `kind` and `key` name a row; rows with the same `kind` are read together, in order of `key`.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub kind: String,
    pub key: String,
    pub doc: String,
    pub raw: Vec<u8>,
    /// Goes up with each change, so two writers notice each other.
    pub version: u64,
    /// Seconds since 1970 after which it is gone.
    pub until: Option<i64>,
}

impl Row {
    pub fn new(kind: String, key: impl Into<String>, doc: &impl Serialize) -> Self {
        Self {
            kind,
            key: key.into(),
            doc: serde_json::to_string(doc).unwrap_or_default(),
            version: 1,
            ..Self::default()
        }
    }

    pub fn raw(mut self, raw: Vec<u8>) -> Self {
        self.raw = raw;
        self
    }

    pub fn until(mut self, at: i64) -> Self {
        self.until = Some(at);
        self
    }

    pub fn read<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_str(&self.doc).map_err(|e| Failure::Broken(format!("{}: {e}", self.key)))
    }

    /// The same row with new contents, to be written only if nobody else changed it meanwhile.
    pub fn next(&self, doc: &impl Serialize) -> Op {
        let row = Self {
            doc: serde_json::to_string(doc).unwrap_or_default(),
            version: self.version + 1,
            ..self.clone()
        };
        Op::Put(row, When::Was(self.version))
    }
}

pub enum When {
    Always,
    New,
    Was(u64),
}

pub enum Op {
    Put(Row, When),
    /// Fails when it is already gone.
    Delete(String, String),
}

pub enum Db {
    Memory(Mutex<Memory>),
    Aws(Box<Aws>),
}

#[derive(Default)]
pub struct Memory {
    rows: BTreeMap<(String, String), Row>,
    files: HashMap<String, Vec<u8>>,
}

pub struct Aws {
    rows: aws_sdk_dynamodb::Client,
    files: aws_sdk_s3::Client,
    table: String,
    bucket: String,
}

fn broken(e: impl std::error::Error) -> Failure {
    let mut text = e.to_string();
    let mut inner = e.source();
    while let Some(e) = inner {
        text = format!("{text}: {e}");
        inner = e.source();
    }
    Failure::Broken(text)
}

fn text(s: &str) -> Attr {
    Attr::S(s.into())
}

fn from_attrs(a: &HashMap<String, Attr>) -> Row {
    let s = |n: &str| a.get(n).and_then(|v| v.as_s().ok()).cloned();
    let n = |n: &str| a.get(n).and_then(|v| v.as_n().ok()?.parse::<i64>().ok());
    Row {
        kind: s("kind").unwrap_or_default(),
        key: s("key").unwrap_or_default(),
        doc: s("doc").unwrap_or_default(),
        raw: a
            .get("raw")
            .and_then(|v| v.as_b().ok())
            .map(|b| b.as_ref().to_vec())
            .unwrap_or_default(),
        version: n("version").unwrap_or_default().unsigned_abs(),
        until: n("until"),
    }
}

fn to_item(op: Op, table: &str) -> Result<TransactWriteItem> {
    let item = TransactWriteItem::builder();
    Ok(match op {
        Op::Delete(kind, key) => {
            let d = Delete::builder()
                .table_name(table)
                .key("kind", text(&kind))
                .key("key", text(&key))
                .condition_expression("attribute_exists(version)");
            item.delete(d.build().map_err(broken)?)
        }
        Op::Put(row, when) => {
            let mut p = Put::builder()
                .table_name(table)
                .item("kind", text(&row.kind))
                .item("key", text(&row.key))
                .item("doc", text(&row.doc))
                .item("version", Attr::N(row.version.to_string()));
            if !row.raw.is_empty() {
                p = p.item("raw", Attr::B(Blob::new(row.raw)));
            }
            if let Some(until) = row.until {
                p = p.item("until", Attr::N(until.to_string()));
            }
            p = match when {
                When::Always => p,
                When::New => p.condition_expression("attribute_not_exists(version)"),
                When::Was(v) => p
                    .condition_expression("version = :was")
                    .expression_attribute_values(":was", Attr::N(v.to_string())),
            };
            item.put(p.build().map_err(broken)?)
        }
    }
    .build())
}

impl Db {
    pub fn memory() -> Self {
        Self::Memory(Mutex::default())
    }

    pub async fn aws(table: String, bucket: String) -> Self {
        let config = aws_config::load_from_env().await;
        let mut files = aws_sdk_s3::config::Builder::from(&config);
        // Stand-ins for S3 on this computer have no name for each bucket.
        files.set_force_path_style(Some(config.endpoint_url().is_some()));
        Self::Aws(Box::new(Aws {
            rows: aws_sdk_dynamodb::Client::new(&config),
            files: aws_sdk_s3::Client::from_conf(files.build()),
            table,
            bucket,
        }))
    }

    pub async fn get(&self, kind: &str, key: &str, now: i64) -> Result<Option<Row>> {
        let found = match self {
            Self::Memory(m) => lock(m).rows.get(&(kind.into(), key.into())).cloned(),
            Self::Aws(a) => a
                .rows
                .get_item()
                .table_name(&a.table)
                .key("kind", text(kind))
                .key("key", text(key))
                .consistent_read(true)
                .send()
                .await
                .map_err(broken)?
                .item()
                .map(from_attrs),
        };
        // AWS clears old rows some time later, not on the second.
        Ok(found.filter(|r| r.until.is_none_or(|u| u > now)))
    }

    /// Rows of a kind with `from <= key <= to`. Stops after about a megabyte.
    pub async fn list(&self, kind: &str, from: &str, to: &str) -> Result<Vec<Row>> {
        match self {
            Self::Memory(m) => {
                let mut size = 0;
                let range = (kind.to_string(), from.to_string())..=(kind.into(), to.into());
                Ok(lock(m)
                    .rows
                    .range(range)
                    .map(|(_, r)| r.clone())
                    .take_while(|r| {
                        let first = size == 0;
                        size += r.raw.len() + r.doc.len() + 1;
                        first || size < 1_000_000
                    })
                    .collect())
            }
            Self::Aws(a) => Ok(a
                .rows
                .query()
                .table_name(&a.table)
                .consistent_read(true)
                .key_condition_expression("kind = :k AND #key BETWEEN :from AND :to")
                .expression_attribute_names("#key", "key")
                .expression_attribute_values(":k", text(kind))
                // DynamoDB refuses an empty one, and every key here comes after a space.
                .expression_attribute_values(
                    ":from",
                    text(if from.is_empty() { " " } else { from }),
                )
                .expression_attribute_values(":to", text(to))
                .send()
                .await
                .map_err(broken)?
                .items()
                .iter()
                .map(from_attrs)
                .collect()),
        }
    }

    /// All of them or none. False when a condition did not hold.
    pub async fn write(&self, ops: Vec<Op>) -> Result<bool> {
        match self {
            Self::Memory(m) => {
                let mut m = lock(m);
                let holds = ops.iter().all(|op| match op {
                    Op::Delete(kind, key) => m.rows.contains_key(&(kind.clone(), key.clone())),
                    Op::Put(r, when) => {
                        let old = m.rows.get(&(r.kind.clone(), r.key.clone()));
                        match when {
                            When::Always => true,
                            When::New => old.is_none(),
                            When::Was(v) => old.is_some_and(|o| o.version == *v),
                        }
                    }
                });
                if holds {
                    for op in ops {
                        match op {
                            Op::Delete(kind, key) => m.rows.remove(&(kind, key)),
                            Op::Put(r, _) => m.rows.insert((r.kind.clone(), r.key.clone()), r),
                        };
                    }
                }
                Ok(holds)
            }
            Self::Aws(a) => {
                let mut call = a.rows.transact_write_items();
                for op in ops {
                    call = call.transact_items(to_item(op, &a.table)?);
                }
                match call.send().await {
                    Ok(_) => Ok(true),
                    Err(SdkError::ServiceError(e))
                        if matches!(
                            e.err(),
                            TransactWriteItemsError::TransactionCanceledException(_)
                        ) =>
                    {
                        Ok(false)
                    }
                    Err(e) => Err(broken(e)),
                }
            }
        }
    }

    /// Clears rows of a kind with `from <= key <= to`, however many there are.
    pub async fn clear(&self, kind: &str, from: &str, to: &str) -> Result<()> {
        loop {
            let rows = self.list(kind, from, to).await?;
            if rows.is_empty() {
                return Ok(());
            }
            match self {
                Self::Memory(m) => {
                    let mut m = lock(m);
                    for r in rows {
                        m.rows.remove(&(r.kind, r.key));
                    }
                }
                Self::Aws(a) => {
                    for some in rows.chunks(25) {
                        let mut call = a.rows.batch_write_item();
                        for r in some {
                            let gone = DeleteRequest::builder()
                                .key("kind", text(&r.kind))
                                .key("key", text(&r.key))
                                .build()
                                .map_err(broken)?;
                            let gone = WriteRequest::builder().delete_request(gone).build();
                            call = call.request_items(&a.table, vec![gone]);
                        }
                        // What was not done this time is found again by the next round.
                        call.send().await.map_err(broken)?;
                    }
                }
            }
        }
    }

    pub async fn put_file(&self, name: &str, body: Vec<u8>) -> Result<()> {
        match self {
            Self::Memory(m) => {
                lock(m).files.insert(name.into(), body);
            }
            Self::Aws(a) => {
                let call = a.files.put_object().bucket(&a.bucket).key(name);
                call.body(body.into()).send().await.map_err(broken)?;
            }
        }
        Ok(())
    }

    pub async fn get_file(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match self {
            Self::Memory(m) => Ok(lock(m).files.get(name).cloned()),
            Self::Aws(a) => {
                let got = a
                    .files
                    .get_object()
                    .bucket(&a.bucket)
                    .key(name)
                    .send()
                    .await;
                match got {
                    Ok(f) => Ok(Some(f.body.collect().await.map_err(broken)?.to_vec())),
                    Err(SdkError::ServiceError(e)) if e.err().is_no_such_key() => Ok(None),
                    Err(e) => Err(broken(e)),
                }
            }
        }
    }

    pub async fn clear_files(&self, start: &str) -> Result<()> {
        match self {
            Self::Memory(m) => lock(m).files.retain(|n, _| !n.starts_with(start)),
            Self::Aws(a) => loop {
                let call = a.files.list_objects_v2().bucket(&a.bucket).prefix(start);
                let found = call.send().await.map_err(broken)?;
                if found.contents().is_empty() {
                    break;
                }
                for name in found.contents().iter().filter_map(|f| f.key()) {
                    let call = a.files.delete_object().bucket(&a.bucket).key(name);
                    call.send().await.map_err(broken)?;
                }
            },
        }
        Ok(())
    }
}

fn lock(m: &Mutex<Memory>) -> std::sync::MutexGuard<'_, Memory> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
