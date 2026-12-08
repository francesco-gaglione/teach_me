//! SQLite adapters for skills, branches and evidence (socratic mode,
//! `docs/contracts/skills.md` §4-§6).

use async_trait::async_trait;
use domain::{
    AttemptEvidence, AttemptId, BranchStatus, Evidence, EvidenceId, EvidenceRecord,
    EvidenceRepository, EvidenceSource, EvidenceVerdict, ExerciseClass, LessonId, Probe, Recall,
    RecordSkill, RepositoryError, ReviewCardId, SessionKind, SessionRef, Skill, SkillBasis,
    SkillBranch, SkillKey, SkillLevel, SkillRepository, SkillStatus, TopicId, UserId,
};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::repositories::{constraint, corrupt, format_ts, parse_id, parse_ts, storage};

/// Message of the triggers that keep branch and skill keys in one key space.
const KEY_CLASH: &str = "skill key duplicate";

fn write_error(err: sqlx::Error) -> RepositoryError {
    if let sqlx::Error::Database(db) = &err
        && db.message().contains(KEY_CLASH)
    {
        return RepositoryError::Duplicate;
    }
    constraint(err)
}

fn key_of(row: &SqliteRow, column: &str, id: &str) -> Result<SkillKey, RepositoryError> {
    let raw: String = row.try_get(column).map_err(storage)?;
    SkillKey::parse(&raw).map_err(|_| corrupt("skill key", id))
}

fn level_of(row: &SqliteRow, column: &str, id: &str) -> Result<SkillLevel, RepositoryError> {
    let raw: i64 = row.try_get(column).map_err(storage)?;
    u8::try_from(raw)
        .ok()
        .and_then(|v| SkillLevel::new(v).ok())
        .ok_or_else(|| corrupt("level", id))
}

fn opt_ts(row: &SqliteRow, column: &str) -> Result<Option<OffsetDateTime>, RepositoryError> {
    let raw: Option<String> = row.try_get(column).map_err(storage)?;
    raw.as_deref().map(parse_ts).transpose()
}

fn position_of(row: &SqliteRow, id: &str) -> Result<u32, RepositoryError> {
    let raw: i64 = row.try_get("position").map_err(storage)?;
    u32::try_from(raw).map_err(|_| corrupt("position", id))
}

const fn branch_status_str(s: BranchStatus) -> &'static str {
    match s {
        BranchStatus::NotStarted => "not_started",
        BranchStatus::Diagnosing => "diagnosing",
        BranchStatus::Learning => "learning",
        BranchStatus::AssessmentReady => "assessment_ready",
        BranchStatus::Passed => "passed",
    }
}

fn branch_status_parse(s: &str) -> Option<BranchStatus> {
    Some(match s {
        "not_started" => BranchStatus::NotStarted,
        "diagnosing" => BranchStatus::Diagnosing,
        "learning" => BranchStatus::Learning,
        "assessment_ready" => BranchStatus::AssessmentReady,
        "passed" => BranchStatus::Passed,
        _ => return None,
    })
}

const fn skill_status_str(s: SkillStatus) -> &'static str {
    match s {
        SkillStatus::Active => "active",
        SkillStatus::Retired => "retired",
    }
}

#[derive(Clone)]
pub struct SqliteSkillRepository {
    pool: SqlitePool,
}

impl SqliteSkillRepository {
    #[must_use]
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

// last_checked_at is derived: the latest pass/fail evidence that is not a review.
macro_rules! skill_select {
    () => {
        "SELECT s.key, s.branch_key, s.name, s.description, s.position, s.status, s.level, \
         s.peak_level, s.estimated, s.level_changed_at, s.recheck_due_at, s.last_demoted_at, \
         (SELECT MAX(e.created_at) FROM skill_evidence e \
           WHERE e.topic_id = s.topic_id AND e.skill_key = s.key \
             AND e.result IN ('pass', 'fail') AND e.source <> 'review') AS last_checked_at \
         FROM skills s"
    };
}

fn skill_from_row(row: &SqliteRow) -> Result<Skill, RepositoryError> {
    let key: String = row.try_get("key").map_err(storage)?;
    let name: String = row.try_get("name").map_err(storage)?;
    let description: String = row.try_get("description").map_err(storage)?;
    let status: String = row.try_get("status").map_err(storage)?;
    let estimated: i64 = row.try_get("estimated").map_err(storage)?;
    Ok(Skill {
        key: key_of(row, "key", &key)?,
        branch_key: key_of(row, "branch_key", &key)?,
        name,
        description,
        position: position_of(row, &key)?,
        status: match status.as_str() {
            "active" => SkillStatus::Active,
            "retired" => SkillStatus::Retired,
            _ => return Err(corrupt("skill status", &key)),
        },
        level: level_of(row, "level", &key)?,
        peak_level: level_of(row, "peak_level", &key)?,
        estimated: estimated != 0,
        last_checked_at: opt_ts(row, "last_checked_at")?,
        level_changed_at: opt_ts(row, "level_changed_at")?,
        recheck_due_at: opt_ts(row, "recheck_due_at")?,
        last_demoted_at: opt_ts(row, "last_demoted_at")?,
    })
}

/// The body of `save_version`, on a transaction the caller commits (only when
/// it returns `true`).
async fn save_version_in(
    conn: &mut sqlx::SqliteConnection,
    user: UserId,
    topic: TopicId,
    branches: &[SkillBranch],
    version: u32,
    mission_version: u32,
    proposed_at: OffsetDateTime,
) -> Result<bool, RepositoryError> {
    let owned: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM topics WHERE id = ? AND user_id = ?")
        .bind(topic.to_string())
        .bind(user.to_string())
        .fetch_optional(&mut *conn)
        .await
        .map_err(storage)?;
    if owned.is_none() {
        return Err(RepositoryError::MissingParent);
    }
    // The transition comes first and decides: no row moved, nothing is
    // written (the transaction is dropped, i.e. rolled back). `confirmed_at`
    // is cleared here, which `transition_skills_state` cannot do.
    let moved = sqlx::query(
        "UPDATE topics SET skills_state = 'proposed', updated_at = ?, skills_version = ?, \
         skills_proposed_at = ?, skills_confirmed_at = NULL, skills_mission_version = ? \
         WHERE id = ? AND user_id = ? AND skills_state = 'generating'",
    )
    .bind(format_ts(proposed_at))
    .bind(i64::from(version))
    .bind(format_ts(proposed_at))
    .bind(i64::from(mission_version))
    .bind(topic.to_string())
    .bind(user.to_string())
    .execute(&mut *conn)
    .await
    .map_err(storage)?;
    if moved.rows_affected() == 0 {
        return Ok(false);
    }
    // Branches first: a skill may move to a branch that is new.
    for branch in branches {
        sqlx::query(
            "INSERT INTO skill_branches (topic_id, user_id, key, name, position, status) \
             VALUES (?, ?, ?, ?, ?, ?) \
             ON CONFLICT (topic_id, key) DO UPDATE SET name = excluded.name, \
             position = excluded.position",
        )
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(branch.key.as_str())
        .bind(&branch.name)
        .bind(i64::from(branch.position))
        .bind(branch_status_str(branch.status))
        .execute(&mut *conn)
        .await
        .map_err(write_error)?;
    }
    for branch in branches {
        for skill in &branch.skills {
            // The level columns are not in the `DO UPDATE`: a kept skill
            // keeps what it has stored now, not what the job read earlier.
            sqlx::query(
                "INSERT INTO skills (topic_id, user_id, key, branch_key, name, description, \
                 position, status, level, peak_level, estimated, level_changed_at, \
                 recheck_due_at, last_demoted_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT (topic_id, key) DO UPDATE SET branch_key = excluded.branch_key, \
                 name = excluded.name, description = excluded.description, \
                 position = excluded.position, status = excluded.status",
            )
            .bind(topic.to_string())
            .bind(user.to_string())
            .bind(skill.key.as_str())
            .bind(branch.key.as_str())
            .bind(&skill.name)
            .bind(&skill.description)
            .bind(i64::from(skill.position))
            .bind(skill_status_str(skill.status))
            .bind(i64::from(skill.level.get()))
            .bind(i64::from(skill.peak_level.get()))
            .bind(i64::from(skill.estimated))
            .bind(skill.level_changed_at.map(format_ts))
            .bind(skill.recheck_due_at.map(format_ts))
            .bind(skill.last_demoted_at.map(format_ts))
            .execute(&mut *conn)
            .await
            .map_err(write_error)?;
        }
    }
    Ok(true)
}

#[async_trait]
impl SkillRepository for SqliteSkillRepository {
    async fn replace_tree(
        &self,
        user: UserId,
        topic: TopicId,
        branches: &[SkillBranch],
    ) -> Result<(), RepositoryError> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let owned: Option<(i64,)> =
            sqlx::query_as("SELECT 1 FROM topics WHERE id = ? AND user_id = ?")
                .bind(topic.to_string())
                .bind(user.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?;
        if owned.is_none() {
            return Err(RepositoryError::MissingParent);
        }
        // Skills go with their branches by cascade.
        sqlx::query("DELETE FROM skill_branches WHERE topic_id = ? AND user_id = ?")
            .bind(topic.to_string())
            .bind(user.to_string())
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        for branch in branches {
            sqlx::query(
                "INSERT INTO skill_branches (topic_id, user_id, key, name, position, status) \
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(topic.to_string())
            .bind(user.to_string())
            .bind(branch.key.as_str())
            .bind(&branch.name)
            .bind(i64::from(branch.position))
            .bind(branch_status_str(branch.status))
            .execute(&mut *tx)
            .await
            .map_err(write_error)?;
            for skill in &branch.skills {
                sqlx::query(
                    "INSERT INTO skills (topic_id, user_id, key, branch_key, name, description, \
                     position, status, level, peak_level, estimated, level_changed_at, \
                     recheck_due_at, last_demoted_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(topic.to_string())
                .bind(user.to_string())
                .bind(skill.key.as_str())
                // The branch the skill is listed under wins over a stale copy.
                .bind(branch.key.as_str())
                .bind(&skill.name)
                .bind(&skill.description)
                .bind(i64::from(skill.position))
                .bind(skill_status_str(skill.status))
                .bind(i64::from(skill.level.get()))
                .bind(i64::from(skill.peak_level.get()))
                .bind(i64::from(skill.estimated))
                .bind(skill.level_changed_at.map(format_ts))
                .bind(skill.recheck_due_at.map(format_ts))
                .bind(skill.last_demoted_at.map(format_ts))
                .execute(&mut *tx)
                .await
                .map_err(write_error)?;
            }
        }
        tx.commit().await.map_err(storage)
    }

    async fn save_version(
        &self,
        user: UserId,
        topic: TopicId,
        branches: &[SkillBranch],
        version: u32,
        mission_version: u32,
        proposed_at: OffsetDateTime,
    ) -> Result<bool, RepositoryError> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let moved = save_version_in(
            &mut tx,
            user,
            topic,
            branches,
            version,
            mission_version,
            proposed_at,
        )
        .await?;
        if moved {
            tx.commit().await.map_err(storage)?;
        }
        Ok(moved)
    }

    async fn save_backfill(
        &self,
        user: UserId,
        topic: TopicId,
        branches: &[SkillBranch],
        version: u32,
        mission_version: u32,
        proposed_at: OffsetDateTime,
        assignments: &[RecordSkill],
    ) -> Result<bool, RepositoryError> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let moved = save_version_in(
            &mut tx,
            user,
            topic,
            branches,
            version,
            mission_version,
            proposed_at,
        )
        .await?;
        if !moved {
            return Ok(false);
        }
        // `save_version` keeps the levels of rows that exist; here the estimate
        // wins, so a row left over from an earlier map gets it too.
        for skill in branches.iter().flat_map(|b| &b.skills) {
            sqlx::query(
                "UPDATE skills SET level = ?, peak_level = ?, estimated = ? \
                 WHERE topic_id = ? AND key = ?",
            )
            .bind(i64::from(skill.level.get()))
            .bind(i64::from(skill.peak_level.get()))
            .bind(i64::from(skill.estimated))
            .bind(topic.to_string())
            .bind(skill.key.as_str())
            .execute(&mut *tx)
            .await
            .map_err(write_error)?;
        }
        for a in assignments {
            sqlx::query("UPDATE learning_records SET skill_key = ? WHERE id = ? AND topic_id = ?")
                .bind(a.skill_key.as_str())
                .bind(a.record_id.to_string())
                .bind(topic.to_string())
                .execute(&mut *tx)
                .await
                .map_err(write_error)?;
            // The card copies the record's key (`reviews.md` §2).
            sqlx::query(
                "UPDATE review_cards SET skill_key = ? WHERE record_id = ? AND topic_id = ?",
            )
            .bind(a.skill_key.as_str())
            .bind(a.record_id.to_string())
            .bind(topic.to_string())
            .execute(&mut *tx)
            .await
            .map_err(write_error)?;
        }
        tx.commit().await.map_err(storage)?;
        Ok(true)
    }

    async fn built_from_mission(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Option<u32>, RepositoryError> {
        let row: Option<(Option<i64>,)> = sqlx::query_as(
            "SELECT skills_mission_version FROM topics WHERE id = ? AND user_id = ?",
        )
        .bind(topic.to_string())
        .bind(user.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?;
        Ok(row.and_then(|(v,)| v).and_then(|v| u32::try_from(v).ok()))
    }

    async fn branches(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Vec<SkillBranch>, RepositoryError> {
        let branch_rows = sqlx::query(
            "SELECT key, name, position, status FROM skill_branches \
             WHERE topic_id = ? AND user_id = ? ORDER BY position, key",
        )
        .bind(topic.to_string())
        .bind(user.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        let skill_rows = sqlx::query(concat!(
            skill_select!(),
            " WHERE s.topic_id = ? AND s.user_id = ? ORDER BY s.position, s.key"
        ))
        .bind(topic.to_string())
        .bind(user.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        let skills = skill_rows
            .iter()
            .map(skill_from_row)
            .collect::<Result<Vec<_>, _>>()?;
        branch_rows
            .iter()
            .map(|row| {
                let key: String = row.try_get("key").map_err(storage)?;
                let name: String = row.try_get("name").map_err(storage)?;
                let status: String = row.try_get("status").map_err(storage)?;
                let branch_key = key_of(row, "key", &key)?;
                Ok(SkillBranch {
                    position: position_of(row, &key)?,
                    status: branch_status_parse(&status)
                        .ok_or_else(|| corrupt("branch status", &key))?,
                    skills: skills
                        .iter()
                        .filter(|s| s.branch_key == branch_key)
                        .cloned()
                        .collect(),
                    key: branch_key,
                    name,
                })
            })
            .collect()
    }

    async fn update_skill(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &Skill,
    ) -> Result<(), RepositoryError> {
        let result = sqlx::query(
            "UPDATE skills SET name = ?, description = ?, position = ?, status = ?, level = ?, \
             peak_level = ?, estimated = ?, level_changed_at = ?, recheck_due_at = ?, \
             last_demoted_at = ? WHERE topic_id = ? AND user_id = ? AND key = ?",
        )
        .bind(&skill.name)
        .bind(&skill.description)
        .bind(i64::from(skill.position))
        .bind(skill_status_str(skill.status))
        .bind(i64::from(skill.level.get()))
        .bind(i64::from(skill.peak_level.get()))
        .bind(i64::from(skill.estimated))
        .bind(skill.level_changed_at.map(format_ts))
        .bind(skill.recheck_due_at.map(format_ts))
        .bind(skill.last_demoted_at.map(format_ts))
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(skill.key.as_str())
        .execute(&self.pool)
        .await
        .map_err(constraint)?;
        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }
        Ok(())
    }

    async fn update_skill_guarded(
        &self,
        user: UserId,
        topic: TopicId,
        expected: &Skill,
        skill: &Skill,
    ) -> Result<bool, RepositoryError> {
        // `IS` compares NULLs too.
        let result = sqlx::query(
            "UPDATE skills SET level = ?, peak_level = ?, estimated = ?, level_changed_at = ?, \
             recheck_due_at = ?, last_demoted_at = ? WHERE topic_id = ? AND user_id = ? AND key = ? \
             AND level = ? AND peak_level = ? AND estimated = ? AND level_changed_at IS ? \
             AND recheck_due_at IS ? AND last_demoted_at IS ?",
        )
        .bind(i64::from(skill.level.get()))
        .bind(i64::from(skill.peak_level.get()))
        .bind(i64::from(skill.estimated))
        .bind(skill.level_changed_at.map(format_ts))
        .bind(skill.recheck_due_at.map(format_ts))
        .bind(skill.last_demoted_at.map(format_ts))
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(skill.key.as_str())
        .bind(i64::from(expected.level.get()))
        .bind(i64::from(expected.peak_level.get()))
        .bind(i64::from(expected.estimated))
        .bind(expected.level_changed_at.map(format_ts))
        .bind(expected.recheck_due_at.map(format_ts))
        .bind(expected.last_demoted_at.map(format_ts))
        .execute(&self.pool)
        .await
        .map_err(constraint)?;
        if result.rows_affected() > 0 {
            return Ok(true);
        }
        let exists: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM skills WHERE topic_id = ? AND user_id = ? AND key = ?",
        )
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(skill.key.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?;
        if exists.is_some() {
            Ok(false)
        } else {
            Err(RepositoryError::NotFound)
        }
    }

    async fn set_branch_status(
        &self,
        user: UserId,
        topic: TopicId,
        branch: &SkillKey,
        status: BranchStatus,
    ) -> Result<(), RepositoryError> {
        let result = sqlx::query(
            "UPDATE skill_branches SET status = ? WHERE topic_id = ? AND user_id = ? AND key = ?",
        )
        .bind(branch_status_str(status))
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(branch.as_str())
        .execute(&self.pool)
        .await
        .map_err(storage)?;
        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct SqliteEvidenceRepository {
    pool: SqlitePool,
}

impl SqliteEvidenceRepository {
    #[must_use]
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

const fn source_str(s: EvidenceSource) -> &'static str {
    match s {
        EvidenceSource::Diagnostic => "diagnostic",
        EvidenceSource::Exercise => "exercise",
        EvidenceSource::FollowUp => "follow_up",
        EvidenceSource::SurpriseCheck => "surprise_check",
        EvidenceSource::BranchAssessment => "branch_assessment",
        EvidenceSource::FinalAssessment => "final_assessment",
        EvidenceSource::Review => "review",
    }
}

fn source_parse(s: &str) -> Option<EvidenceSource> {
    Some(match s {
        "diagnostic" => EvidenceSource::Diagnostic,
        "exercise" => EvidenceSource::Exercise,
        "follow_up" => EvidenceSource::FollowUp,
        "surprise_check" => EvidenceSource::SurpriseCheck,
        "branch_assessment" => EvidenceSource::BranchAssessment,
        "final_assessment" => EvidenceSource::FinalAssessment,
        "review" => EvidenceSource::Review,
        _ => return None,
    })
}

const fn verdict_str(v: EvidenceVerdict) -> &'static str {
    match v {
        EvidenceVerdict::Correct => "correct",
        EvidenceVerdict::Partial => "partial",
        EvidenceVerdict::Incorrect => "incorrect",
        EvidenceVerdict::Again => "again",
    }
}

fn verdict_parse(s: &str) -> Option<EvidenceVerdict> {
    Some(match s {
        "correct" => EvidenceVerdict::Correct,
        "partial" => EvidenceVerdict::Partial,
        "incorrect" => EvidenceVerdict::Incorrect,
        "again" => EvidenceVerdict::Again,
        _ => return None,
    })
}

const fn result_str(r: domain::EvidenceResult) -> &'static str {
    match r {
        domain::EvidenceResult::Pass => "pass",
        domain::EvidenceResult::Fail => "fail",
        domain::EvidenceResult::Neutral => "neutral",
    }
}

const fn recall_str(r: Recall) -> &'static str {
    match r {
        Recall::Unprompted => "unprompted",
        Recall::Guided => "guided",
    }
}

const fn class_str(c: ExerciseClass) -> &'static str {
    match c {
        ExerciseClass::Open => "open",
        ExerciseClass::Closed => "closed",
    }
}

pub(crate) const fn probe_str(p: Probe) -> &'static str {
    match p {
        Probe::Standard => "standard",
        Probe::EdgeCase => "edge_case",
        Probe::TeachBack => "teach_back",
    }
}

const fn session_kind_str(k: SessionKind) -> &'static str {
    match k {
        SessionKind::Lesson => "lesson",
        SessionKind::Chat => "chat",
        SessionKind::Review => "review",
    }
}

fn opt_uuid(row: &SqliteRow, column: &str) -> Result<Option<Uuid>, RepositoryError> {
    let raw: Option<String> = row.try_get(column).map_err(storage)?;
    raw.as_deref().map(parse_id).transpose()
}

fn evidence_from_row(row: &SqliteRow) -> Result<EvidenceRecord, RepositoryError> {
    let id_raw: String = row.try_get("id").map_err(storage)?;
    let bad = |what: &str| corrupt(what, &id_raw);
    let text =
        |column: &str| -> Result<String, RepositoryError> { row.try_get(column).map_err(storage) };
    let source = source_parse(&text("source")?).ok_or_else(|| bad("evidence source"))?;
    let verdict = verdict_parse(&text("verdict")?).ok_or_else(|| bad("evidence verdict"))?;
    let recall = match text("recall")?.as_str() {
        "unprompted" => Recall::Unprompted,
        "guided" => Recall::Guided,
        _ => return Err(bad("evidence recall")),
    };
    let class = match text("exercise_class")?.as_str() {
        "open" => ExerciseClass::Open,
        "closed" => ExerciseClass::Closed,
        _ => return Err(bad("evidence class")),
    };
    let probe = match text("probe")?.as_str() {
        "standard" => Probe::Standard,
        "edge_case" => Probe::EdgeCase,
        "teach_back" => Probe::TeachBack,
        _ => return Err(bad("evidence probe")),
    };
    let session_id = opt_uuid(row, "session_id")?;
    let session = match (text("session_kind")?.as_str(), session_id) {
        ("review", None) => None,
        ("lesson", Some(id)) => Some(SessionRef {
            kind: SessionKind::Lesson,
            id,
        }),
        ("chat", Some(id)) => Some(SessionRef {
            kind: SessionKind::Chat,
            id,
        }),
        _ => return Err(bad("evidence session")),
    };
    // The result is derived, never trusted from the file: a stored value that
    // disagrees with the rule means the row was tampered with or the rule moved.
    let evidence = Evidence::new(
        source,
        verdict,
        recall,
        class,
        probe,
        session,
        parse_ts(&text("created_at")?)?,
    )
    .filter(|e| result_str(e.result) == text("result").unwrap_or_default())
    .ok_or_else(|| bad("evidence result"))?;
    let topic: String = text("topic_id")?;
    Ok(EvidenceRecord {
        id: EvidenceId::new(parse_id(&id_raw)?),
        topic_id: TopicId::new(parse_id(&topic)?),
        skill_key: key_of(row, "skill_key", &id_raw)?,
        evidence,
        lesson_id: opt_uuid(row, "lesson_id")?.map(LessonId::new),
        block_id: row.try_get("block_id").map_err(storage)?,
        attempt_id: opt_uuid(row, "attempt_id")?.map(AttemptId::new),
        slot_id: row.try_get("slot_id").map_err(storage)?,
        card_id: opt_uuid(row, "card_id")?.map(ReviewCardId::new),
        level_before: level_of(row, "level_before", &id_raw)?,
        level_after: level_of(row, "level_after", &id_raw)?,
        previous_level_changed_at: opt_ts(row, "previous_level_changed_at")?,
        previous_last_demoted_at: opt_ts(row, "previous_last_demoted_at")?,
    })
}

/// The columns of one evidence row; the two inserts differ only in what
/// follows (a plain insert, or one that skips an attempt already counted).
macro_rules! evidence_insert {
    ($tail:literal) => {
        concat!(
            "INSERT INTO skill_evidence (id, topic_id, user_id, skill_key, source, verdict, \
             result, recall, exercise_class, probe, session_kind, session_id, lesson_id, \
             block_id, attempt_id, slot_id, card_id, level_before, level_after, created_at, \
             previous_level_changed_at, previous_last_demoted_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            $tail
        )
    };
}

type EvidenceQuery<'q> = sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>;

/// Binds one record to `evidence_insert!`. Reviews carry no session id
/// (contract §6), so a review-kind session is refused.
fn bind_evidence<'q>(
    query: EvidenceQuery<'q>,
    user: UserId,
    record: &EvidenceRecord,
) -> Result<EvidenceQuery<'q>, RepositoryError> {
    let e = &record.evidence;
    let (kind, session_id) = match e.session {
        None => ("review", None),
        Some(SessionRef {
            kind: SessionKind::Review,
            ..
        }) => return Err(RepositoryError::RuleViolated),
        Some(s) => (session_kind_str(s.kind), Some(s.id.to_string())),
    };
    Ok(query
        .bind(record.id.to_string())
        .bind(record.topic_id.to_string())
        .bind(user.to_string())
        .bind(record.skill_key.as_str().to_owned())
        .bind(source_str(e.source))
        .bind(verdict_str(e.verdict))
        .bind(result_str(e.result))
        .bind(recall_str(e.recall))
        .bind(class_str(e.exercise_class))
        .bind(probe_str(e.probe))
        .bind(kind)
        .bind(session_id)
        .bind(record.lesson_id.map(|v| v.to_string()))
        .bind(record.block_id.clone())
        .bind(record.attempt_id.map(|v| v.to_string()))
        .bind(record.slot_id.clone())
        .bind(record.card_id.map(|v| v.to_string()))
        .bind(i64::from(record.level_before.get()))
        .bind(i64::from(record.level_after.get()))
        .bind(format_ts(e.created_at))
        .bind(record.previous_level_changed_at.map(format_ts))
        .bind(record.previous_last_demoted_at.map(format_ts)))
}

impl SqliteEvidenceRepository {
    /// Inserts the evidence (`insert_sql` skips a row already counted) and
    /// moves the skill in one transaction, only if the stored skill still
    /// matches `basis`.
    async fn insert_guarded(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
        insert_sql: &'static str,
    ) -> Result<AttemptEvidence, RepositoryError> {
        if skill.key != record.skill_key {
            return Err(RepositoryError::RuleViolated);
        }
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let inserted = bind_evidence(sqlx::query(insert_sql), user, record)?
            .execute(&mut *tx)
            .await
            .map_err(constraint)?;
        if inserted.rows_affected() == 0 {
            return Ok(AttemptEvidence::AlreadyRecorded);
        }
        // Optimistic concurrency: the write applies only to the state the
        // decision was computed from. `IS` compares NULLs too. The evidence
        // count includes the row just inserted in this transaction.
        let moved = sqlx::query(
            "UPDATE skills SET level = ?, peak_level = ?, estimated = ?, level_changed_at = ?, \
             recheck_due_at = ?, last_demoted_at = ? WHERE topic_id = ? AND user_id = ? AND key = ? \
             AND level = ? AND peak_level = ? AND level_changed_at IS ? AND recheck_due_at IS ? \
             AND last_demoted_at IS ? \
             AND (SELECT COUNT(*) FROM skill_evidence \
                  WHERE topic_id = ? AND user_id = ? AND skill_key = ?) = ?",
        )
        .bind(i64::from(skill.level.get()))
        .bind(i64::from(skill.peak_level.get()))
        .bind(i64::from(skill.estimated))
        .bind(skill.level_changed_at.map(format_ts))
        .bind(skill.recheck_due_at.map(format_ts))
        .bind(skill.last_demoted_at.map(format_ts))
        .bind(record.topic_id.to_string())
        .bind(user.to_string())
        .bind(skill.key.as_str())
        .bind(i64::from(basis.level.get()))
        .bind(i64::from(basis.peak_level.get()))
        .bind(basis.level_changed_at.map(format_ts))
        .bind(basis.recheck_due_at.map(format_ts))
        .bind(basis.last_demoted_at.map(format_ts))
        .bind(record.topic_id.to_string())
        .bind(user.to_string())
        .bind(skill.key.as_str())
        .bind(i64::try_from(basis.evidence_count).unwrap_or(i64::MAX) + 1)
        .execute(&mut *tx)
        .await
        .map_err(constraint)?;
        if moved.rows_affected() == 0 {
            // Dropping the transaction rolls the evidence back. Either the
            // skill is gone or it changed since the basis was read.
            let exists: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM skills WHERE topic_id = ? AND user_id = ? AND key = ?",
            )
            .bind(record.topic_id.to_string())
            .bind(user.to_string())
            .bind(skill.key.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?;
            return if exists.is_some() {
                Ok(AttemptEvidence::Stale)
            } else {
                Err(RepositoryError::NotFound)
            };
        }
        tx.commit().await.map_err(storage)?;
        Ok(AttemptEvidence::Written)
    }
}

#[async_trait]
impl EvidenceRepository for SqliteEvidenceRepository {
    async fn insert(&self, user: UserId, record: &EvidenceRecord) -> Result<(), RepositoryError> {
        bind_evidence(sqlx::query(evidence_insert!("")), user, record)?
            .execute(&self.pool)
            .await
            .map_err(constraint)?;
        Ok(())
    }

    async fn insert_for_attempt(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
    ) -> Result<AttemptEvidence, RepositoryError> {
        if record.attempt_id.is_none() {
            return Err(RepositoryError::RuleViolated);
        }
        // The target repeats the partial index's WHERE, as SQLite requires; a
        // conflict on the id or a CHECK is still an error, never swallowed.
        self.insert_guarded(
            user,
            record,
            basis,
            skill,
            evidence_insert!(" ON CONFLICT (attempt_id) WHERE attempt_id IS NOT NULL DO NOTHING"),
        )
        .await
    }

    async fn insert_for_review(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
    ) -> Result<AttemptEvidence, RepositoryError> {
        if record.evidence.source != EvidenceSource::Review || record.card_id.is_none() {
            return Err(RepositoryError::RuleViolated);
        }
        // The id is the id of the review log: the same vote never counts twice.
        self.insert_guarded(
            user,
            record,
            basis,
            skill,
            evidence_insert!(" ON CONFLICT (id) DO NOTHING"),
        )
        .await
    }

    async fn insert_for_chat(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
    ) -> Result<AttemptEvidence, RepositoryError> {
        if !matches!(
            record.evidence.session,
            Some(SessionRef {
                kind: SessionKind::Chat,
                ..
            })
        ) {
            return Err(RepositoryError::RuleViolated);
        }
        // The id is the id of the learner's answer: it never counts twice.
        self.insert_guarded(
            user,
            record,
            basis,
            skill,
            evidence_insert!(" ON CONFLICT (id) DO NOTHING"),
        )
        .await
    }

    async fn undo_review(&self, user: UserId, id: EvidenceId) -> Result<bool, RepositoryError> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let Some(row) = sqlx::query(
            "SELECT topic_id, skill_key, level_before, level_after, created_at, \
             previous_level_changed_at, previous_last_demoted_at FROM skill_evidence \
             WHERE id = ? AND user_id = ? AND source = 'review'",
        )
        .bind(id.to_string())
        .bind(user.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage)?
        else {
            return Ok(false);
        };
        let raw = id.to_string();
        let level_before = level_of(&row, "level_before", &raw)?;
        let level_after = level_of(&row, "level_after", &raw)?;
        let topic: String = row.try_get("topic_id").map_err(storage)?;
        let created_at: String = row.try_get("created_at").map_err(storage)?;
        sqlx::query("DELETE FROM skill_evidence WHERE id = ? AND user_id = ?")
            .bind(&raw)
            .bind(user.to_string())
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        if level_after < level_before {
            // A demotion sets both timestamps to the evidence's time, so a
            // skill that still carries them and the lowered level has not
            // changed since (a down-up-down sequence would differ in
            // `level_changed_at`). When the guard misses, only the row goes.
            sqlx::query(
                "UPDATE skills SET level = ?, level_changed_at = ?, last_demoted_at = ? \
                 WHERE topic_id = ? AND user_id = ? AND key = ? AND level = ? \
                 AND level_changed_at = ? AND last_demoted_at = ?",
            )
            .bind(i64::from(level_before.get()))
            .bind(opt_ts(&row, "previous_level_changed_at")?.map(format_ts))
            .bind(opt_ts(&row, "previous_last_demoted_at")?.map(format_ts))
            .bind(&topic)
            .bind(user.to_string())
            .bind(row.try_get::<String, _>("skill_key").map_err(storage)?)
            .bind(i64::from(level_after.get()))
            .bind(&created_at)
            .bind(&created_at)
            .execute(&mut *tx)
            .await
            .map_err(constraint)?;
        }
        tx.commit().await.map_err(storage)?;
        Ok(true)
    }

    async fn last_surprise_check_at(
        &self,
        user: UserId,
        topic: TopicId,
        kind: SessionKind,
    ) -> Result<Option<OffsetDateTime>, RepositoryError> {
        // Timestamps are stored in one fixed-width format, so MAX is the latest.
        let last: Option<String> = sqlx::query_scalar(
            "SELECT MAX(created_at) FROM skill_evidence WHERE topic_id = ? AND user_id = ? \
             AND source = 'surprise_check' AND session_kind = ?",
        )
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(session_kind_str(kind))
        .fetch_one(&self.pool)
        .await
        .map_err(storage)?;
        last.as_deref().map(parse_ts).transpose()
    }

    async fn list_for_skill(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &SkillKey,
    ) -> Result<Vec<EvidenceRecord>, RepositoryError> {
        let rows = sqlx::query(
            "SELECT * FROM skill_evidence WHERE topic_id = ? AND user_id = ? AND skill_key = ? \
             ORDER BY created_at, id",
        )
        .bind(topic.to_string())
        .bind(user.to_string())
        .bind(skill.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter().map(evidence_from_row).collect()
    }
}

#[cfg(test)]
#[allow(clippy::assert_is_empty)] // the awaited call is the point; a variable would only add noise
mod tests {
    use super::*;
    use crate::repositories::{SqliteFolderRepository, SqliteTopicRepository};
    use crate::sqlite::{connect, migrate};
    use domain::{
        EvidenceResult, FolderId, FolderName, FolderRepository, NewFolder, SkillTree, Topic,
        TopicRepository, TopicTitle,
    };
    use time::macros::datetime;

    const ALICE: UserId = UserId::OWNER;

    fn bob() -> UserId {
        UserId::new(Uuid::from_u128(0xb0b))
    }

    struct Fixture {
        pool: SqlitePool,
        skills: SqliteSkillRepository,
        evidence: SqliteEvidenceRepository,
        topics: SqliteTopicRepository,
    }

    fn topic_id(n: u128) -> TopicId {
        TopicId::new(Uuid::from_u128(n))
    }

    async fn fixture() -> Fixture {
        let pool = connect("sqlite::memory:").await.unwrap();
        migrate(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO users (id, username, display_name, created_at) VALUES (?, 'bob', 'Bob', ?)",
        )
        .bind(bob().to_string())
        .bind(format_ts(datetime!(2026-11-08 10:00 UTC)))
        .execute(&pool)
        .await
        .unwrap();
        let f = Fixture {
            skills: SqliteSkillRepository::new(pool.clone()),
            evidence: SqliteEvidenceRepository::new(pool.clone()),
            topics: SqliteTopicRepository::new(pool.clone()),
            pool,
        };
        // Topic 1 and 2 belong to alice, topic 3 to bob.
        add_topic(&f, ALICE, 1, 1).await;
        add_topic(&f, ALICE, 2, 1).await;
        add_topic(&f, bob(), 3, 2).await;
        f
    }

    async fn add_topic(f: &Fixture, user: UserId, topic: u128, folder: u128) {
        let folders = SqliteFolderRepository::new(f.pool.clone());
        let folder_id = FolderId::new(Uuid::from_u128(folder));
        // The folder is created once per owner; a second call is a duplicate id.
        let _ = folders
            .insert(NewFolder {
                user_id: user,
                id: folder_id,
                name: FolderName::parse("F").unwrap(),
                created_at: datetime!(2026-11-08 10:00 UTC),
            })
            .await;
        f.topics
            .insert(&Topic::new(
                topic_id(topic),
                user,
                folder_id,
                TopicTitle::parse(&format!("T{topic}")).unwrap(),
                datetime!(2026-11-08 10:00 UTC),
            ))
            .await
            .unwrap();
    }

    fn drafts(prefix: &str, n: usize) -> Vec<domain::SkillDraft> {
        (0..n)
            .map(|i| domain::SkillDraft {
                key: format!("{prefix}{i}"),
                name: format!("Skill {i}"),
                description: "does a thing".into(),
            })
            .collect()
    }

    fn flat() -> Vec<SkillBranch> {
        SkillTree::flat(&TopicTitle::parse("Rust").unwrap(), drafts("s", 4))
            .unwrap()
            .branches()
            .to_vec()
    }

    fn key(s: &str) -> SkillKey {
        SkillKey::parse(s).unwrap()
    }

    fn record(
        n: u128,
        topic: u128,
        skill: &str,
        source: EvidenceSource,
        verdict: EvidenceVerdict,
        secs: i64,
    ) -> EvidenceRecord {
        let session = (source != EvidenceSource::Review).then_some(SessionRef {
            kind: SessionKind::Lesson,
            id: Uuid::from_u128(77),
        });
        EvidenceRecord {
            id: EvidenceId::new(Uuid::from_u128(n)),
            topic_id: topic_id(topic),
            skill_key: key(skill),
            evidence: Evidence::new(
                source,
                verdict,
                Recall::Unprompted,
                ExerciseClass::Open,
                Probe::Standard,
                session,
                datetime!(2026-11-09 10:00 UTC) + time::Duration::seconds(secs),
            )
            .unwrap(),
            lesson_id: Some(LessonId::new(Uuid::from_u128(9))),
            block_id: Some("b1".into()),
            attempt_id: None,
            slot_id: Some("slot".into()),
            card_id: None,
            level_before: SkillLevel::new(1).unwrap(),
            level_after: SkillLevel::new(2).unwrap(),
            previous_level_changed_at: None,
            previous_last_demoted_at: None,
        }
    }

    async fn count(pool: &SqlitePool, table: &str) -> i64 {
        // Table names here are literals of the tests, never user input.
        let sql = format!("SELECT COUNT(*) FROM {table}");
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// Topic 1 with the flat tree stored and the topic in `state`.
    async fn seeded(f: &Fixture, state: domain::SkillsState) {
        f.skills
            .replace_tree(ALICE, topic_id(1), &flat())
            .await
            .unwrap();
        let at = datetime!(2026-11-09 09:00 UTC);
        assert!(
            f.topics
                .transition_skills_state(
                    ALICE,
                    topic_id(1),
                    domain::SkillsState::None,
                    state,
                    domain::SkillsStamps {
                        version: Some(1),
                        proposed_at: Some(at),
                        confirmed_at: Some(at),
                    },
                    at,
                )
                .await
                .unwrap()
        );
    }

    /// The version 2 a mission change would save: `s0` dropped (retired, after
    /// the active ones), `s1` kept under a new name, `n0` new.
    fn version_two() -> Vec<SkillBranch> {
        let mut branches = flat();
        let skills = &mut branches[0].skills;
        let mut dropped = skills.remove(0);
        dropped.status = SkillStatus::Retired;
        skills[0].name = "Renamed".into();
        // A stale level in the list: the stored one must win.
        skills[0].level = SkillLevel::new(0).unwrap();
        let mut new = skills[2].clone();
        new.key = key("n0");
        skills.push(new);
        for (i, s) in skills.iter_mut().enumerate() {
            s.position = u32::try_from(i).unwrap();
        }
        dropped.position = u32::try_from(skills.len()).unwrap();
        skills.push(dropped);
        branches
    }

    #[tokio::test]
    async fn saving_a_version_is_one_transaction_that_keeps_level_and_evidence() {
        let f = fixture().await;
        // `generating` with the stamps of the confirmed v1 still on the row.
        seeded(&f, domain::SkillsState::Generating).await;
        let mut kept = flat()[0].skills[1].clone();
        kept.level = SkillLevel::new(3).unwrap();
        kept.peak_level = SkillLevel::new(3).unwrap();
        f.skills
            .update_skill(ALICE, topic_id(1), &kept)
            .await
            .unwrap();
        // Evidence on the skill about to be retired.
        f.evidence
            .insert(
                ALICE,
                &record(
                    1,
                    1,
                    "s0",
                    EvidenceSource::Exercise,
                    EvidenceVerdict::Correct,
                    0,
                ),
            )
            .await
            .unwrap();

        let at = datetime!(2026-11-12 10:00 UTC);
        let applied = f
            .skills
            .save_version(ALICE, topic_id(1), &version_two(), 2, 1, at)
            .await
            .unwrap();
        assert!(applied);

        let topic = f.topics.get(ALICE, topic_id(1)).await.unwrap().unwrap();
        assert_eq!(topic.skills_state, domain::SkillsState::Proposed);
        assert_eq!(topic.skills_version, Some(2));
        assert_eq!(topic.skills_proposed_at, Some(at));
        assert_eq!(topic.skills_confirmed_at, None);
        // The stamp is written with the map and read back through the port.
        assert_eq!(
            f.skills
                .built_from_mission(ALICE, topic_id(1))
                .await
                .unwrap(),
            Some(1)
        );
        assert_eq!(
            f.skills
                .built_from_mission(bob(), topic_id(1))
                .await
                .unwrap(),
            None
        );

        let stored = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        assert_eq!(stored.len(), 1);
        let by_key = |k: &str| {
            stored[0]
                .skills
                .iter()
                .find(|s| s.key.as_str() == k)
                .unwrap()
        };
        assert_eq!(by_key("s1").name, "Renamed");
        assert_eq!(by_key("s1").level.get(), 3, "the stored level stays");
        assert_eq!(by_key("s0").status, SkillStatus::Retired);
        assert_eq!(by_key("n0").status, SkillStatus::Active);
        assert_eq!(by_key("n0").level.get(), 0);
        assert_eq!(stored[0].skills.len(), 5);
        // The evidence of the retired skill is still there.
        assert_eq!(
            f.evidence
                .list_for_skill(ALICE, topic_id(1), &key("s0"))
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_save_whose_transition_does_not_apply_writes_nothing() {
        let f = fixture().await;
        // Still `proposed`: the job lost the race to something else.
        seeded(&f, domain::SkillsState::Proposed).await;
        let before = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        let topic_before = f.topics.get(ALICE, topic_id(1)).await.unwrap().unwrap();
        let at = datetime!(2026-11-12 10:00 UTC);

        let applied = f
            .skills
            .save_version(ALICE, topic_id(1), &version_two(), 2, 1, at)
            .await
            .unwrap();
        assert!(!applied);
        assert_eq!(f.skills.branches(ALICE, topic_id(1)).await.unwrap(), before);
        assert_eq!(
            f.topics.get(ALICE, topic_id(1)).await.unwrap().unwrap(),
            topic_before
        );
        // Another user's topic is not theirs to write.
        assert!(matches!(
            f.skills
                .save_version(bob(), topic_id(1), &version_two(), 2, 1, at)
                .await,
            Err(RepositoryError::MissingParent)
        ));
    }

    #[tokio::test]
    async fn a_failure_in_the_rows_rolls_the_transition_back() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Generating).await;
        let mut branches = version_two();
        // A skill key that is also a branch key: the trigger aborts the insert.
        branches[0].skills[0].key = key("main");
        let at = datetime!(2026-11-12 10:00 UTC);
        let err = f
            .skills
            .save_version(ALICE, topic_id(1), &branches, 2, 1, at)
            .await;
        assert!(matches!(err, Err(RepositoryError::Duplicate)), "{err:?}");
        let topic = f.topics.get(ALICE, topic_id(1)).await.unwrap().unwrap();
        assert_eq!(topic.skills_state, domain::SkillsState::Generating);
        assert_eq!(topic.skills_version, Some(1));
    }

    #[tokio::test]
    async fn confirming_checks_the_version_in_the_write() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let at = datetime!(2026-11-12 10:00 UTC);
        assert!(
            !f.topics
                .confirm_skills(ALICE, topic_id(1), 2, at)
                .await
                .unwrap()
        );
        assert!(
            !f.topics
                .confirm_skills(bob(), topic_id(1), 1, at)
                .await
                .unwrap()
        );
        assert!(
            f.topics
                .confirm_skills(ALICE, topic_id(1), 1, at)
                .await
                .unwrap()
        );
        let topic = f.topics.get(ALICE, topic_id(1)).await.unwrap().unwrap();
        assert_eq!(topic.skills_state, domain::SkillsState::Confirmed);
        assert_eq!(topic.skills_confirmed_at, Some(at));
        // Not twice.
        assert!(
            !f.topics
                .confirm_skills(ALICE, topic_id(1), 1, at)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn tree_round_trips_with_updated_skill_and_branch_status() {
        let f = fixture().await;
        let tree = flat();
        f.skills
            .replace_tree(ALICE, topic_id(1), &tree)
            .await
            .unwrap();
        assert_eq!(f.skills.branches(ALICE, topic_id(1)).await.unwrap(), tree);

        let mut skill = tree[0].skills[1].clone();
        skill.level = SkillLevel::new(3).unwrap();
        skill.peak_level = SkillLevel::new(4).unwrap();
        skill.estimated = true;
        skill.status = SkillStatus::Retired;
        skill.level_changed_at = Some(datetime!(2026-11-09 10:00:00.123 UTC));
        skill.recheck_due_at = Some(datetime!(2026-11-10 10:00 UTC));
        skill.last_demoted_at = Some(datetime!(2026-11-08 09:00 UTC));
        f.skills
            .update_skill(ALICE, topic_id(1), &skill)
            .await
            .unwrap();
        f.skills
            .set_branch_status(ALICE, topic_id(1), &key("main"), BranchStatus::Learning)
            .await
            .unwrap();

        let back = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        assert_eq!(back[0].status, BranchStatus::Learning);
        assert_eq!(back[0].skills[1], skill);
        assert_eq!(back[0].skills[0], tree[0].skills[0]);

        let missing = Skill {
            key: key("nope"),
            ..skill
        };
        assert!(matches!(
            f.skills.update_skill(ALICE, topic_id(1), &missing).await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.skills
                .set_branch_status(ALICE, topic_id(1), &key("nope"), BranchStatus::Passed)
                .await,
            Err(RepositoryError::NotFound)
        ));
    }

    #[tokio::test]
    async fn replace_tree_swaps_the_whole_decomposition() {
        let f = fixture().await;
        f.skills
            .replace_tree(ALICE, topic_id(1), &flat())
            .await
            .unwrap();
        let tree = SkillTree::tree(vec![
            domain::BranchDraft {
                key: "a".into(),
                name: "A".into(),
                skills: drafts("a_", 3),
            },
            domain::BranchDraft {
                key: "b".into(),
                name: "B".into(),
                skills: drafts("b_", 3),
            },
        ])
        .unwrap();
        f.skills
            .replace_tree(ALICE, topic_id(1), tree.branches())
            .await
            .unwrap();
        let back = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        assert_eq!(back, tree.branches());
        assert_eq!(count(&f.pool, "skills").await, 6);
    }

    #[tokio::test]
    async fn keys_are_unique_per_topic_across_branches_and_skills() {
        let f = fixture().await;
        let good = flat();
        f.skills
            .replace_tree(ALICE, topic_id(1), &good)
            .await
            .unwrap();

        // A skill whose key is the branch's key.
        let mut clash = flat();
        clash[0].skills[0].key = key("main");
        assert!(matches!(
            f.skills.replace_tree(ALICE, topic_id(1), &clash).await,
            Err(RepositoryError::Duplicate)
        ));
        // A branch whose key is an earlier skill's key.
        let mut tree = SkillTree::tree(vec![
            domain::BranchDraft {
                key: "a".into(),
                name: "A".into(),
                skills: drafts("a_", 3),
            },
            domain::BranchDraft {
                key: "b".into(),
                name: "B".into(),
                skills: drafts("b_", 3),
            },
        ])
        .unwrap()
        .branches()
        .to_vec();
        tree[1].key = key("a_0");
        for s in &mut tree[1].skills {
            s.branch_key = key("a_0");
        }
        assert!(matches!(
            f.skills.replace_tree(ALICE, topic_id(1), &tree).await,
            Err(RepositoryError::Duplicate)
        ));
        // The same skill key twice.
        let mut twice = flat();
        twice[0].skills[1].key = key("s0");
        assert!(matches!(
            f.skills.replace_tree(ALICE, topic_id(1), &twice).await,
            Err(RepositoryError::Duplicate)
        ));
        // Failed replacements rolled back: the original tree is intact.
        assert_eq!(f.skills.branches(ALICE, topic_id(1)).await.unwrap(), good);
        // Another topic has its own key space.
        f.skills
            .replace_tree(ALICE, topic_id(2), &good)
            .await
            .unwrap();
        assert_eq!(f.skills.branches(ALICE, topic_id(2)).await.unwrap(), good);
    }

    #[tokio::test]
    async fn deleting_the_topic_cascades_to_branches_skills_and_evidence() {
        let f = fixture().await;
        f.skills
            .replace_tree(ALICE, topic_id(1), &flat())
            .await
            .unwrap();
        f.skills
            .replace_tree(ALICE, topic_id(2), &flat())
            .await
            .unwrap();
        let r = record(
            1,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        f.evidence.insert(ALICE, &r).await.unwrap();
        let r2 = record(
            2,
            2,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        f.evidence.insert(ALICE, &r2).await.unwrap();

        assert!(f.topics.delete(ALICE, topic_id(1)).await.unwrap());
        assert!(
            f.skills
                .branches(ALICE, topic_id(1))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(count(&f.pool, "skill_branches").await, 1);
        assert_eq!(count(&f.pool, "skills").await, 4);
        assert_eq!(count(&f.pool, "skill_evidence").await, 1);
    }

    #[tokio::test]
    async fn another_user_can_neither_read_nor_write() {
        let f = fixture().await;
        let tree = flat();
        f.skills
            .replace_tree(ALICE, topic_id(1), &tree)
            .await
            .unwrap();
        let r = record(
            1,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        f.evidence.insert(ALICE, &r).await.unwrap();

        assert!(
            f.skills
                .branches(bob(), topic_id(1))
                .await
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            f.skills.replace_tree(bob(), topic_id(1), &tree).await,
            Err(RepositoryError::MissingParent)
        ));
        let mut skill = tree[0].skills[0].clone();
        skill.level = SkillLevel::new(5).unwrap();
        assert!(matches!(
            f.skills.update_skill(bob(), topic_id(1), &skill).await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.skills
                .set_branch_status(bob(), topic_id(1), &key("main"), BranchStatus::Passed)
                .await,
            Err(RepositoryError::NotFound)
        ));
        let intruder = record(
            2,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            1,
        );
        assert!(matches!(
            f.evidence.insert(bob(), &intruder).await,
            Err(RepositoryError::MissingParent)
        ));
        assert!(
            f.evidence
                .list_for_skill(bob(), topic_id(1), &key("s0"))
                .await
                .unwrap()
                .is_empty()
        );
        // Nothing of alice's changed.
        let after = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        assert_eq!(after[0].skills[0].level, SkillLevel::ZERO);
        assert_eq!(after[0].status, BranchStatus::NotStarted);
        assert_eq!(count(&f.pool, "skill_evidence").await, 1);
    }

    #[tokio::test]
    async fn evidence_round_trips_in_order_and_last_checked_is_derived() {
        let f = fixture().await;
        f.skills
            .replace_tree(ALICE, topic_id(1), &flat())
            .await
            .unwrap();
        let later = record(
            2,
            1,
            "s0",
            EvidenceSource::SurpriseCheck,
            EvidenceVerdict::Incorrect,
            20,
        );
        let first = record(
            1,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            10,
        );
        let neutral = record(
            3,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Partial,
            30,
        );
        let review = record(
            4,
            1,
            "s0",
            EvidenceSource::Review,
            EvidenceVerdict::Again,
            40,
        );
        for r in [&later, &first, &neutral, &review] {
            f.evidence.insert(ALICE, r).await.unwrap();
        }
        let listed = f
            .evidence
            .list_for_skill(ALICE, topic_id(1), &key("s0"))
            .await
            .unwrap();
        assert_eq!(listed, vec![first.clone(), later.clone(), neutral, review]);
        assert_eq!(later.evidence.result, EvidenceResult::Fail);
        assert!(
            f.evidence
                .list_for_skill(ALICE, topic_id(1), &key("s1"))
                .await
                .unwrap()
                .is_empty()
        );

        // Neutral and review evidence do not count as a check: the latest
        // pass/fail is the surprise check.
        let skills = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        assert_eq!(
            skills[0].skills[0].last_checked_at,
            Some(later.evidence.created_at)
        );
        assert_eq!(skills[0].skills[1].last_checked_at, None);
    }

    #[tokio::test]
    async fn the_database_rejects_out_of_range_values() {
        let f = fixture().await;
        f.skills
            .replace_tree(ALICE, topic_id(1), &flat())
            .await
            .unwrap();
        let t = topic_id(1).to_string();
        let attempts = [
            (
                "UPDATE topics SET target_level = 3 WHERE id = ?",
                "target_level",
            ),
            (
                "UPDATE topics SET tutoring_mode = 'strict' WHERE id = ?",
                "tutoring_mode",
            ),
            ("UPDATE skills SET level = 6 WHERE topic_id = ?", "level"),
        ];
        for (sql, what) in attempts {
            let r = sqlx::query(sql).bind(&t).execute(&f.pool).await;
            assert!(r.is_err(), "{what} accepted");
        }
        // A review-kind evidence row must have no session.
        let r = sqlx::query(
            "INSERT INTO skill_evidence (id, topic_id, user_id, skill_key, source, verdict, \
             result, recall, exercise_class, probe, session_kind, session_id, level_before, \
             level_after, created_at) VALUES ('e1', ?, ?, 's0', 'review', 'again', 'fail', \
             'unprompted', 'open', 'standard', 'review', 'sess', 1, 0, '2026-11-09T10:00:00.000Z')",
        )
        .bind(&t)
        .bind(ALICE.to_string())
        .execute(&f.pool)
        .await;
        assert!(r.is_err(), "review evidence with a session accepted");
    }

    #[tokio::test]
    async fn evidence_rejects_duplicates_and_reviews_with_a_session() {
        let f = fixture().await;
        let r = record(
            1,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        f.evidence.insert(ALICE, &r).await.unwrap();
        assert!(matches!(
            f.evidence.insert(ALICE, &r).await,
            Err(RepositoryError::Duplicate)
        ));
        let mut bad = record(
            2,
            1,
            "s0",
            EvidenceSource::Review,
            EvidenceVerdict::Again,
            1,
        );
        bad.evidence.session = Some(SessionRef {
            kind: SessionKind::Review,
            id: Uuid::from_u128(5),
        });
        assert!(matches!(
            f.evidence.insert(ALICE, &bad).await,
            Err(RepositoryError::RuleViolated)
        ));
    }

    #[tokio::test]
    async fn the_guarded_skill_update_applies_only_to_the_state_it_was_decided_from() {
        let f = fixture().await;
        let tree = flat();
        f.skills
            .replace_tree(ALICE, topic_id(1), &tree)
            .await
            .unwrap();
        let read =
            || async { f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone() };
        let before = read().await;
        let mut moved = before.clone();
        moved.level = SkillLevel::new(3).unwrap();
        moved.peak_level = SkillLevel::new(3).unwrap();
        moved.estimated = !before.estimated;
        moved.level_changed_at = Some(datetime!(2026-11-09 10:00 UTC));
        // Fields outside the six are not written.
        moved.name = "renamed".to_owned();

        // Another writer demoted the skill since `before` was read: refused.
        let mut demoted = before.clone();
        demoted.last_demoted_at = Some(datetime!(2026-11-08 09:00 UTC));
        f.skills
            .update_skill(ALICE, topic_id(1), &demoted)
            .await
            .unwrap();
        assert!(
            !f.skills
                .update_skill_guarded(ALICE, topic_id(1), &before, &moved)
                .await
                .unwrap()
        );
        assert_eq!(read().await, demoted);

        // Decided from the current state: applied (NULL timestamps compare too).
        assert!(
            f.skills
                .update_skill_guarded(ALICE, topic_id(1), &demoted, &moved)
                .await
                .unwrap()
        );
        let after = read().await;
        assert_eq!(
            (
                after.level,
                after.peak_level,
                after.estimated,
                after.level_changed_at
            ),
            (
                moved.level,
                moved.peak_level,
                moved.estimated,
                moved.level_changed_at
            )
        );
        assert_eq!(after.name, before.name);
        assert_eq!(after.last_demoted_at, moved.last_demoted_at);

        // Each guarded field counts: a changed level or recheck refuses too.
        let mut stale = after.clone();
        stale.recheck_due_at = Some(datetime!(2026-11-12 10:00 UTC));
        assert!(
            !f.skills
                .update_skill_guarded(ALICE, topic_id(1), &stale, &moved)
                .await
                .unwrap()
        );
        let mut stale = after.clone();
        stale.level = SkillLevel::ZERO;
        assert!(
            !f.skills
                .update_skill_guarded(ALICE, topic_id(1), &stale, &moved)
                .await
                .unwrap()
        );

        let missing = Skill {
            key: key("nope"),
            ..after.clone()
        };
        assert!(matches!(
            f.skills
                .update_skill_guarded(ALICE, topic_id(1), &missing, &missing)
                .await,
            Err(RepositoryError::NotFound)
        ));
        assert!(matches!(
            f.skills
                .update_skill_guarded(bob(), topic_id(1), &after, &moved)
                .await,
            Err(RepositoryError::NotFound)
        ));
    }

    #[tokio::test]
    async fn the_evidence_write_also_stores_the_estimated_flag() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let mut skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        skill.estimated = true;
        f.skills
            .update_skill(ALICE, topic_id(1), &skill)
            .await
            .unwrap();
        let before = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        assert!(before.estimated);
        let mut moved = before.clone();
        moved.estimated = false;
        let mut r = record(
            1,
            1,
            moved.key.as_str(),
            EvidenceSource::Diagnostic,
            EvidenceVerdict::Correct,
            0,
        );
        r.attempt_id = Some(AttemptId::new(Uuid::from_u128(501)));
        assert_eq!(
            f.evidence
                .insert_for_attempt(ALICE, &r, &SkillBasis::of(&before, 0), &moved)
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
        let stored = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert!(!stored.estimated);
    }

    #[tokio::test]
    async fn an_attempt_counts_once_and_the_skill_moves_with_its_evidence() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let tree = f.skills.branches(ALICE, topic_id(1)).await.unwrap();
        let mut skill = tree[0].skills[0].clone();
        skill.level = SkillLevel::new(1).unwrap();
        skill.peak_level = SkillLevel::new(1).unwrap();
        skill.level_changed_at = Some(datetime!(2026-11-09 10:00 UTC));
        skill.recheck_due_at = Some(datetime!(2026-11-10 10:00 UTC));
        let attempt = AttemptId::new(Uuid::from_u128(500));
        let mut r = record(
            1,
            1,
            skill.key.as_str(),
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        r.attempt_id = Some(attempt);
        let basis = SkillBasis::of(
            &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0],
            0,
        );
        assert_eq!(
            f.evidence
                .insert_for_attempt(ALICE, &r, &basis, &skill)
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
        let stored = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(
            (
                stored.level.get(),
                stored.peak_level.get(),
                stored.level_changed_at,
                stored.recheck_due_at
            ),
            (1, 1, skill.level_changed_at, skill.recheck_due_at)
        );

        // The same attempt again, with another id and another skill state:
        // nothing is written, neither the row nor the level.
        let mut again = r.clone();
        again.id = EvidenceId::new(Uuid::from_u128(2));
        let mut other = skill.clone();
        other.level = SkillLevel::new(3).unwrap();
        assert_eq!(
            f.evidence
                .insert_for_attempt(ALICE, &again, &SkillBasis::of(&skill, 1), &other)
                .await
                .unwrap(),
            AttemptEvidence::AlreadyRecorded
        );
        assert_eq!(count(&f.pool, "skill_evidence").await, 1);
        let stored = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(stored.level.get(), 1);

        // The index itself refuses a plain insert for the same attempt, while
        // rows without an attempt (chat, reviews) can repeat freely.
        assert!(matches!(
            f.evidence.insert(ALICE, &again).await,
            Err(RepositoryError::Duplicate)
        ));
        let mut none_a = record(
            3,
            1,
            "s0",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            1,
        );
        none_a.attempt_id = None;
        let mut none_b = none_a.clone();
        none_b.id = EvidenceId::new(Uuid::from_u128(4));
        f.evidence.insert(ALICE, &none_a).await.unwrap();
        f.evidence.insert(ALICE, &none_b).await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_skill_rolls_the_evidence_back() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let mut skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        skill.key = key("ghost");
        let mut r = record(
            1,
            1,
            "ghost",
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        r.attempt_id = Some(AttemptId::new(Uuid::from_u128(501)));
        let basis = SkillBasis::of(&skill, 0);
        assert!(matches!(
            f.evidence
                .insert_for_attempt(ALICE, &r, &basis, &skill)
                .await,
            Err(RepositoryError::NotFound)
        ));
        assert_eq!(count(&f.pool, "skill_evidence").await, 0);
        // A key that differs from the record's, or no attempt: refused.
        let real = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        assert!(matches!(
            f.evidence
                .insert_for_attempt(ALICE, &r, &SkillBasis::of(&real, 0), &real)
                .await,
            Err(RepositoryError::RuleViolated)
        ));
    }

    #[tokio::test]
    async fn a_stale_basis_writes_nothing_and_says_so() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let read = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        let basis = SkillBasis::of(&read, 0);
        let mut moved = read.clone();
        moved.recheck_due_at = Some(datetime!(2026-11-10 10:00 UTC));
        // Another attempt got there first and set a recheck.
        let mut first = record(
            1,
            1,
            read.key.as_str(),
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            0,
        );
        first.attempt_id = Some(AttemptId::new(Uuid::from_u128(600)));
        assert_eq!(
            f.evidence
                .insert_for_attempt(ALICE, &first, &basis, &moved)
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
        // The second decision still rests on the old snapshot: refused whole.
        let mut second = record(
            2,
            1,
            read.key.as_str(),
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            5,
        );
        second.attempt_id = Some(AttemptId::new(Uuid::from_u128(601)));
        let mut reverted = read.clone();
        reverted.level = SkillLevel::new(1).unwrap();
        assert_eq!(
            f.evidence
                .insert_for_attempt(ALICE, &second, &basis, &reverted)
                .await
                .unwrap(),
            AttemptEvidence::Stale
        );
        assert_eq!(
            count(&f.pool, "skill_evidence").await,
            1,
            "the stale row rolled back"
        );
        let stored = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(
            (stored.level.get(), stored.recheck_due_at),
            (0, moved.recheck_due_at),
            "the first writer's state is untouched"
        );
        // A row that appeared without touching the skill row also makes it stale.
        let mut other = record(
            3,
            1,
            read.key.as_str(),
            EvidenceSource::Exercise,
            EvidenceVerdict::Correct,
            9,
        );
        other.attempt_id = Some(AttemptId::new(Uuid::from_u128(602)));
        let fresh_skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        assert_eq!(
            f.evidence
                .insert_for_attempt(
                    ALICE,
                    &other,
                    &SkillBasis::of(&fresh_skill, 0),
                    &fresh_skill
                )
                .await
                .unwrap(),
            AttemptEvidence::Stale,
            "the history grew since it was read"
        );
        assert_eq!(
            f.evidence
                .insert_for_attempt(
                    ALICE,
                    &other,
                    &SkillBasis::of(&fresh_skill, 1),
                    &fresh_skill
                )
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
    }

    #[tokio::test]
    async fn a_stored_result_that_disagrees_with_the_rule_is_corrupt() {
        let f = fixture().await;
        let r = record(
            1,
            1,
            "s0",
            EvidenceSource::SurpriseCheck,
            EvidenceVerdict::Incorrect,
            0,
        );
        f.evidence.insert(ALICE, &r).await.unwrap();
        sqlx::query("UPDATE skill_evidence SET result = 'pass'")
            .execute(&f.pool)
            .await
            .unwrap();
        assert!(matches!(
            f.evidence
                .list_for_skill(ALICE, topic_id(1), &key("s0"))
                .await,
            Err(RepositoryError::Storage(_))
        ));
    }

    /// A review `again` on skill `s0` of topic 1 that lowers it from 3 to 2,
    /// written through the port; returns the id of the evidence.
    async fn demoting_review(f: &Fixture, at: OffsetDateTime) -> EvidenceId {
        seeded(f, domain::SkillsState::Proposed).await;
        let mut skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        skill.level = SkillLevel::new(3).unwrap();
        skill.peak_level = SkillLevel::new(3).unwrap();
        skill.level_changed_at = Some(datetime!(2026-11-05 10:00 UTC));
        skill.last_demoted_at = Some(datetime!(2026-11-01 10:00 UTC));
        sqlx::query(
            "UPDATE skills SET level = 3, peak_level = 3, level_changed_at = ?, last_demoted_at = ? WHERE key = 's0'",
        )
        .bind(format_ts(skill.level_changed_at.unwrap()))
        .bind(format_ts(skill.last_demoted_at.unwrap()))
        .execute(&f.pool)
        .await
        .unwrap();
        let basis = SkillBasis::of(&skill, 0);
        let mut r = record(
            9,
            1,
            "s0",
            EvidenceSource::Review,
            EvidenceVerdict::Again,
            0,
        );
        r.evidence.created_at = at;
        r.card_id = Some(ReviewCardId::new(Uuid::from_u128(40)));
        r.lesson_id = None;
        r.block_id = None;
        r.slot_id = None;
        r.level_before = SkillLevel::new(3).unwrap();
        r.level_after = SkillLevel::new(2).unwrap();
        r.previous_level_changed_at = skill.level_changed_at;
        r.previous_last_demoted_at = skill.last_demoted_at;
        let mut moved = skill.clone();
        moved.level = SkillLevel::new(2).unwrap();
        moved.level_changed_at = Some(at);
        moved.last_demoted_at = Some(at);
        assert_eq!(
            f.evidence
                .insert_for_review(ALICE, &r, &basis, &moved)
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
        // The same vote again writes nothing.
        assert_eq!(
            f.evidence
                .insert_for_review(ALICE, &r, &SkillBasis::of(&moved, 1), &moved)
                .await
                .unwrap(),
            AttemptEvidence::AlreadyRecorded
        );
        r.id
    }

    #[tokio::test]
    async fn a_review_demotion_keeps_the_previous_values_on_the_row() {
        let f = fixture().await;
        let at = datetime!(2026-11-10 10:00 UTC);
        let id = demoting_review(&f, at).await;
        let rows = f
            .evidence
            .list_for_skill(ALICE, topic_id(1), &key("s0"))
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, id);
        assert!(rows[0].demoted());
        assert_eq!(
            (
                rows[0].previous_level_changed_at,
                rows[0].previous_last_demoted_at
            ),
            (
                Some(datetime!(2026-11-05 10:00 UTC)),
                Some(datetime!(2026-11-01 10:00 UTC))
            )
        );
        let s = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(
            (s.level.get(), s.level_changed_at, s.last_demoted_at),
            (2, Some(at), Some(at))
        );
        // A review row is not an attempt row: a record that is not a review is refused.
        let mut not_review = rows[0].clone();
        not_review.evidence.source = EvidenceSource::Exercise;
        assert!(matches!(
            f.evidence
                .insert_for_review(ALICE, &not_review, &SkillBasis::of(s, 1), s)
                .await,
            Err(RepositoryError::RuleViolated)
        ));
    }

    #[tokio::test]
    async fn undoing_a_review_demotion_restores_the_skill_with_the_delete() {
        let f = fixture().await;
        let id = demoting_review(&f, datetime!(2026-11-10 10:00 UTC)).await;
        assert!(f.evidence.undo_review(ALICE, id).await.unwrap());
        assert_eq!(count(&f.pool, "skill_evidence").await, 0);
        let s = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(
            (
                s.level.get(),
                s.peak_level.get(),
                s.level_changed_at,
                s.last_demoted_at
            ),
            (
                3,
                3,
                Some(datetime!(2026-11-05 10:00 UTC)),
                Some(datetime!(2026-11-01 10:00 UTC))
            )
        );
        // A second undo finds nothing.
        assert!(!f.evidence.undo_review(ALICE, id).await.unwrap());
    }

    #[tokio::test]
    async fn undoing_after_a_later_level_change_only_deletes_the_row() {
        let f = fixture().await;
        let id = demoting_review(&f, datetime!(2026-11-10 10:00 UTC)).await;
        // The skill climbed back to 3 and was demoted again since.
        sqlx::query(
            "UPDATE skills SET level = 2, level_changed_at = ?, last_demoted_at = ? WHERE key = 's0'",
        )
        .bind(format_ts(datetime!(2026-11-20 10:00 UTC)))
        .bind(format_ts(datetime!(2026-11-20 10:00 UTC)))
        .execute(&f.pool)
        .await
        .unwrap();
        assert!(f.evidence.undo_review(ALICE, id).await.unwrap());
        assert_eq!(count(&f.pool, "skill_evidence").await, 0);
        let s = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(
            (s.level.get(), s.level_changed_at, s.last_demoted_at),
            (
                2,
                Some(datetime!(2026-11-20 10:00 UTC)),
                Some(datetime!(2026-11-20 10:00 UTC))
            )
        );
    }

    #[tokio::test]
    async fn another_user_cannot_undo_a_review_evidence() {
        let f = fixture().await;
        let id = demoting_review(&f, datetime!(2026-11-10 10:00 UTC)).await;
        assert!(!f.evidence.undo_review(bob(), id).await.unwrap());
        assert_eq!(count(&f.pool, "skill_evidence").await, 1);
    }

    /// A review row on `s0` that lowers nothing (inside the demotion window).
    fn kept_level_review(skill: &Skill) -> EvidenceRecord {
        let mut r = record(
            11,
            1,
            "s0",
            EvidenceSource::Review,
            EvidenceVerdict::Again,
            0,
        );
        r.card_id = Some(ReviewCardId::new(Uuid::from_u128(41)));
        r.level_before = skill.level;
        r.level_after = skill.level;
        r
    }

    #[tokio::test]
    async fn undoing_a_review_that_lowered_nothing_deletes_it_and_leaves_the_skill() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let mut skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        skill.level = SkillLevel::new(2).unwrap();
        skill.peak_level = skill.level;
        skill.last_demoted_at = Some(datetime!(2026-11-09 08:00 UTC));
        skill.level_changed_at = Some(datetime!(2026-11-09 08:00 UTC));
        f.skills
            .update_skill(ALICE, topic_id(1), &skill)
            .await
            .unwrap();
        let basis = SkillBasis::of(&skill, 0);
        let r = kept_level_review(&skill);
        assert_eq!(
            f.evidence
                .insert_for_review(ALICE, &r, &basis, &skill)
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
        assert!(f.evidence.undo_review(ALICE, r.id).await.unwrap());
        assert_eq!(count(&f.pool, "skill_evidence").await, 0);
        let s = &f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0];
        assert_eq!(
            (s.level, s.level_changed_at, s.last_demoted_at),
            (skill.level, skill.level_changed_at, skill.last_demoted_at)
        );
    }

    #[tokio::test]
    async fn a_stale_review_write_stores_nothing() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        let r = kept_level_review(&skill);
        // The basis says two rows exist on the skill; none does.
        let stale = SkillBasis::of(&skill, 2);
        assert_eq!(
            f.evidence
                .insert_for_review(ALICE, &r, &stale, &skill)
                .await
                .unwrap(),
            AttemptEvidence::Stale
        );
        assert_eq!(count(&f.pool, "skill_evidence").await, 0);
    }

    fn surprise(n: u128, topic: u128, kind: SessionKind, secs: i64) -> EvidenceRecord {
        let mut r = record(
            n,
            topic,
            "s0",
            EvidenceSource::SurpriseCheck,
            EvidenceVerdict::Incorrect,
            secs,
        );
        r.evidence.session = Some(SessionRef {
            kind,
            id: Uuid::from_u128(500 + n),
        });
        r.level_after = r.level_before;
        r
    }

    #[tokio::test]
    async fn the_last_surprise_check_is_the_latest_one_of_that_session_kind() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let last = |user, topic, kind| {
            let evidence = &f.evidence;
            async move {
                evidence
                    .last_surprise_check_at(user, topic_id(topic), kind)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(last(ALICE, 1, SessionKind::Chat).await, None);
        let rows = [
            surprise(1, 1, SessionKind::Chat, 10),
            surprise(2, 1, SessionKind::Chat, 30),
            surprise(3, 1, SessionKind::Lesson, 50),
            // Other sources in a chat, and the other topic's checks, do not count.
            record(
                4,
                1,
                "s0",
                EvidenceSource::Exercise,
                EvidenceVerdict::Correct,
                70,
            ),
            surprise(5, 2, SessionKind::Chat, 90),
        ];
        for mut r in rows {
            if r.id.as_uuid() == Uuid::from_u128(4) {
                r.evidence.session = Some(SessionRef {
                    kind: SessionKind::Chat,
                    id: Uuid::from_u128(600),
                });
            }
            f.evidence.insert(ALICE, &r).await.unwrap();
        }
        let at = |secs| datetime!(2026-11-09 10:00 UTC) + time::Duration::seconds(secs);
        assert_eq!(last(ALICE, 1, SessionKind::Chat).await, Some(at(30)));
        assert_eq!(last(ALICE, 1, SessionKind::Lesson).await, Some(at(50)));
        assert_eq!(last(ALICE, 2, SessionKind::Lesson).await, None);
        // Another user sees nothing of alice's topic.
        assert_eq!(last(bob(), 1, SessionKind::Chat).await, None);
    }

    #[tokio::test]
    async fn a_chat_answer_counts_once_by_its_id() {
        let f = fixture().await;
        seeded(&f, domain::SkillsState::Proposed).await;
        let skill = f.skills.branches(ALICE, topic_id(1)).await.unwrap()[0].skills[0].clone();
        let r = surprise(21, 1, SessionKind::Chat, 0);
        let basis = SkillBasis::of(&skill, 0);
        assert_eq!(
            f.evidence
                .insert_for_chat(ALICE, &r, &basis, &skill)
                .await
                .unwrap(),
            AttemptEvidence::Written
        );
        assert_eq!(
            f.evidence
                .insert_for_chat(ALICE, &r, &SkillBasis::of(&skill, 1), &skill)
                .await
                .unwrap(),
            AttemptEvidence::AlreadyRecorded
        );
        assert_eq!(count(&f.pool, "skill_evidence").await, 1);
        // A lesson session is not a chat answer.
        let lesson = surprise(22, 1, SessionKind::Lesson, 0);
        assert!(matches!(
            f.evidence
                .insert_for_chat(ALICE, &lesson, &SkillBasis::of(&skill, 1), &skill)
                .await,
            Err(RepositoryError::RuleViolated)
        ));
    }
}
