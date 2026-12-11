//! SQLite adapter for Tutor sessions and slots (`docs/contracts/chat.md` §6).

use async_trait::async_trait;
use domain::{
    IntegratedProblem, Probe, RepositoryError, SessionResult, SkillKey, SkillLevel, Slot, SlotPlan,
    TopicId, TutorSession, TutorSessionId, TutorSessionRepository, UserId,
};
use serde_json::{Value, json};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use time::OffsetDateTime;

use crate::repositories::{constraint, corrupt, format_ts, parse_id, parse_ts, storage};
use crate::skills::probe_str;

#[derive(Clone)]
pub struct SqliteTutorSessionRepository {
    pool: SqlitePool,
}

impl SqliteTutorSessionRepository {
    #[must_use]
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn result_to_json(r: &SessionResult) -> String {
    json!({
        "passed": r.passed,
        "pending_count": r.pending_count,
        "level_changes": r.level_changes.iter().map(|c| json!({
            "skill_key": c.skill_key.as_str(),
            "from": c.from.get(),
            "to": c.to.get(),
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

fn result_from_json(raw: &str) -> Option<SessionResult> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let passed = match &v["passed"] {
        Value::Null => None,
        p => Some(p.as_bool()?),
    };
    let level = |x: &Value| SkillLevel::new(u8::try_from(x.as_u64()?).ok()?).ok();
    let level_changes = v["level_changes"]
        .as_array()?
        .iter()
        .map(|c| {
            Some(domain::LevelChange {
                skill_key: SkillKey::parse(c["skill_key"].as_str()?).ok()?,
                from: level(&c["from"])?,
                to: level(&c["to"])?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(SessionResult {
        passed,
        level_changes,
        pending_count: u32::try_from(v["pending_count"].as_u64()?).ok()?,
    })
}

fn points_to_json(points: &[String]) -> String {
    Value::from(points.to_vec()).to_string()
}

fn points_from_json(raw: &str) -> Option<Vec<String>> {
    serde_json::from_str::<Value>(raw)
        .ok()?
        .as_array()?
        .iter()
        .map(|p| p.as_str().map(str::to_owned))
        .collect()
}

fn plan_from_json(raw: &str) -> Option<Vec<SkillKey>> {
    points_from_json(raw)?
        .iter()
        .map(|k| SkillKey::parse(k).ok())
        .collect()
}

macro_rules! session_select {
    () => {
        "SELECT id, user_id, topic_id, mode, assessment_kind, branch_key, \
    opened_from, status, result, for_recheck, plan, preparation_job_id, created_at, \
    finished_at, last_message_at \
    FROM tutor_sessions"
    };
}

fn session_from_row(row: &SqliteRow) -> Result<(UserId, TutorSession), RepositoryError> {
    let get = |c: &str| -> Result<String, RepositoryError> { row.try_get(c).map_err(storage) };
    let opt =
        |c: &str| -> Result<Option<String>, RepositoryError> { row.try_get(c).map_err(storage) };
    let id = get("id")?;
    let bad = |what: &str| corrupt(what, &id);
    let for_recheck: i64 = row.try_get("for_recheck").map_err(storage)?;
    let session = TutorSession {
        id: TutorSessionId::new(parse_id(&id)?),
        topic_id: TopicId::new(parse_id(&get("topic_id")?)?),
        mode: get("mode")?.parse().map_err(|_| bad("session mode"))?,
        assessment_kind: opt("assessment_kind")?
            .map(|k| k.parse().map_err(|_| bad("assessment kind")))
            .transpose()?,
        branch_key: opt("branch_key")?
            .map(|k| SkillKey::parse(&k).map_err(|_| bad("branch key")))
            .transpose()?,
        opened_from: get("opened_from")?
            .parse()
            .map_err(|_| bad("session opened_from"))?,
        status: get("status")?.parse().map_err(|_| bad("session status"))?,
        result: opt("result")?
            .map(|r| result_from_json(&r).ok_or_else(|| bad("session result")))
            .transpose()?,
        for_recheck: for_recheck != 0,
        plan: plan_from_json(&get("plan")?).ok_or_else(|| bad("session plan"))?,
        preparation_job_id: opt("preparation_job_id")?
            .map(|j| parse_id(&j).map(domain::JobId::new))
            .transpose()?,
        created_at: parse_ts(&get("created_at")?)?,
        finished_at: opt("finished_at")?.as_deref().map(parse_ts).transpose()?,
        last_message_at: parse_ts(&get("last_message_at")?)?,
    };
    session.validate().map_err(|_| bad("session"))?;
    Ok((UserId::new(parse_id(&get("user_id")?)?), session))
}

macro_rules! slot_select {
    () => {
        "SELECT id, session_id, position, kind, skill_key, difficulty, probe, \
    prepared_text, rubric, rubric_points, question_text, status, verdict, answer_message_id, \
    feedback, retry_count, created_at, asked_at, graded_at FROM tutor_slots"
    };
}

fn slot_from_row(row: &SqliteRow) -> Result<Slot, RepositoryError> {
    let get = |c: &str| -> Result<String, RepositoryError> { row.try_get(c).map_err(storage) };
    let opt =
        |c: &str| -> Result<Option<String>, RepositoryError> { row.try_get(c).map_err(storage) };
    let id = get("id")?;
    let bad = |what: &str| corrupt(what, &id);
    let probe = match get("probe")?.as_str() {
        "standard" => Probe::Standard,
        "edge_case" => Probe::EdgeCase,
        "teach_back" => Probe::TeachBack,
        _ => return Err(bad("slot probe")),
    };
    let position: i64 = row.try_get("position").map_err(storage)?;
    let retries: i64 = row.try_get("retry_count").map_err(storage)?;
    let slot = Slot {
        id: domain::SlotId::new(parse_id(&id)?),
        session_id: TutorSessionId::new(parse_id(&get("session_id")?)?),
        position: u32::try_from(position).map_err(|_| bad("slot position"))?,
        plan: SlotPlan {
            kind: get("kind")?.parse().map_err(|_| bad("slot kind"))?,
            skill_key: opt("skill_key")?
                .map(|k| SkillKey::parse(&k).map_err(|_| bad("slot skill key")))
                .transpose()?,
            difficulty: opt("difficulty")?
                .map(|d| d.parse().map_err(|_| bad("slot difficulty")))
                .transpose()?,
            probe,
            prepared_text: opt("prepared_text")?,
            rubric: opt("rubric")?,
            rubric_points: opt("rubric_points")?
                .map(|p| points_from_json(&p).ok_or_else(|| bad("slot rubric points")))
                .transpose()?
                .unwrap_or_default(),
        },
        question_text: opt("question_text")?,
        status: get("status")?.parse().map_err(|_| bad("slot status"))?,
        verdict: opt("verdict")?
            .map(|v| v.parse().map_err(|_| bad("slot verdict")))
            .transpose()?,
        answer_message_id: opt("answer_message_id")?
            .map(|m| parse_id(&m).map(domain::MessageId::new))
            .transpose()?,
        feedback: opt("feedback")?,
        retry_count: u32::try_from(retries).map_err(|_| bad("slot retry count"))?,
        created_at: parse_ts(&get("created_at")?)?,
        asked_at: opt("asked_at")?.as_deref().map(parse_ts).transpose()?,
        graded_at: opt("graded_at")?.as_deref().map(parse_ts).transpose()?,
    };
    slot.validate().map_err(|_| bad("slot"))?;
    Ok(slot)
}

/// The only unique index a session insert can hit is the one-open-per-topic
/// one (ids are generated), so it is reported as a conflict.
fn session_constraint(err: sqlx::Error) -> RepositoryError {
    match constraint(err) {
        RepositoryError::Duplicate => RepositoryError::Conflict,
        other => other,
    }
}

/// A unique violation on a slot is the position or the one-open index; the
/// position collision is told apart by checking it first.
fn slot_constraint(err: sqlx::Error) -> RepositoryError {
    if let sqlx::Error::Database(db) = &err
        && db.is_unique_violation()
    {
        return if db.message().contains("tutor_slots.position") {
            RepositoryError::Duplicate
        } else {
            RepositoryError::Conflict
        };
    }
    constraint(err)
}

impl SqliteTutorSessionRepository {
    /// A conditional write touched no row: tells a session that is gone (or
    /// not the user's) from one that is there but closed.
    async fn gone_or_conflict(
        &self,
        user: UserId,
        id: TutorSessionId,
    ) -> Result<(), RepositoryError> {
        let exists = sqlx::query("SELECT 1 FROM tutor_sessions WHERE user_id = ? AND id = ?")
            .bind(user.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        Err(if exists.is_some() {
            RepositoryError::Conflict
        } else {
            RepositoryError::NotFound
        })
    }
}

#[async_trait]
impl TutorSessionRepository for SqliteTutorSessionRepository {
    async fn create_session(&self, user: UserId, s: &TutorSession) -> Result<(), RepositoryError> {
        // Checked first: otherwise another user's open session on the topic
        // would answer Conflict and reveal that it exists.
        let owned = sqlx::query("SELECT 1 FROM topics WHERE id = ? AND user_id = ?")
            .bind(s.topic_id.to_string())
            .bind(user.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        if owned.is_none() {
            return Err(RepositoryError::MissingParent);
        }
        sqlx::query(
            "INSERT INTO tutor_sessions (id, topic_id, user_id, mode, assessment_kind, \
             branch_key, opened_from, status, result, for_recheck, plan, preparation_job_id, \
             created_at, finished_at, last_message_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(s.id.to_string())
        .bind(s.topic_id.to_string())
        .bind(user.to_string())
        .bind(s.mode.as_str())
        .bind(s.assessment_kind.map(domain::AssessmentKind::as_str))
        .bind(s.branch_key.as_ref().map(SkillKey::as_str))
        .bind(s.opened_from.as_str())
        .bind(s.status.as_str())
        .bind(s.result.as_ref().map(result_to_json))
        .bind(i64::from(s.for_recheck))
        .bind(points_to_json(
            &s.plan
                .iter()
                .map(|k| k.as_str().to_owned())
                .collect::<Vec<_>>(),
        ))
        .bind(s.preparation_job_id.map(|j| j.to_string()))
        .bind(format_ts(s.created_at))
        .bind(s.finished_at.map(format_ts))
        .bind(format_ts(s.last_message_at))
        .execute(&self.pool)
        .await
        .map_err(session_constraint)?;
        Ok(())
    }

    async fn get_session(
        &self,
        user: UserId,
        id: TutorSessionId,
    ) -> Result<Option<TutorSession>, RepositoryError> {
        let row = sqlx::query(concat!(session_select!(), " WHERE user_id = ? AND id = ?"))
            .bind(user.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        row.as_ref()
            .map(|r| session_from_row(r).map(|(_, s)| s))
            .transpose()
    }

    async fn open_session(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Option<TutorSession>, RepositoryError> {
        let row = sqlx::query(concat!(
            session_select!(),
            " WHERE user_id = ? AND topic_id = ? \
             AND status IN ('preparing', 'active')"
        ))
        .bind(user.to_string())
        .bind(topic.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?;
        row.as_ref()
            .map(|r| session_from_row(r).map(|(_, s)| s))
            .transpose()
    }

    async fn update_session(&self, user: UserId, s: &TutorSession) -> Result<(), RepositoryError> {
        // Activating is only valid from `preparing`; closing from any open state.
        let other = if s.status == domain::TutorSessionStatus::Active {
            "preparing"
        } else {
            "active"
        };
        let done = sqlx::query(
            "UPDATE tutor_sessions SET status = ?, result = ?, finished_at = ?, \
             preparation_job_id = ? \
             WHERE user_id = ? AND id = ? AND status IN ('preparing', ?)",
        )
        .bind(s.status.as_str())
        .bind(s.result.as_ref().map(result_to_json))
        .bind(s.finished_at.map(format_ts))
        // Written so a start whose job was refused can clear the id it stored.
        .bind(s.preparation_job_id.map(|j| j.to_string()))
        .bind(user.to_string())
        .bind(s.id.to_string())
        .bind(other)
        .execute(&self.pool)
        .await
        .map_err(session_constraint)?;
        if done.rows_affected() == 0 {
            return self.gone_or_conflict(user, s.id).await;
        }
        Ok(())
    }

    async fn activate_with_problem(
        &self,
        user: UserId,
        id: TutorSessionId,
        problem: &IntegratedProblem,
        now: OffsetDateTime,
    ) -> Result<(), RepositoryError> {
        let done = sqlx::query(
            "UPDATE tutor_sessions SET status = 'active', integrated_text = ?, \
             integrated_points = ?, \
             last_message_at = ? WHERE user_id = ? AND id = ? AND status = 'preparing'",
        )
        .bind(&problem.text)
        .bind(points_to_json(&problem.points))
        .bind(format_ts(now))
        .bind(user.to_string())
        .bind(id.to_string())
        .execute(&self.pool)
        .await
        .map_err(session_constraint)?;
        if done.rows_affected() == 0 {
            return self.gone_or_conflict(user, id).await;
        }
        Ok(())
    }

    async fn integrated_problem(
        &self,
        user: UserId,
        id: TutorSessionId,
    ) -> Result<Option<IntegratedProblem>, RepositoryError> {
        let row = sqlx::query(
            "SELECT integrated_text, integrated_points FROM tutor_sessions \
             WHERE user_id = ? AND id = ?",
        )
        .bind(user.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let text: Option<String> = row.try_get("integrated_text").map_err(storage)?;
        let points: Option<String> = row.try_get("integrated_points").map_err(storage)?;
        let (Some(text), Some(points)) = (text, points) else {
            return Ok(None);
        };
        let points = points_from_json(&points)
            .ok_or_else(|| corrupt("integrated points", &id.to_string()))?;
        Ok(Some(IntegratedProblem { text, points }))
    }

    async fn update_finished_result(
        &self,
        user: UserId,
        id: TutorSessionId,
        result: &SessionResult,
    ) -> Result<(), RepositoryError> {
        let done = sqlx::query(
            "UPDATE tutor_sessions SET result = ? \
             WHERE user_id = ? AND id = ? AND status = 'finished' \
             AND (for_recheck = 1 OR mode IN ('diagnostic', 'assessment'))",
        )
        .bind(result_to_json(result))
        .bind(user.to_string())
        .bind(id.to_string())
        .execute(&self.pool)
        .await
        .map_err(session_constraint)?;
        if done.rows_affected() == 0 {
            return self.gone_or_conflict(user, id).await;
        }
        Ok(())
    }

    async fn finished_assessments(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Vec<TutorSession>, RepositoryError> {
        let rows = sqlx::query(concat!(
            session_select!(),
            " WHERE user_id = ? AND topic_id = ? AND mode = 'assessment' \
             AND status = 'finished' ORDER BY created_at, id"
        ))
        .bind(user.to_string())
        .bind(topic.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter()
            .map(|row| session_from_row(row).map(|(_, s)| s))
            .collect()
    }

    async fn touch_session(
        &self,
        user: UserId,
        id: TutorSessionId,
        at: OffsetDateTime,
    ) -> Result<(), RepositoryError> {
        let done = sqlx::query(
            "UPDATE tutor_sessions SET last_message_at = ? \
             WHERE user_id = ? AND id = ? AND status IN ('preparing', 'active')",
        )
        .bind(format_ts(at))
        .bind(user.to_string())
        .bind(id.to_string())
        .execute(&self.pool)
        .await
        .map_err(storage)?;
        if done.rows_affected() == 0 {
            return self.gone_or_conflict(user, id).await;
        }
        Ok(())
    }

    async fn idle_sessions(
        &self,
        idle_before: OffsetDateTime,
    ) -> Result<Vec<(UserId, TutorSession)>, RepositoryError> {
        let rows = sqlx::query(concat!(
            session_select!(),
            " WHERE status IN ('preparing', 'active') AND last_message_at < ? \
             ORDER BY last_message_at, id"
        ))
        .bind(format_ts(idle_before))
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter().map(session_from_row).collect()
    }

    async fn sessions_to_settle(
        &self,
        user: UserId,
        topic: TopicId,
        graded_since: OffsetDateTime,
    ) -> Result<Vec<TutorSession>, RepositoryError> {
        let rows = sqlx::query(concat!(
            session_select!(),
            " WHERE user_id = ? AND topic_id = ? AND status IN ('finished', 'abandoned') AND ( \
               EXISTS (SELECT 1 FROM tutor_slots s WHERE s.session_id = tutor_sessions.id \
                       AND s.status = 'pending') \
               OR EXISTS (SELECT 1 FROM tutor_slots s \
                       WHERE s.session_id = tutor_sessions.id AND s.status = 'graded' \
                       AND s.graded_at >= ? AND s.kind IN ('diagnostic', 'surprise', \
                       'branch', 'final_skill', 'integrated')) \
               OR (tutor_sessions.status = 'finished' AND EXISTS (SELECT 1 FROM tutor_slots s \
                       WHERE s.session_id = tutor_sessions.id AND s.status = 'void' \
                       AND s.kind IN ('diagnostic', 'surprise', \
                       'branch', 'final_skill', 'integrated')))) \
             ORDER BY created_at, id"
        ))
        .bind(user.to_string())
        .bind(topic.to_string())
        .bind(format_ts(graded_since))
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter()
            .map(|row| session_from_row(row).map(|(_, s)| s))
            .collect()
    }

    async fn skills_with_pending_recheck(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Vec<SkillKey>, RepositoryError> {
        let rows = sqlx::query(
            "SELECT DISTINCT s.skill_key FROM tutor_slots s \
             JOIN tutor_sessions t ON t.id = s.session_id \
             WHERE t.user_id = ? AND t.topic_id = ? AND t.for_recheck = 1 \
             AND t.status IN ('finished', 'abandoned') \
             AND s.status = 'pending' AND s.skill_key IS NOT NULL \
             ORDER BY s.skill_key",
        )
        .bind(user.to_string())
        .bind(topic.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter()
            .map(|row| {
                let key: String = row.try_get("skill_key").map_err(storage)?;
                SkillKey::parse(&key).map_err(|_| corrupt("slot skill key", &key))
            })
            .collect()
    }

    async fn topics_with_pending_slots(&self) -> Result<Vec<TopicId>, RepositoryError> {
        let rows = sqlx::query(
            "SELECT DISTINCT t.topic_id FROM tutor_sessions t \
             JOIN tutor_slots s ON s.session_id = t.id \
             WHERE t.status IN ('finished', 'abandoned') AND s.status = 'pending' \
             AND (s.skill_key IS NOT NULL OR s.kind = 'integrated') ORDER BY t.topic_id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter()
            .map(|row| {
                let id: String = row.try_get("topic_id").map_err(storage)?;
                parse_id(&id).map(TopicId::new)
            })
            .collect()
    }

    async fn create_slot(&self, user: UserId, s: &Slot) -> Result<(), RepositoryError> {
        // As in `create_session`: another user's rows must not answer Conflict.
        let owned = sqlx::query("SELECT 1 FROM tutor_sessions WHERE id = ? AND user_id = ?")
            .bind(s.session_id.to_string())
            .bind(user.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        if owned.is_none() {
            return Err(RepositoryError::MissingParent);
        }
        sqlx::query(
            "INSERT INTO tutor_slots (id, session_id, user_id, position, kind, skill_key, \
             difficulty, probe, prepared_text, rubric, rubric_points, question_text, status, \
             verdict, answer_message_id, feedback, retry_count, created_at, asked_at, graded_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(s.id.to_string())
        .bind(s.session_id.to_string())
        .bind(user.to_string())
        .bind(i64::from(s.position))
        .bind(s.plan.kind.as_str())
        .bind(s.plan.skill_key.as_ref().map(SkillKey::as_str))
        .bind(s.plan.difficulty.map(domain::Difficulty::as_str))
        .bind(probe_str(s.plan.probe))
        .bind(s.plan.prepared_text.as_deref())
        .bind(s.plan.rubric.as_deref())
        .bind((!s.plan.rubric_points.is_empty()).then(|| points_to_json(&s.plan.rubric_points)))
        .bind(s.question_text.as_deref())
        .bind(s.status.as_str())
        .bind(s.verdict.map(domain::SlotVerdict::as_str))
        .bind(s.answer_message_id.map(|m| m.to_string()))
        .bind(s.feedback.as_deref())
        .bind(i64::from(s.retry_count))
        .bind(format_ts(s.created_at))
        .bind(s.asked_at.map(format_ts))
        .bind(s.graded_at.map(format_ts))
        .execute(&self.pool)
        .await
        .map_err(slot_constraint)?;
        Ok(())
    }

    async fn open_slot(
        &self,
        user: UserId,
        session: TutorSessionId,
    ) -> Result<Option<Slot>, RepositoryError> {
        let row = sqlx::query(concat!(
            slot_select!(),
            " WHERE user_id = ? AND session_id = ? AND status = 'open'"
        ))
        .bind(user.to_string())
        .bind(session.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?;
        row.as_ref().map(slot_from_row).transpose()
    }

    async fn slots(
        &self,
        user: UserId,
        session: TutorSessionId,
    ) -> Result<Vec<Slot>, RepositoryError> {
        let rows = sqlx::query(concat!(
            slot_select!(),
            " WHERE user_id = ? AND session_id = ? ORDER BY position"
        ))
        .bind(user.to_string())
        .bind(session.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter().map(slot_from_row).collect()
    }

    async fn update_slot(&self, user: UserId, s: &Slot) -> Result<(), RepositoryError> {
        let done = sqlx::query(
            "UPDATE tutor_slots SET question_text = ?, status = ?, verdict = ?, \
             answer_message_id = ?, feedback = ?, retry_count = ?, asked_at = ?, graded_at = ? \
             WHERE user_id = ? AND id = ? AND status IN ('open', 'pending')",
        )
        .bind(s.question_text.as_deref())
        .bind(s.status.as_str())
        .bind(s.verdict.map(domain::SlotVerdict::as_str))
        .bind(s.answer_message_id.map(|m| m.to_string()))
        .bind(s.feedback.as_deref())
        .bind(i64::from(s.retry_count))
        .bind(s.asked_at.map(format_ts))
        .bind(s.graded_at.map(format_ts))
        .bind(user.to_string())
        .bind(s.id.to_string())
        .execute(&self.pool)
        .await
        .map_err(slot_constraint)?;
        if done.rows_affected() == 0 {
            let exists = sqlx::query("SELECT 1 FROM tutor_slots WHERE user_id = ? AND id = ?")
                .bind(user.to_string())
                .bind(s.id.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(storage)?;
            return Err(if exists.is_some() {
                RepositoryError::Conflict
            } else {
                RepositoryError::NotFound
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteChatRepository;
    use crate::repositories::{SqliteFolderRepository, SqliteTopicRepository};
    use crate::sqlite::{connect, migrate};
    use domain::{
        AssessmentKind, ChatMessage, ChatRepository, Difficulty, FolderId, FolderName,
        FolderRepository, LevelChange, MessageId, MessageText, NewFolder, OpenedFrom, SlotId,
        SlotKind, SlotStatus, SlotVerdict, Topic, TopicRepository, TopicTitle, TutorMode,
        TutorSessionStatus,
    };
    use time::Duration;
    use time::macros::datetime;
    use uuid::Uuid;

    const T0: OffsetDateTime = datetime!(2026-12-05 10:00:00.5 UTC);
    const ALICE: UserId = UserId::OWNER;

    fn bob() -> UserId {
        UserId::new(Uuid::from_u128(0xb0b))
    }

    fn tid(n: u128) -> TopicId {
        TopicId::new(Uuid::from_u128(n))
    }

    fn sid(n: u128) -> TutorSessionId {
        TutorSessionId::new(Uuid::from_u128(n))
    }

    struct Fixture {
        pool: SqlitePool,
        repo: SqliteTutorSessionRepository,
    }

    async fn add_topic(pool: &SqlitePool, user: UserId, topic: u128, folder: u128) {
        let folder_id = FolderId::new(Uuid::from_u128(folder));
        SqliteFolderRepository::new(pool.clone())
            .insert(NewFolder {
                user_id: user,
                id: folder_id,
                name: FolderName::parse("F").unwrap(),
                created_at: T0,
            })
            .await
            .unwrap();
        SqliteTopicRepository::new(pool.clone())
            .insert(&Topic::new(
                tid(topic),
                user,
                folder_id,
                TopicTitle::parse("T").unwrap(),
                T0,
            ))
            .await
            .unwrap();
    }

    async fn seed(pool: &SqlitePool) {
        sqlx::query(
            "INSERT INTO users (id, username, display_name, created_at) VALUES (?, 'bob', 'Bob', ?)",
        )
        .bind(bob().to_string())
        .bind(format_ts(T0))
        .execute(pool)
        .await
        .unwrap();
        // Topics 1 and 2 are alice's, topic 3 is bob's.
        add_topic(pool, ALICE, 1, 1).await;
        add_topic(pool, bob(), 3, 2).await;
        SqliteTopicRepository::new(pool.clone())
            .insert(&Topic::new(
                tid(2),
                ALICE,
                FolderId::new(Uuid::from_u128(1)),
                TopicTitle::parse("T2").unwrap(),
                T0,
            ))
            .await
            .unwrap();
    }

    async fn fixture() -> Fixture {
        let pool = connect("sqlite::memory:").await.unwrap();
        migrate(&pool).await.unwrap();
        seed(&pool).await;
        Fixture {
            repo: SqliteTutorSessionRepository::new(pool.clone()),
            pool,
        }
    }

    fn free(id: u128, topic: u128) -> TutorSession {
        TutorSession::new(
            sid(id),
            tid(topic),
            TutorMode::Free,
            OpenedFrom::AskAgent,
            T0,
        )
        .unwrap()
    }

    fn plan(kind: SlotKind) -> SlotPlan {
        let integrated = kind == SlotKind::Integrated;
        SlotPlan {
            kind,
            skill_key: (!integrated).then(|| SkillKey::parse("ownership").unwrap()),
            difficulty: (kind == SlotKind::Diagnostic).then_some(Difficulty::Hard),
            probe: Probe::EdgeCase,
            prepared_text: integrated.then(|| "Build a \"thing\" 日本".to_owned()),
            rubric: (!integrated).then(|| "Explains moves".to_owned()),
            rubric_points: if integrated {
                vec!["first".into(), "second".into()]
            } else {
                Vec::new()
            },
        }
    }

    fn slot(id: u128, session: u128, position: u32, kind: SlotKind) -> Slot {
        Slot::new(
            SlotId::new(Uuid::from_u128(id)),
            sid(session),
            position,
            plan(kind),
            T0,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn a_session_round_trips_through_its_lifecycle() {
        let f = fixture().await;
        let mut s = TutorSession::assessment(
            sid(10),
            tid(1),
            AssessmentKind::Branch,
            Some(SkillKey::parse("basics").unwrap()),
            OpenedFrom::NextStep,
            true,
            T0,
        )
        .unwrap();
        f.repo.create_session(ALICE, &s).await.unwrap();
        assert_eq!(
            f.repo.get_session(ALICE, s.id).await.unwrap(),
            Some(s.clone())
        );
        assert_eq!(
            f.repo.open_session(ALICE, tid(1)).await.unwrap(),
            Some(s.clone())
        );

        s.activate(T0).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
        assert_eq!(
            f.repo
                .open_session(ALICE, tid(1))
                .await
                .unwrap()
                .unwrap()
                .status,
            TutorSessionStatus::Active
        );

        let result = SessionResult {
            passed: Some(false),
            level_changes: vec![LevelChange {
                skill_key: SkillKey::parse("ownership").unwrap(),
                from: SkillLevel::new(3).unwrap(),
                to: SkillLevel::new(2).unwrap(),
            }],
            pending_count: 0,
        };
        s.finish(result, T0 + Duration::minutes(5)).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
        assert_eq!(f.repo.get_session(ALICE, s.id).await.unwrap(), Some(s));
        assert_eq!(f.repo.open_session(ALICE, tid(1)).await.unwrap(), None);

        let surprise = TutorSession::new(
            sid(11),
            tid(1),
            TutorMode::Surprise,
            OpenedFrom::NextStep,
            T0,
        )
        .unwrap()
        .for_recheck()
        .unwrap();
        f.repo.create_session(ALICE, &surprise).await.unwrap();
        let back = f.repo.open_session(ALICE, tid(1)).await.unwrap().unwrap();
        assert!(back.for_recheck);
        assert_eq!(back, surprise);
    }

    #[tokio::test]
    async fn the_preparation_job_id_is_written_by_create_and_update() {
        let f = fixture().await;
        let job = domain::JobId::new(Uuid::from_u128(0x10b));
        let mut s = TutorSession::assessment(
            sid(20),
            tid(1),
            AssessmentKind::Final,
            None,
            OpenedFrom::NextStep,
            true,
            T0,
        )
        .unwrap()
        .with_preparation_job(job)
        .unwrap();
        f.repo.create_session(ALICE, &s).await.unwrap();
        let back = f.repo.get_session(ALICE, s.id).await.unwrap().unwrap();
        assert_eq!(back.preparation_job_id, Some(job));

        // Kept when the session becomes active.
        s.activate(T0).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
        let back = f.repo.get_session(ALICE, s.id).await.unwrap().unwrap();
        assert_eq!(back.preparation_job_id, Some(job));

        // Cleared by an update (a session abandoned because its job was refused).
        s.preparation_job_id = None;
        s.abandon(None, T0 + Duration::minutes(1)).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
        let back = f.repo.get_session(ALICE, s.id).await.unwrap().unwrap();
        assert_eq!(back.preparation_job_id, None);
        assert_eq!(back, s);
    }

    #[tokio::test]
    async fn a_diagnostic_session_keeps_its_branch() {
        let f = fixture().await;
        let s = TutorSession::diagnostic(
            sid(12),
            tid(1),
            SkillKey::parse("basics").unwrap(),
            OpenedFrom::NextStep,
            T0,
        );
        f.repo.create_session(ALICE, &s).await.unwrap();
        let back = f.repo.get_session(ALICE, s.id).await.unwrap().unwrap();
        assert_eq!(back, s);
        assert_eq!(back.branch_key, Some(SkillKey::parse("basics").unwrap()));
    }

    #[tokio::test]
    async fn a_topic_has_at_most_one_open_session() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        assert!(matches!(
            f.repo.create_session(ALICE, &free(11, 1)).await,
            Err(RepositoryError::Conflict)
        ));
        // Another topic is free, and a closed session does not block.
        f.repo.create_session(ALICE, &free(12, 2)).await.unwrap();
        let mut first = f.repo.get_session(ALICE, sid(10)).await.unwrap().unwrap();
        first.abandon(None, T0).unwrap();
        f.repo.update_session(ALICE, &first).await.unwrap();
        f.repo.create_session(ALICE, &free(13, 1)).await.unwrap();
        // The store also refuses to reopen a second one by an update path.
        assert!(matches!(
            f.repo.create_session(ALICE, &free(14, 99)).await,
            Err(RepositoryError::MissingParent)
        ));
    }

    #[tokio::test]
    async fn sessions_and_slots_are_isolated_by_user() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        f.repo
            .create_slot(ALICE, &slot(20, 10, 0, SlotKind::Surprise))
            .await
            .unwrap();

        // Bob cannot create on alice's topic, nor read or change her rows.
        assert!(matches!(
            f.repo.create_session(bob(), &free(11, 1)).await,
            Err(RepositoryError::MissingParent)
        ));
        assert_eq!(f.repo.get_session(bob(), sid(10)).await.unwrap(), None);
        assert_eq!(f.repo.open_session(bob(), tid(1)).await.unwrap(), None);
        assert!(f.repo.open_slot(bob(), sid(10)).await.unwrap().is_none());
        assert_eq!(f.repo.slots(bob(), sid(10)).await.unwrap().len(), 0);
        let s = f.repo.get_session(ALICE, sid(10)).await.unwrap().unwrap();
        assert!(matches!(
            f.repo.update_session(bob(), &s).await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.repo.touch_session(bob(), sid(10), T0).await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.repo
                .create_slot(bob(), &slot(21, 10, 1, SlotKind::Surprise))
                .await,
            Err(RepositoryError::MissingParent)
        ));
        let mut sl = f.repo.open_slot(ALICE, sid(10)).await.unwrap().unwrap();
        sl.leave_pending("q".into(), MessageId::new(Uuid::from_u128(5)))
            .unwrap();
        assert!(matches!(
            f.repo.update_slot(bob(), &sl).await,
            Err(RepositoryError::NotFound)
        ));
        // Bob has his own open session on his own topic.
        f.repo.create_session(bob(), &free(12, 3)).await.unwrap();
    }

    #[tokio::test]
    async fn slots_round_trip_in_every_kind_and_follow_the_grading() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        let kinds = [
            SlotKind::Diagnostic,
            SlotKind::Branch,
            SlotKind::FinalSkill,
            SlotKind::Integrated,
            SlotKind::Surprise,
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let n = u32::try_from(i).unwrap();
            let mut s = slot(20 + u128::from(n), 10, n, kind);
            // One open slot at a time: close each before the next.
            f.repo.create_slot(ALICE, &s).await.unwrap();
            assert_eq!(
                f.repo.open_slot(ALICE, sid(10)).await.unwrap(),
                Some(s.clone())
            );
            s.mark_asked(T0).unwrap();
            s.leave_pending("What?".into(), MessageId::new(Uuid::from_u128(7)))
                .unwrap();
            f.repo.update_slot(ALICE, &s).await.unwrap();
            assert!(f.repo.open_slot(ALICE, sid(10)).await.unwrap().is_none());
            s.count_retry().unwrap();
            s.grade(
                "What?".into(),
                MessageId::new(Uuid::from_u128(7)),
                SlotVerdict::Partial,
                Some("Almost.".into()),
                T0,
            )
            .unwrap();
            f.repo.update_slot(ALICE, &s).await.unwrap();
        }
        let all = f.repo.slots(ALICE, sid(10)).await.unwrap();
        assert_eq!(all.len(), 5);
        assert!(
            all.iter()
                .enumerate()
                .all(|(i, s)| s.position as usize == i)
        );
        assert_eq!(all[3].plan.rubric_points, vec!["first", "second"]);
        assert_eq!(
            all[3].plan.prepared_text.as_deref(),
            Some("Build a \"thing\" 日本")
        );
        assert_eq!(all[0].plan.difficulty, Some(Difficulty::Hard));
        assert_eq!(all[0].plan.probe, Probe::EdgeCase);
        assert_eq!(all[4].status, SlotStatus::Graded);
        assert_eq!(all[4].retry_count, 1);
        assert_eq!(all[4].verdict, Some(SlotVerdict::Partial));
        assert_eq!(all[4].graded_at, Some(T0));
        assert_eq!(all[4].asked_at, Some(T0));
        assert!(all.iter().all(|s| s.asked_at == Some(T0)));
    }

    #[tokio::test]
    async fn slot_positions_are_unique_and_one_slot_is_open_at_a_time() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        let mut first = slot(20, 10, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &first).await.unwrap();
        // A second open slot is refused whatever its position.
        assert!(matches!(
            f.repo
                .create_slot(ALICE, &slot(21, 10, 1, SlotKind::Surprise))
                .await,
            Err(RepositoryError::Conflict)
        ));
        first
            .leave_pending("q".into(), MessageId::new(Uuid::from_u128(5)))
            .unwrap();
        f.repo.update_slot(ALICE, &first).await.unwrap();
        assert!(matches!(
            f.repo
                .create_slot(ALICE, &slot(22, 10, 0, SlotKind::Surprise))
                .await,
            Err(RepositoryError::Duplicate)
        ));
        f.repo
            .create_slot(ALICE, &slot(23, 10, 1, SlotKind::Surprise))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn idle_sessions_lists_only_open_ones_older_than_the_cutoff() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        f.repo.create_session(ALICE, &free(11, 2)).await.unwrap();
        f.repo.create_session(bob(), &free(12, 3)).await.unwrap();
        f.repo
            .touch_session(ALICE, sid(11), T0 + Duration::hours(30))
            .await
            .unwrap();
        let cutoff = T0 + Duration::hours(24);
        let idle = f.repo.idle_sessions(cutoff).await.unwrap();
        let ids: Vec<_> = idle.iter().map(|(u, s)| (*u, s.id)).collect();
        assert_eq!(ids, vec![(ALICE, sid(10)), (bob(), sid(12))]);
        assert_eq!(
            f.repo
                .get_session(ALICE, sid(11))
                .await
                .unwrap()
                .unwrap()
                .last_message_at,
            T0 + Duration::hours(30)
        );

        let mut s = f.repo.get_session(ALICE, sid(10)).await.unwrap().unwrap();
        s.abandon(None, cutoff).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
        let idle = f.repo.idle_sessions(cutoff).await.unwrap();
        assert_eq!(idle.len(), 1);
    }

    /// A closed (abandoned) session of topic 1 at `at` with one slot of `kind`
    /// in the state `make` leaves it.
    async fn closed_with_slot(
        f: &Fixture,
        id: u128,
        kind: SlotKind,
        at: OffsetDateTime,
        make: impl FnOnce(&mut Slot),
    ) {
        f.repo.create_session(ALICE, &free(id, 1)).await.unwrap();
        let mut s = slot(id, id, 0, kind);
        f.repo.create_slot(ALICE, &s).await.unwrap();
        make(&mut s);
        f.repo.update_slot(ALICE, &s).await.unwrap();
        let mut session = f.repo.get_session(ALICE, sid(id)).await.unwrap().unwrap();
        session.abandon(None, at).unwrap();
        f.repo.update_session(ALICE, &session).await.unwrap();
    }

    #[tokio::test]
    async fn sessions_to_settle_are_the_closed_ones_with_work_for_the_job() {
        let f = fixture().await;
        let message = MessageId::new(Uuid::from_u128(77));
        let pend = |s: &mut Slot| s.leave_pending("q".into(), message).unwrap();
        let graded_at = |at: OffsetDateTime| {
            move |s: &mut Slot| {
                s.grade(
                    "q".into(),
                    message,
                    SlotVerdict::Correct,
                    Some("f".into()),
                    at,
                )
                .unwrap();
            }
        };
        // Pending, however old the session is.
        closed_with_slot(&f, 10, SlotKind::Surprise, T0 - Duration::days(9), pend).await;
        // Graded evidence-bearing slot, graded recently: visited, even if
        // the session closed long before (a crash lost its evidence).
        closed_with_slot(
            &f,
            11,
            SlotKind::Surprise,
            T0 - Duration::days(9),
            graded_at(T0),
        )
        .await;
        // The same, graded long ago: not visited.
        closed_with_slot(
            &f,
            12,
            SlotKind::Surprise,
            T0,
            graded_at(T0 - Duration::days(3)),
        )
        .await;
        // An assessment slot graded recently is visited like a surprise one
        // (it bears evidence too); a void abandoned one is not.
        closed_with_slot(&f, 13, SlotKind::FinalSkill, T0, graded_at(T0)).await;
        closed_with_slot(&f, 14, SlotKind::Surprise, T0, |s| {
            s.leave_pending("q".into(), message).unwrap();
            s.void().unwrap();
        })
        .await;
        // Open with a pending slot: its own turns retry it.
        f.repo.create_session(ALICE, &free(15, 1)).await.unwrap();
        let mut open = slot(15, 15, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &open).await.unwrap();
        open.leave_pending("q".into(), message).unwrap();
        f.repo.update_slot(ALICE, &open).await.unwrap();

        let since = T0 - Duration::days(1);
        let ids = |v: Vec<TutorSession>| v.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(
            ids(f
                .repo
                .sessions_to_settle(ALICE, tid(1), since)
                .await
                .unwrap()),
            vec![sid(10), sid(11), sid(13)]
        );
        // Another user, or another topic, sees nothing of it.
        assert_eq!(
            f.repo
                .sessions_to_settle(bob(), tid(1), since)
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            f.repo
                .sessions_to_settle(ALICE, tid(2), since)
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn finished_sessions_with_a_void_slot_are_visited_for_the_hooks_a_crash_skipped() {
        let f = fixture().await;
        let message = MessageId::new(Uuid::from_u128(77));
        let void = |s: &mut Slot| {
            s.leave_pending("q".into(), message).unwrap();
            s.void().unwrap();
        };
        // Finished, void slot: visited, of any kind (an assessment slot too).
        // The same abandoned: not.
        for (id, kind, finish) in [
            (10, SlotKind::Diagnostic, true),
            (11, SlotKind::Diagnostic, false),
            (12, SlotKind::FinalSkill, true),
        ] {
            closed_with_slot(&f, id, kind, T0, void).await;
            if finish {
                // closed_with_slot abandons: a finished one is made apart.
                f.repo
                    .create_session(ALICE, &free(id + 100, 1))
                    .await
                    .unwrap();
                let mut s = slot(id + 100, id + 100, 0, kind);
                f.repo.create_slot(ALICE, &s).await.unwrap();
                void(&mut s);
                f.repo.update_slot(ALICE, &s).await.unwrap();
                let mut session = f
                    .repo
                    .get_session(ALICE, sid(id + 100))
                    .await
                    .unwrap()
                    .unwrap();
                session
                    .finish(
                        domain::SessionResult {
                            passed: None,
                            level_changes: Vec::new(),
                            pending_count: 0,
                        },
                        T0,
                    )
                    .unwrap();
                f.repo.update_session(ALICE, &session).await.unwrap();
            }
        }
        let found = f
            .repo
            .sessions_to_settle(ALICE, tid(1), T0 - Duration::days(1))
            .await
            .unwrap();
        assert_eq!(
            found.into_iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![sid(110), sid(112)]
        );
    }

    #[tokio::test]
    async fn topics_with_pending_slots_lists_closed_sessions_with_gradable_slots_of_any_user() {
        let f = fixture().await;
        let message = MessageId::new(Uuid::from_u128(77));
        let pend = |s: &mut Slot| s.leave_pending("q".into(), message).unwrap();
        closed_with_slot(&f, 10, SlotKind::Surprise, T0, pend).await;
        closed_with_slot(&f, 11, SlotKind::Surprise, T0, pend).await;
        // Graded, void and open ones do not count.
        closed_with_slot(&f, 12, SlotKind::Surprise, T0, |s| {
            s.leave_pending("q".into(), message).unwrap();
            s.void().unwrap();
        })
        .await;
        f.repo.create_session(ALICE, &free(13, 1)).await.unwrap();
        let mut open = slot(13, 13, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &open).await.unwrap();
        open.leave_pending("q".into(), message).unwrap();
        f.repo.update_slot(ALICE, &open).await.unwrap();
        assert_eq!(
            f.repo.topics_with_pending_slots().await.unwrap(),
            vec![tid(1)]
        );
    }

    /// A closed recheck session with one slot, shaped by `make`.
    async fn closed_recheck(f: &Fixture, id: u128, make: impl FnOnce(&mut Slot)) {
        let session = TutorSession::new(
            sid(id),
            tid(1),
            TutorMode::Surprise,
            OpenedFrom::NextStep,
            T0,
        )
        .and_then(TutorSession::for_recheck)
        .unwrap();
        f.repo.create_session(ALICE, &session).await.unwrap();
        let mut s = slot(id, id, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &s).await.unwrap();
        make(&mut s);
        f.repo.update_slot(ALICE, &s).await.unwrap();
        let mut stored = f.repo.get_session(ALICE, sid(id)).await.unwrap().unwrap();
        stored.abandon(None, T0).unwrap();
        f.repo.update_session(ALICE, &stored).await.unwrap();
    }

    #[tokio::test]
    async fn skills_with_pending_recheck_counts_only_closed_recheck_sessions_pending_slots() {
        let f = fixture().await;
        let message = MessageId::new(Uuid::from_u128(77));
        // Counted: closed recheck session, pending slot.
        closed_recheck(&f, 10, |s| s.leave_pending("q".into(), message).unwrap()).await;
        // Not counted: a void slot, a graded slot.
        closed_recheck(&f, 11, |s| {
            s.leave_pending("q".into(), message).unwrap();
            s.void().unwrap();
        })
        .await;
        closed_recheck(&f, 12, |s| {
            s.grade(
                "q".into(),
                message,
                SlotVerdict::Correct,
                Some("f".into()),
                T0,
            )
            .unwrap();
        })
        .await;
        // Not counted: a closed session that is not a recheck.
        closed_with_slot(&f, 14, SlotKind::Surprise, T0, |s| {
            s.leave_pending("q".into(), message).unwrap();
        })
        .await;
        // Not counted: the recheck session is still open.
        let open_session = TutorSession::new(
            sid(13),
            tid(1),
            TutorMode::Surprise,
            OpenedFrom::NextStep,
            T0,
        )
        .and_then(TutorSession::for_recheck)
        .unwrap();
        f.repo.create_session(ALICE, &open_session).await.unwrap();
        let mut open_slot = slot(13, 13, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &open_slot).await.unwrap();
        open_slot.leave_pending("q".into(), message).unwrap();
        f.repo.update_slot(ALICE, &open_slot).await.unwrap();

        assert_eq!(
            f.repo
                .skills_with_pending_recheck(ALICE, tid(1))
                .await
                .unwrap(),
            vec![SkillKey::parse("ownership").unwrap()]
        );
        assert_eq!(
            f.repo
                .skills_with_pending_recheck(ALICE, tid(2))
                .await
                .unwrap(),
            Vec::<SkillKey>::new()
        );
    }

    #[tokio::test]
    async fn messages_carry_their_session() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        let chat = SqliteChatRepository::new(f.pool.clone());
        let mid = |n: u128| MessageId::new(Uuid::from_u128(n));
        let user = ChatMessage::user(mid(1), tid(1), MessageText::parse("hi").unwrap(), T0)
            .in_session(sid(10));
        let reply = ChatMessage::assistant_streaming(mid(2), tid(1), T0).in_session(sid(10));
        chat.insert_turn(&user, &reply).await.unwrap();
        assert_eq!(
            chat.get(tid(1), mid(1)).await.unwrap().unwrap().session_id,
            Some(sid(10))
        );
        assert_eq!(chat.latest(tid(1)).await.unwrap().unwrap(), reply);
        assert_eq!(chat.list(tid(1), None, 10).await.unwrap()[1], user);

        // A message of a session that does not exist is refused.
        let orphan = ChatMessage::user(mid(3), tid(2), MessageText::parse("x").unwrap(), T0)
            .in_session(sid(99));
        let reply = ChatMessage::assistant_streaming(mid(4), tid(2), T0);
        assert!(matches!(
            chat.insert_turn(&orphan, &reply).await,
            Err(RepositoryError::MissingParent)
        ));
    }

    #[tokio::test]
    async fn a_closed_session_refuses_every_write_as_a_conflict() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        let mut s = f.repo.get_session(ALICE, sid(10)).await.unwrap().unwrap();
        s.abandon(None, T0).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();

        // A stale copy cannot reopen it nor close it again.
        let mut stale = free(10, 1);
        assert!(matches!(
            f.repo.update_session(ALICE, &stale).await,
            Err(RepositoryError::Conflict)
        ));
        stale.abandon(None, T0 + Duration::hours(1)).unwrap();
        assert!(matches!(
            f.repo.update_session(ALICE, &stale).await,
            Err(RepositoryError::Conflict)
        ));
        assert!(matches!(
            f.repo.touch_session(ALICE, sid(10), T0).await,
            Err(RepositoryError::Conflict)
        ));
        let kept = f.repo.get_session(ALICE, sid(10)).await.unwrap().unwrap();
        assert_eq!(kept, s);

        // A session that is gone is another answer.
        assert!(matches!(
            f.repo.update_session(ALICE, &free(99, 1)).await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.repo.touch_session(ALICE, sid(99), T0).await,
            Err(RepositoryError::NotFound)
        ));
    }

    #[tokio::test]
    async fn a_session_is_activated_only_from_preparing() {
        let f = fixture().await;
        let mut s = TutorSession::assessment(
            sid(10),
            tid(1),
            AssessmentKind::Final,
            None,
            OpenedFrom::NextStep,
            true,
            T0,
        )
        .unwrap();
        f.repo.create_session(ALICE, &s).await.unwrap();
        s.activate(T0).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
        // Writing `active` again, from a copy that still thinks it is
        // preparing, must not be accepted.
        assert!(matches!(
            f.repo.update_session(ALICE, &s).await,
            Err(RepositoryError::Conflict)
        ));
        // Closing from active is fine.
        s.abandon(None, T0).unwrap();
        f.repo.update_session(ALICE, &s).await.unwrap();
    }

    #[tokio::test]
    async fn the_plan_and_the_integrated_problem_round_trip() {
        let f = fixture().await;
        let plan = vec![SkillKey::parse("a").unwrap(), SkillKey::parse("b").unwrap()];
        let s = TutorSession::assessment(
            sid(10),
            tid(1),
            AssessmentKind::Final,
            None,
            OpenedFrom::NextStep,
            true,
            T0,
        )
        .unwrap()
        .with_plan(plan.clone())
        .unwrap();
        f.repo.create_session(ALICE, &s).await.unwrap();
        assert_eq!(
            f.repo.get_session(ALICE, s.id).await.unwrap().unwrap().plan,
            plan
        );
        assert!(
            f.repo
                .integrated_problem(ALICE, s.id)
                .await
                .unwrap()
                .is_none()
        );

        let problem = IntegratedProblem {
            text: "Fix it".to_owned(),
            points: vec!["one".to_owned(), "two".to_owned()],
        };
        // Another user's session does not exist.
        assert!(matches!(
            f.repo
                .activate_with_problem(bob(), s.id, &problem, T0)
                .await,
            Err(RepositoryError::NotFound)
        ));
        f.repo
            .activate_with_problem(ALICE, s.id, &problem, T0 + time::Duration::hours(5))
            .await
            .unwrap();
        let stored = f.repo.get_session(ALICE, s.id).await.unwrap().unwrap();
        assert_eq!(stored.status, domain::TutorSessionStatus::Active);
        assert_eq!(stored.last_message_at, T0 + time::Duration::hours(5));
        assert_eq!(
            f.repo.integrated_problem(ALICE, s.id).await.unwrap(),
            Some(problem.clone())
        );
        // Only a `preparing` session takes the problem: not again, not once closed.
        assert!(matches!(
            f.repo
                .activate_with_problem(ALICE, s.id, &problem, T0)
                .await,
            Err(RepositoryError::Conflict)
        ));
    }

    #[tokio::test]
    async fn the_feedback_is_stored_with_the_verdict() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        let mut s = slot(20, 10, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &s).await.unwrap();
        s.grade(
            "q".into(),
            MessageId::new(Uuid::from_u128(5)),
            SlotVerdict::Partial,
            Some("Quasi.".into()),
            T0,
        )
        .unwrap();
        f.repo.update_slot(ALICE, &s).await.unwrap();
        let stored = f.repo.slots(ALICE, sid(10)).await.unwrap();
        assert_eq!(stored[0].feedback.as_deref(), Some("Quasi."));
    }

    #[tokio::test]
    async fn only_a_finished_recheck_session_takes_a_new_result() {
        let f = fixture().await;
        let result = |pending| SessionResult {
            passed: None,
            level_changes: Vec::new(),
            pending_count: pending,
        };
        let mut recheck = TutorSession::new(
            sid(10),
            tid(1),
            TutorMode::Surprise,
            OpenedFrom::NextStep,
            T0,
        )
        .and_then(TutorSession::for_recheck)
        .unwrap();
        f.repo.create_session(ALICE, &recheck).await.unwrap();
        // Still open: not accepted.
        assert!(matches!(
            f.repo
                .update_finished_result(ALICE, sid(10), &result(0))
                .await,
            Err(RepositoryError::Conflict)
        ));
        recheck.finish(result(1), T0).unwrap();
        f.repo.update_session(ALICE, &recheck).await.unwrap();
        f.repo
            .update_finished_result(ALICE, sid(10), &result(0))
            .await
            .unwrap();
        let stored = f.repo.get_session(ALICE, sid(10)).await.unwrap().unwrap();
        assert_eq!(stored.result, Some(result(0)));
        assert_eq!(stored.status, domain::TutorSessionStatus::Finished);
        // Another user's, a missing one, and a session that is not a recheck.
        assert!(matches!(
            f.repo
                .update_finished_result(bob(), sid(10), &result(0))
                .await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.repo
                .update_finished_result(ALICE, sid(99), &result(0))
                .await,
            Err(RepositoryError::NotFound)
        ));
        let mut plain = free(11, 1);
        f.repo.create_session(ALICE, &plain).await.unwrap();
        plain.finish(result(0), T0).unwrap();
        f.repo.update_session(ALICE, &plain).await.unwrap();
        assert!(matches!(
            f.repo
                .update_finished_result(ALICE, sid(11), &result(2))
                .await,
            Err(RepositoryError::Conflict)
        ));
    }

    #[tokio::test]
    async fn a_finished_diagnostic_takes_a_new_result_too() {
        let f = fixture().await;
        let result = |pending| SessionResult {
            passed: None,
            level_changes: Vec::new(),
            pending_count: pending,
        };
        let mut diagnostic = TutorSession::diagnostic(
            sid(12),
            tid(1),
            SkillKey::parse("main").unwrap(),
            OpenedFrom::NextStep,
            T0,
        );
        f.repo.create_session(ALICE, &diagnostic).await.unwrap();
        diagnostic.finish(result(1), T0).unwrap();
        f.repo.update_session(ALICE, &diagnostic).await.unwrap();
        f.repo
            .update_finished_result(ALICE, sid(12), &result(0))
            .await
            .unwrap();
        let stored = f.repo.get_session(ALICE, sid(12)).await.unwrap().unwrap();
        assert_eq!(stored.result, Some(result(0)));
    }

    #[tokio::test]
    async fn a_finished_assessment_takes_a_new_result_and_is_listed() {
        let f = fixture().await;
        let result = |passed, pending| SessionResult {
            passed,
            level_changes: Vec::new(),
            pending_count: pending,
        };
        let mut open = TutorSession::assessment(
            sid(13),
            tid(1),
            AssessmentKind::Final,
            None,
            OpenedFrom::NextStep,
            false,
            T0,
        )
        .unwrap();
        f.repo.create_session(ALICE, &open).await.unwrap();
        assert_eq!(
            f.repo
                .finished_assessments(ALICE, tid(1))
                .await
                .unwrap()
                .len(),
            0,
            "an open assessment is not listed"
        );
        open.finish(result(None, 1), T0).unwrap();
        f.repo.update_session(ALICE, &open).await.unwrap();
        f.repo
            .update_finished_result(ALICE, sid(13), &result(Some(false), 0))
            .await
            .unwrap();
        let listed = f.repo.finished_assessments(ALICE, tid(1)).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].result, Some(result(Some(false), 0)));
        assert_eq!(
            f.repo
                .finished_assessments(bob(), tid(1))
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn a_graded_or_void_slot_is_final() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        let mut graded = slot(20, 10, 0, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &graded).await.unwrap();
        let answer = MessageId::new(Uuid::from_u128(5));
        graded
            .grade("q".into(), answer, SlotVerdict::Correct, None, T0)
            .unwrap();
        f.repo.update_slot(ALICE, &graded).await.unwrap();
        // A stale copy cannot overwrite the verdict.
        let mut stale = slot(20, 10, 0, SlotKind::Surprise);
        stale
            .grade("q".into(), answer, SlotVerdict::Incorrect, None, T0)
            .unwrap();
        assert!(matches!(
            f.repo.update_slot(ALICE, &stale).await,
            Err(RepositoryError::Conflict)
        ));
        let mut voided = slot(21, 10, 1, SlotKind::Surprise);
        f.repo.create_slot(ALICE, &voided).await.unwrap();
        voided.void_unanswered().unwrap();
        f.repo.update_slot(ALICE, &voided).await.unwrap();
        voided.status = SlotStatus::Open;
        assert!(matches!(
            f.repo.update_slot(ALICE, &voided).await,
            Err(RepositoryError::Conflict)
        ));
        let all = f.repo.slots(ALICE, sid(10)).await.unwrap();
        assert_eq!(all[0].verdict, Some(SlotVerdict::Correct));
        assert_eq!(all[1].status, SlotStatus::Void);
        // A slot that is gone is another answer.
        assert!(matches!(
            f.repo
                .update_slot(ALICE, &slot(99, 10, 5, SlotKind::Surprise))
                .await,
            Err(RepositoryError::NotFound)
        ));
    }

    #[tokio::test]
    async fn deleting_a_topic_cascades_through_sessions_slots_and_messages() {
        let f = fixture().await;
        f.repo.create_session(ALICE, &free(10, 1)).await.unwrap();
        f.repo
            .create_slot(ALICE, &slot(20, 10, 0, SlotKind::Surprise))
            .await
            .unwrap();
        let chat = SqliteChatRepository::new(f.pool.clone());
        let mid = |n: u128| MessageId::new(Uuid::from_u128(n));
        let user = ChatMessage::user(mid(1), tid(1), MessageText::parse("hi").unwrap(), T0)
            .in_session(sid(10));
        let reply = ChatMessage::assistant_streaming(mid(2), tid(1), T0).in_session(sid(10));
        chat.insert_turn(&user, &reply).await.unwrap();

        assert!(
            SqliteTopicRepository::new(f.pool.clone())
                .delete(ALICE, tid(1))
                .await
                .unwrap()
        );
        for sql in [
            "SELECT COUNT(*) FROM tutor_sessions",
            "SELECT COUNT(*) FROM tutor_slots",
            "SELECT COUNT(*) FROM chat_messages",
        ] {
            let n: i64 = sqlx::query_scalar(sql).fetch_one(&f.pool).await.unwrap();
            assert_eq!(n, 0, "{sql}");
        }
    }

    #[tokio::test]
    async fn the_migration_keeps_existing_messages_with_a_null_session() {
        let pool = connect("sqlite::memory:").await.unwrap();
        let mut m = sqlx::migrate!("../../migrations");
        let all = m.migrations.clone().into_owned();
        m.migrations = all.iter().filter(|x| x.version <= 35).cloned().collect();
        m.run(&pool).await.unwrap();
        seed(&pool).await;
        sqlx::query(
            "INSERT INTO chat_messages (id, topic_id, role, status, parts, created_at, updated_at) \
             VALUES (?, ?, 'user', 'complete', '[{\"type\":\"text\",\"text\":\"old\"}]', ?, ?)",
        )
        .bind(Uuid::from_u128(1).to_string())
        .bind(tid(1).to_string())
        .bind(format_ts(T0))
        .bind(format_ts(T0))
        .execute(&pool)
        .await
        .unwrap();
        migrate(&pool).await.unwrap();

        let chat = SqliteChatRepository::new(pool.clone());
        let old = chat.latest(tid(1)).await.unwrap().unwrap();
        assert_eq!(old.session_id, None);
        assert_eq!(old.text(), "old");
        // New sessions work on the migrated database.
        SqliteTutorSessionRepository::new(pool)
            .create_session(ALICE, &free(10, 1))
            .await
            .unwrap();
    }
}
