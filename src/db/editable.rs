//! A key identifies one message across revisions and delivery attempts.
use super::Tx;
use crate::contract::Binding;
use crate::model::{Delivery, Job, Result, Topic, msg_id, now};
use rusqlite::{OptionalExtension, params};
use serde_json::json;

impl Tx<'_> {
    pub fn bindings(&self, agent: &str, topic: &str) -> Result<Vec<Binding>> {
        let mut q = self.c.prepare(
            "SELECT k.key,m.id,m.content,k.revision,k.delivered,o.status
             FROM keyed_messages k JOIN messages m ON m.id=k.message
             JOIN outbox o ON o.message=m.id AND o.kind='publish'
             WHERE k.agent=? AND k.topic=? ORDER BY m.id",
        )?;
        Ok(q.query_map([agent, topic], |r| {
            Ok(Binding {
                key: r.get(0)?,
                msg_id: msg_id(r.get(1)?),
                content: r.get(2)?,
                revision: r.get(3)?,
                delivered: r.get(4)?,
                status: r.get(5)?,
            })
        })?
        .collect::<std::result::Result<_, _>>()?)
    }

    pub fn put_message(
        &self,
        agent: &str,
        topic: &Topic,
        key: &str,
        content: &str,
        silent: bool,
    ) -> Result<i64> {
        let existing: Option<i64> = self
            .c
            .query_row(
                "SELECT message FROM keyed_messages WHERE agent=? AND topic=? AND key=?",
                [agent, &topic.id, key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            if self.c.execute(
                "UPDATE messages SET content=? WHERE id=? AND content<>?",
                params![content, id, content],
            )? > 0
            {
                self.republish(id)?;
            }
            return Ok(id);
        }
        let id = self.append(&topic.id, Some(agent), None, content, now(), None)?;
        self.c.execute(
            "INSERT INTO keyed_messages(agent,topic,key,message) VALUES(?,?,?,?)",
            params![agent, topic.id, key, id],
        )?;
        self.enqueue(
            "publish",
            Some(id),
            topic.chat,
            Delivery::Publish {
                silent,
                text: String::new(),
                thread: 0,
                revision: 0,
                target: None,
            },
        )?;
        Ok(id)
    }

    fn republish(&self, id: i64) -> Result<()> {
        self.c.execute(
            "UPDATE keyed_messages SET revision=revision+1 WHERE message=?",
            [id],
        )?;
        // Preserve in-flight work, rate limits and unresolved initial sends.
        self.c.execute(
            "UPDATE outbox SET status='pending',next_attempt=0,attempts=0,error=NULL
             WHERE kind='publish' AND message=? AND status='done'",
            [id],
        )?;
        Ok(())
    }

    pub fn publication(&self, id: i64) -> Result<(String, i64)> {
        Ok(self.c.query_row(
            "SELECT m.content,k.revision FROM keyed_messages k
             JOIN messages m ON m.id=k.message WHERE m.id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    pub fn published(&self, job: &Job, revision: i64) -> Result<()> {
        let latest: i64 = self.c.query_row(
            "UPDATE keyed_messages SET delivered=? WHERE message=? RETURNING revision",
            params![revision, job.message],
            |r| r.get(0),
        )?;
        if latest == revision {
            return self.completed(job);
        }
        self.c.execute(
            "UPDATE outbox SET status='pending',attempts=0,next_attempt=0 WHERE id=?",
            [job.id],
        )?;
        Ok(())
    }

    pub fn pause_publish(&self, job: &Job, state: &str, detail: &str) -> Result<()> {
        self.c.execute(
            "UPDATE outbox SET status=?,error=? WHERE id=?",
            params![state, detail, job.id],
        )?;
        self.audit(
            "delivery",
            json!({"job":job.id,"status":state,"error":detail}),
        )
    }
}
