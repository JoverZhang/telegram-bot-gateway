//! Persistent delivery jobs, retry scheduling and recovery after a restart.
use super::Tx;
use crate::model::{Delivery, Error, Job, Result, Topic, now};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

pub(super) fn recover(conn: &Connection) -> Result<()> {
    // A crash during an initial Telegram send may have lost its response.
    // An edit is safe to replay because it has a known Telegram message ID.
    conn.execute(
        "UPDATE outbox SET status='uncertain',error='interrupted initial publish'
         WHERE status='inflight' AND kind='publish' AND NOT EXISTS
         (SELECT 1 FROM telegram_messages t WHERE t.message=outbox.message)",
        [],
    )?;
    conn.execute(
        "UPDATE outbox SET status='pending' WHERE status='inflight'",
        [],
    )?;
    conn.execute(
        "UPDATE outbox SET next_attempt=0 WHERE status='blocked'",
        [],
    )?;
    Ok(())
}

impl Tx<'_> {
    pub fn enqueue(&self, kind: &str, msg: Option<i64>, chat: i64, p: Delivery) -> Result<()> {
        self.c.execute(
            "INSERT OR IGNORE INTO outbox(kind,message,chat,payload) VALUES(?,?,?,?)",
            params![
                kind,
                msg,
                chat,
                serde_json::to_string(&p).map_err(|_| Error::internal("invalid delivery"))?
            ],
        )?;
        Ok(())
    }

    pub fn due_jobs(&self) -> Result<Vec<Job>> {
        let mut query = self.c.prepare(
            "SELECT id,kind,message,chat,payload,attempts FROM outbox
             WHERE status IN ('pending','blocked') AND next_attempt<=? ORDER BY id",
        )?;
        let rows = query.query_map([now()], |row| {
            let raw: String = row.get(4)?;
            let payload = serde_json::from_str(&raw).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    4,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            Ok(Job {
                id: row.get(0)?,
                message: row.get(2)?,
                chat: row.get(3)?,
                payload,
                attempts: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn delivery_context(&self, message: i64) -> Result<(Topic, Option<i64>)> {
        let (topic, quote): (String, Option<i64>) = self.c.query_row(
            "SELECT topic,quote FROM messages WHERE id=?",
            [message],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((self.topic(&topic)?, quote))
    }

    pub fn earlier_send(&self, topic: &str, job: i64) -> Result<bool> {
        Ok(self.c.query_row(
            "SELECT EXISTS(SELECT 1 FROM outbox o JOIN messages m ON m.id=o.message
             WHERE o.kind='send' AND o.status<>'done' AND m.topic=? AND o.id<?)",
            params![topic, job],
            |row| row.get(0),
        )?)
    }

    pub fn platform_message(&self, message: i64, chat: i64) -> Result<Option<i64>> {
        Ok(self
            .c
            .query_row(
                "SELECT telegram_id FROM telegram_messages
             WHERE message=? AND chat=? ORDER BY telegram_id LIMIT 1",
                params![message, chat],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn claim(&self, job: i64) -> Result<()> {
        self.c.execute(
            "UPDATE outbox SET status='inflight',attempts=attempts+1,error=NULL WHERE id=?",
            [job],
        )?;
        Ok(())
    }

    pub fn defer(&self, job: i64, reason: &str, next: i64) -> Result<bool> {
        let changed: bool = self.c.query_row(
            "SELECT error IS NULL OR error<>? FROM outbox WHERE id=?",
            params![reason, job],
            |row| row.get(0),
        )?;
        self.c.execute(
            "UPDATE outbox SET status='blocked',error=?,next_attempt=? WHERE id=?",
            params![reason, next, job],
        )?;
        Ok(changed)
    }

    pub fn completed(&self, job: &Job) -> Result<()> {
        self.c.execute(
            "UPDATE outbox SET status='done',error=NULL WHERE id=?",
            [job.id],
        )?;
        self.audit("delivery", json!({"job":job.id,"status":"done"}))
    }

    pub fn failed(
        &self,
        job: &Job,
        detail: &str,
        delay: i64,
        blocked: bool,
        rate: bool,
    ) -> Result<()> {
        let next = now().saturating_add(delay.saturating_mul(1000));
        self.c.execute(
            "UPDATE outbox SET status=?,next_attempt=?,error=? WHERE id=?",
            params![
                if blocked { "blocked" } else { "pending" },
                next,
                detail,
                job.id
            ],
        )?;
        if rate {
            self.set_meta("telegram_blocked_until", &next.to_string())?;
        }
        self.audit(
            "delivery",
            json!({"job":job.id,"status":"retry","error":detail}),
        )
    }
}
