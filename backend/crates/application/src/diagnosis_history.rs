//! Whether a skill was already placed by an earlier diagnosis
//! (`docs/contracts/skills.md` §7.4). One definition for both paths that place
//! a skill, the chat diagnostic and the diagnostic lesson, so they cannot
//! drift apart.

use std::sync::Arc;

use domain::{
    EvidenceRecord, EvidenceSource, LessonId, LessonRepository, LessonStatus, Placement,
    SessionKind, SessionRef, SkillKey, SkillRepository, TopicId, TutorSessionId,
    TutorSessionRepository, TutorSessionStatus, UserId, diagnostic_placement,
};

use crate::error::AppError;

pub struct DiagnosisHistory {
    sessions: Arc<dyn TutorSessionRepository>,
    skills: Arc<dyn SkillRepository>,
    lessons: Arc<dyn LessonRepository>,
}

impl DiagnosisHistory {
    #[must_use]
    pub fn new(
        sessions: Arc<dyn TutorSessionRepository>,
        skills: Arc<dyn SkillRepository>,
        lessons: Arc<dyn LessonRepository>,
    ) -> Self {
        Self {
            sessions,
            skills,
            lessons,
        }
    }

    /// Whether this is the first diagnosis of the skill: no other session
    /// that placed it. `history` is the skill's evidence; `current` is the
    /// session or lesson being placed now, which never counts against itself.
    ///
    /// What counts is what was placed, not what was asked: a chat diagnostic
    /// that finished with the skill still under evaluation (its question
    /// pending), or that never reached it, measured nothing. So a chat session
    /// counts when it finished and the skill is placed by its slots (a slot
    /// graded later places it, and then it counts); a lesson one, when the
    /// lesson was completed. An abandoned session placed nothing.
    pub async fn is_first(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &SkillKey,
        history: &[EvidenceRecord],
        current: SessionRef,
    ) -> Result<bool, AppError> {
        let mut seen = Vec::new();
        for record in history
            .iter()
            .filter(|r| r.evidence.source == EvidenceSource::Diagnostic)
        {
            let Some(other) = record.evidence.session else {
                continue;
            };
            if other.id == current.id || seen.contains(&other.id) {
                continue;
            }
            seen.push(other.id);
            let placed = match other.kind {
                SessionKind::Chat => self.chat_placed(user, topic, skill, other.id).await?,
                SessionKind::Lesson => self
                    .lessons
                    .get(user, LessonId::new(other.id))
                    .await?
                    .is_some_and(|l| l.lesson.status == LessonStatus::Completed),
                SessionKind::Review => false,
            };
            if placed {
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn chat_placed(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &SkillKey,
        session: uuid::Uuid,
    ) -> Result<bool, AppError> {
        let Some(found) = self
            .sessions
            .get_session(user, TutorSessionId::new(session))
            .await?
        else {
            return Ok(false);
        };
        if found.status != TutorSessionStatus::Finished {
            return Ok(false);
        }
        let skills = match &found.branch_key {
            Some(key) => self
                .skills
                .branches(user, topic)
                .await?
                .into_iter()
                .find(|b| b.key == *key)
                .map_or_else(Vec::new, |b| b.skills),
            None => Vec::new(),
        };
        let slots = self.sessions.slots(user, found.id).await?;
        Ok(matches!(
            diagnostic_placement(&skills, &slots, skill),
            Placement::Placed(_)
        ))
    }
}
