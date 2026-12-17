use super::*;
use crate::{
    model::{Delivery, Job, now},
    telegram::Failure,
};
impl Gateway {
    pub async fn prepare_delivery(&self) -> Result<Option<Job>> {
        self.db
            .run(true, |tx| {
                if tx
                    .meta("telegram_blocked_until")?
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0)
                    > now()
                {
                    return Ok(None);
                }
                for mut job in tx.due_jobs()? {
                    if let Some(message) = job.message {
                        let (topic, quote) = tx.delivery_context(message)?;
                        match &mut job.payload {
                            Delivery::Send { quote: target, .. } => {
                                let reason = if !topic.available || topic.closed {
                                    Some("Topic closed or Group unavailable")
                                } else if tx.earlier_send(&topic.id, job.id)? {
                                    Some("waiting for earlier send in Topic")
                                } else {
                                    None
                                };
                                if let Some(reason) = reason {
                                    defer(tx, &job, reason)?;
                                    continue;
                                }
                                if let Some(quote) = quote {
                                    *target = tx.platform_message(quote, job.chat)?;
                                    if target.is_none() {
                                        defer(tx, &job, "waiting for quoted message delivery")?;
                                        continue;
                                    }
                                }
                            }
                            Delivery::Publish {
                                text,
                                thread,
                                revision,
                                target,
                                ..
                            } => {
                                if topic.closed || !topic.available {
                                    defer(tx, &job, "Topic closed or Group unavailable")?;
                                    continue;
                                }
                                *thread = topic.thread;
                                (*text, *revision) = tx.publication(message)?;
                                *target = tx.platform_message(message, job.chat)?;
                            }
                            Delivery::Heart { target } => {
                                *target = tx.platform_message(message, job.chat)?;
                                if target.is_none() {
                                    defer(tx, &job, "waiting for message delivery before receipt")?;
                                    continue;
                                }
                            }
                        }
                    }
                    tx.claim(job.id)?;
                    return Ok(Some(job));
                }
                Ok(None)
            })
            .await
    }
    pub async fn complete_delivery(
        &self,
        job: Job,
        result: std::result::Result<Option<i64>, Failure>,
    ) -> Result<()> {
        self.db
            .run(true, move |tx| match result {
                Ok(platform_id) => {
                    if let (Some(message), Some(platform_id)) = (job.message, platform_id) {
                        tx.map(job.chat, platform_id, message)?;
                    }
                    if let Delivery::Publish { revision, .. } = &job.payload {
                        return tx.published(&job, *revision);
                    }
                    tx.completed(&job)
                }
                Err(e) => {
                    if let Delivery::Publish { target, .. } = &job.payload {
                        let state = if target.is_none()
                            && (e.code == 0 || e.code >= 500 || e.code == 408)
                        {
                            Some("uncertain")
                        } else if (400..500).contains(&e.code) && !matches!(e.code, 429 | 408) {
                            Some("rejected")
                        } else {
                            None
                        };
                        if let Some(state) = state {
                            eprintln!("publication {} {state}: {}", job.id, e.detail);
                            return tx.pause_publish(&job, state, &e.detail);
                        }
                    }
                    let blocked = (400..500).contains(&e.code) && e.code != 429;
                    let delay = if blocked {
                        60
                    } else {
                        e.retry_after
                            .unwrap_or_else(|| 1_i64 << job.attempts.min(8))
                    };
                    eprintln!(
                        "delivery {} (message {:?}) failed: {}; retry in {delay}s",
                        job.id, job.message, e.detail
                    );
                    tx.failed(&job, &e.detail, delay.max(1), blocked, e.code == 429)
                }
            })
            .await
    }
}

fn defer(tx: &crate::db::Tx<'_>, job: &Job, reason: &str) -> Result<()> {
    if tx.defer(job.id, reason, now() + 1_000)? {
        eprintln!(
            "delivery {} (message {:?}) blocked: {reason}",
            job.id, job.message
        );
    }
    Ok(())
}
